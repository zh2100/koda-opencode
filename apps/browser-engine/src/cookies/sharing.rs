use super::*;

impl CookieController {
    /// Toggles two-way cookie sharing with remote server partitions (`profile/index.ts:643-647`).
    /// Turning sharing off stops mirroring AND removes shared cookies from every remote partition.
    pub fn set_share_sign_ins(&mut self, enabled: bool, contexts: &ContextPool) {
        if self.share_sign_ins == enabled {
            return;
        }
        self.share_sign_ins = enabled;
        if enabled {
            for (partition, ctx) in contexts.remote_partitions() {
                if !self.mirrors.contains_key(&partition) {
                    self.gates.begin_copy(&partition, Instant::now());
                }
                self.reconcile_partition(&partition, ctx, LinkSide::Profile, None);
            }
            return;
        }
        // Disabling: end every mirror (a reconcile in flight writes nothing more and, once its last
        // write lands, wipes the remote partition again), release any waiting navigations so
        // turning sharing off never stalls tabs, then wipe every remote partition's cookies and
        // HTTP sign-ins now.
        for entry in self.mirrors.values() {
            entry.cancel.store(STOPPED, Ordering::Release);
        }
        self.mirrors.clear();
        let released = self.gates.settle_all();
        if !released.is_empty() {
            self.released_loads.extend(released);
            let _ = self.pump.send(crate::Event::Pump(0));
        }
        for (partition, ctx) in contexts.remote_partitions() {
            let mut auth_cb = completion_cb(|| {});
            ctx.clear_http_auth_credentials(Some(&mut auth_cb));
            if let Some(mgr) = ctx.cookie_manager(None) {
                // No new mirror starts on this partition until the wipe and its flush are done.
                let guard =
                    Draining::new(self.draining.entry(partition.clone()).or_default().clone(), self.pump.clone())
                        .start();
                let mgr_f = mgr.clone();
                let mut del_cb = delete_cookies_cb(move |_| {
                    let mut flushed = completion_cb(move || drop(guard));
                    let _ = mgr_f.flush_store(Some(&mut flushed));
                });
                let _ = mgr.delete_cookies(None, None, Some(&mut del_cb));
            }
        }
    }

    pub fn on_partition_dropped(&mut self, partition: &str) {
        let partition = partition.trim();
        if let Some(entry) = self.mirrors.remove(partition) {
            entry.cancel.store(STOPPED, Ordering::Release);
        }
        self.gates.drop_partition(partition);
    }

    pub fn on_partition_dirty(&mut self, contexts: &ContextPool, partition: &str, side: LinkSide) {
        if !self.share_sign_ins {
            return;
        }
        if let Some(ctx) = contexts.remote_context(partition) {
            self.reconcile_partition(partition, ctx, side, None);
        }
    }

    pub fn on_profile_dirty(&mut self, contexts: &ContextPool) {
        if !self.share_sign_ins {
            return;
        }
        for (partition, ctx) in contexts.remote_partitions() {
            self.reconcile_partition(&partition, ctx, LinkSide::Profile, None);
        }
    }

    /// Explicit sync requested by host (or tests), firing `ProfileActionDone` once done.
    pub fn sync_partition_now(
        &mut self,
        contexts: &ContextPool,
        partition: &str,
        changed: LinkSide,
        request_id: u64,
        out_tx: Output,
    ) {
        if !self.share_sign_ins {
            let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: false });
            return;
        }
        let Some(ctx) = contexts.remote_context(partition) else {
            let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: false });
            return;
        };
        self.reconcile_partition(partition, ctx, changed, Some((request_id, out_tx)));
    }

    /// Periodic & deferred-dirty mirror reconciliation driven by `EngineManager::poll_picks`.
    pub fn poll(&mut self, contexts: &ContextPool) {
        let settled_partitions: Vec<String> = self
            .mirrors
            .iter()
            .filter_map(|(p, entry)| {
                (entry.initial_settled.load(Ordering::Acquire) && self.gates.is_copying(p)).then(|| p.clone())
            })
            .collect();
        for partition in settled_partitions {
            self.released_loads.extend(self.gates.settle(&partition));
        }
        for (partition, timed_out) in self.gates.tick(Instant::now()) {
            eprintln!(
                "cookies: initial sign-in copy timed out for partition {partition}; releasing {} held navigation(s)",
                timed_out.len()
            );
            self.released_loads.extend(timed_out);
        }
        if !self.share_sign_ins {
            self.dirty_all_profile.store(false, Ordering::Relaxed);
            self.released_loads.extend(self.gates.settle_all());
            return;
        }
        if self.dirty_all_profile.swap(false, Ordering::AcqRel) {
            self.on_profile_dirty(contexts);
            return;
        }
        // Reconcile any partitions waiting for a prior wipe to drain, queued while a previous sync
        // was in flight, or periodically every 1.5 s to pick up JS `document.cookie` / XHR writes.
        let periodic = self.last_periodic.elapsed() >= MIRROR_POLL_INTERVAL;
        if periodic {
            self.last_periodic = Instant::now();
        }
        for (partition, ctx) in contexts.remote_partitions() {
            let waiting_start = self.gates.is_copying(&partition) && !self.mirrors.contains_key(&partition);
            let pending = self.mirrors.get(&partition).and_then(|e| e.pending_side.lock().unwrap().take());
            if waiting_start {
                self.reconcile_partition(&partition, ctx, LinkSide::Profile, None);
            } else if let Some(side) = pending {
                self.reconcile_partition(&partition, ctx, side, None);
            } else if periodic {
                self.reconcile_partition(&partition, ctx, LinkSide::Other, None);
            }
        }
    }

    pub(super) fn reconcile_partition(
        &mut self,
        partition: &str,
        remote_ctx: RequestContext,
        changed: LinkSide,
        notify: Option<(u64, Output)>,
    ) {
        let partition = partition.trim();
        let Some(profile_mgr) = cef::cookie_manager_get_global_manager(None) else {
            self.settle_gate_if_unstarted(partition);
            if let Some((request_id, out_tx)) = notify {
                let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: false });
            }
            return;
        };
        let Some(remote_mgr) = remote_ctx.cookie_manager(None) else {
            self.settle_gate_if_unstarted(partition);
            if let Some((request_id, out_tx)) = notify {
                let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: false });
            }
            return;
        };
        // A new mirror waits until every action of an ended one on this partition is done (`Draining`).
        let drain = self.draining.entry(partition.to_owned()).or_default().clone();
        if !self.mirrors.contains_key(partition) && drain.load(Ordering::Acquire) > 0 {
            if let Some((request_id, out_tx)) = notify {
                let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: true });
            }
            return;
        }
        let is_new = !self.mirrors.contains_key(partition);
        let entry = self.mirrors.entry(partition.to_owned()).or_insert_with(MirrorPartition::new);
        if is_new {
            self.gates.begin_copy(partition, Instant::now());
        }
        if entry.in_flight.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            *entry.pending_side.lock().unwrap() = Some(changed);
            if let Some((request_id, out_tx)) = notify {
                let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: true });
            }
            return;
        }
        let base_arc = entry.base.clone();
        let in_flight = entry.in_flight.clone();
        let cancel = entry.cancel.clone();
        let initial_guard = (!entry.initial_settled.load(Ordering::Acquire))
            .then(|| Arc::new(InitialCopyGuard { settled: entry.initial_settled.clone(), pump: self.pump.clone() }));
        // Held by this batch until its last callback: an ended mirror's batch keeps the partition draining.
        let batch = Arc::new(Draining::new(drain.clone(), self.pump.clone()).start());
        let pump = self.pump.clone();
        let profile_mgr_w = profile_mgr.clone();
        let remote_mgr_r = remote_mgr.clone();
        let remote_mgr_w = remote_mgr.clone();

        visit_all(&profile_mgr, false, move |profile_list| {
            visit_all(&remote_mgr_r, false, move |remote_list| {
                let batch = batch;
                let initial_guard = initial_guard;
                if cancel.load(Ordering::Acquire) != LIVE {
                    in_flight.store(false, Ordering::Release);
                    if let Some((request_id, out_tx)) = notify {
                        let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: true });
                    }
                    return;
                }
                let mut profile_map = HashMap::with_capacity(profile_list.len());
                for c in profile_list {
                    profile_map.insert(CookieKey::from_cookie(&c), c);
                }
                let mut remote_map = HashMap::with_capacity(remote_list.len());
                for c in remote_list {
                    remote_map.insert(CookieKey::from_cookie(&c), c);
                }
                let mut base = base_arc.lock().unwrap();
                let mut keys: HashSet<CookieKey> =
                    HashSet::with_capacity(base.len() + profile_map.len() + remote_map.len());
                keys.extend(base.keys().cloned());
                keys.extend(profile_map.keys().cloned());
                keys.extend(remote_map.keys().cloned());

                let mut ops: Vec<(LinkSide, CookieKey, Option<WireCookie>, bool)> = Vec::new();
                for key in keys {
                    if is_loopback_host(&key.host) {
                        continue;
                    }
                    let step = reconcile_cookie(base.get(&key), profile_map.get(&key), remote_map.get(&key), changed);
                    if let Some(b) = step.base {
                        base.insert(key.clone(), b);
                    } else {
                        base.remove(&key);
                    }
                    if let Some((to, val)) = step.write {
                        let target_secure = match to {
                            LinkSide::Profile => profile_map.get(&key),
                            LinkSide::Other => remote_map.get(&key),
                        }
                        .is_some_and(|c| c.secure);
                        ops.push((to, key, val, target_secure));
                    }
                }
                drop(base);

                if ops.is_empty() {
                    in_flight.store(false, Ordering::Release);
                    if let Some((request_id, out_tx)) = notify {
                        let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: true });
                    }
                    return;
                }

                let now = now_unix_secs();
                let rem = Arc::new(AtomicUsize::new(ops.len()));
                // What this batch wrote into the profile, removed again if the person signs out
                // everywhere while it is in flight.
                let profile_writes: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
                let notify_arc = Arc::new(Mutex::new(notify));
                for (to, key, maybe_cookie, target_secure) in ops {
                    let target = match to {
                        LinkSide::Profile => &profile_mgr_w,
                        LinkSide::Other => &remote_mgr_w,
                    };
                    let rem_c = rem.clone();
                    let in_flight_c = in_flight.clone();
                    let notify_c = notify_arc.clone();
                    let pump_c = pump.clone();
                    let p_flush = profile_mgr_w.clone();
                    let r_flush = remote_mgr_w.clone();
                    let cancel_c = cancel.clone();
                    let written_c = profile_writes.clone();
                    let batch_c = batch.clone();
                    let initial_c = initial_guard.clone();
                    let finish_one = move || {
                        if rem_c.fetch_sub(1, Ordering::AcqRel) == 1 {
                            // Every write of this batch has landed: one that raced the end of the
                            // mirror is undone now, after it, never before.
                            let ended = cancel_c.load(Ordering::Acquire);
                            if ended != LIVE {
                                let _ = r_flush.delete_cookies(None, None, None);
                            }
                            if ended == SIGNED_OUT {
                                for (url, name) in written_c.lock().unwrap().drain(..) {
                                    let url_cef = CefString::from(url.as_str());
                                    let name_cef = CefString::from(name.as_str());
                                    let _ = p_flush.delete_cookies(Some(&url_cef), Some(&name_cef), None);
                                }
                            }
                            let _ = p_flush.flush_store(None);
                            // The partition stops draining only once this last flush (after any wipe
                            // above, which the cookie store runs first) is done.
                            let batch_done = batch_c.clone();
                            let initial_done = initial_c.clone();
                            let mut cb = completion_cb(move || {
                                drop(batch_done);
                                drop(initial_done);
                                in_flight_c.store(false, Ordering::Release);
                                let _ = pump_c.send(crate::Event::Pump(0));
                                if let Some((request_id, out_tx)) = notify_c.lock().unwrap().take() {
                                    let _ = out_tx.send(EngineMsg::ProfileActionDone { request_id, ok: true });
                                }
                            });
                            let _ = r_flush.flush_store(Some(&mut cb));
                        }
                    };

                    if cancel.load(Ordering::Acquire) != LIVE {
                        finish_one();
                        continue;
                    }
                    if let Some(cookie) = maybe_cookie {
                        if let Some((url, cef_cookie)) = to_cef_cookie(&cookie, now) {
                            if matches!(to, LinkSide::Profile) {
                                profile_writes.lock().unwrap().push((url.clone(), cookie.name.clone()));
                            }
                            let mut cb = set_cookie_cb(move |_| finish_one());
                            let url_cef = CefString::from(url.as_str());
                            let _ = target.set_cookie(Some(&url_cef), Some(&cef_cookie), Some(&mut cb));
                        } else {
                            finish_one();
                        }
                    } else {
                        let dummy = WireCookie {
                            host: key.host.clone(),
                            name: key.name.clone(),
                            value: String::new(),
                            path: key.path.clone(),
                            secure: target_secure,
                            http_only: false,
                            expires: None,
                            same_site: WireSameSite::Unspecified,
                        };
                        let url_del = cookie_url(&dummy);
                        let mut cb = delete_cookies_cb(move |_| finish_one());
                        let url_cef = CefString::from(url_del.as_str());
                        let name_cef = CefString::from(key.name.as_str());
                        let _ = target.delete_cookies(Some(&url_cef), Some(&name_cef), Some(&mut cb));
                    }
                }
            });
        });
    }
}
