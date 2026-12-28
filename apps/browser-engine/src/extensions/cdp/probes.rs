use super::*;

impl ExtensionHost {
    pub(in crate::extensions) fn maybe_start_seed_probe(&mut self) -> Vec<ExtEffect> {
        if self.seed_probe_started || self.seed_session_id.is_some() {
            return Vec::new();
        }
        let Some(first_ext_id) = self.extensions.iter().find(|(_, e)| e.loaded).map(|(id, _)| id.clone()) else {
            return Vec::new();
        };
        self.seed_probe_started = true;
        self.expected_targets.push_back(ExpectedTarget::SeedProbe { ext_id: first_ext_id.clone() });
        vec![ExtEffect::OpenSeedProbe { url: format!("chrome-extension://{first_ext_id}/manifest.json") }]
    }

    pub(in crate::extensions) fn trigger_tab_id_probes_all(&mut self) {
        let ext_ids: Vec<String> = self.extensions.keys().cloned().collect();
        for ext_id in ext_ids {
            self.trigger_tab_id_probe_for(&ext_id);
        }
    }

    pub(in crate::extensions) fn trigger_tab_id_probe_for(&mut self, ext_id: &str) {
        if self.probe_in_flight.contains_key(ext_id) {
            return;
        }
        let Some(seed) = self.seed_session_id else {
            return;
        };
        if !self.has_unbound_visible_tab_for(ext_id) {
            return;
        }
        // Strictly probe using a shimmed session belonging to `ext_id` itself so a low-privilege
        // extension can never supply or poison another extension's `chromium_tab_id` map.
        let Some(sid) = self
            .sessions
            .iter()
            .find(|(id, s)| {
                s.ext_id == ext_id
                    && s.shimmed
                    && !matches!(s.kind, SessionKind::SeedProbe | SessionKind::FileGuardOnly)
                    && !self.failed_probe_sessions.contains(*id)
            })
            .map(|(sid, _)| sid.clone())
        else {
            return;
        };
        // Bounded candidate window (<= 49 IDs, saturating arithmetic — zero overflow / OOM).
        let base = self.ext_last_known_session_id.get(ext_id).copied().unwrap_or(0).max(seed);
        let lo = base.saturating_sub(16).max(1);
        let hi = base.saturating_add(32);
        let candidates: Vec<i32> = (lo..=hi).collect();
        let probe_id = self.next_probe_id;
        self.next_probe_id += 1;
        self.probe_in_flight.insert(
            ext_id.to_owned(),
            ProbeInFlight { probe_id, sid: sid.clone(), sent_at: Instant::now(), candidates: candidates.clone() },
        );
        self.push_to_session(&sid, &json!({ "kind": "probe_tabs", "probeId": probe_id, "candidates": candidates }));
    }

    pub(super) fn apply_probed_tabs_for(&mut self, ext_id: &str, found: &[Value], allowed_candidates: &[i32]) {
        let already_used: HashSet<i32> =
            self.ext_tab_ids.get(ext_id).map(|m| m.values().copied().collect()).unwrap_or_default();
        let mut available: Vec<(i32, String)> = found
            .iter()
            .take(64)
            .filter_map(|v| {
                let id_i64 = v.get("id")?.as_i64()?;
                let id = i32::try_from(id_i64).ok()?;
                if !allowed_candidates.contains(&id) || already_used.contains(&id) {
                    return None;
                }
                let url = v.get("url").and_then(Value::as_str).unwrap_or("").to_owned();
                if url.is_empty() || url.starts_with("chrome-extension://") {
                    return None;
                }
                Some((id, url))
            })
            .collect();
        let map = self.ext_tab_ids.entry(ext_id.to_owned()).or_default();
        let last_known = self.ext_last_known_session_id.entry(ext_id.to_owned()).or_insert(0);
        for tab in &self.tabs {
            if tab.agent_driven || tab.lifecycle.is_discarded() || map.contains_key(&tab.engine_tab_id) {
                continue;
            }
            if let Some(pos) = available.iter().position(|(_, u)| !u.is_empty() && u == &tab.url) {
                let (cid, _) = available.remove(pos);
                map.insert(tab.engine_tab_id, cid);
                *last_known = (*last_known).max(cid);
            }
        }
        // Only fall back to positional matching when there is unambiguously a single remaining
        // unbound visible tab and a single remaining candidate ID.
        let remaining_unbound: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| !t.agent_driven && !t.lifecycle.is_discarded() && !map.contains_key(&t.engine_tab_id))
            .map(|t| t.engine_tab_id)
            .collect();
        if remaining_unbound.len() == 1 && available.len() == 1 {
            let (cid, _) = available.remove(0);
            map.insert(remaining_unbound[0], cid);
            *last_known = (*last_known).max(cid);
        }
        if let Some(cid) = self.active_chromium_tab_id_for(ext_id) {
            self.broadcast_active_tab_for(ext_id, cid);
        }
        self.announce_active_tab_for(ext_id);
    }

    pub(super) fn reconcile_chromium_tab_id(&mut self, ext_id: &str, cid: i32, url: &str) {
        let Some(seed) = self.seed_session_id else {
            return;
        };
        let prev_last = self.ext_last_known_session_id.get(ext_id).copied().unwrap_or(0);
        let min_ok = seed.saturating_sub(16).max(1);
        let max_ok = prev_last.max(seed).saturating_add(64);
        if cid < min_ok || cid > max_ok {
            return;
        }
        let map = self.ext_tab_ids.entry(ext_id.to_owned()).or_default();
        if map.values().any(|&v| v == cid) {
            return;
        }
        if let Some(tab) = self.tabs.iter().find(|t| {
            !t.agent_driven
                && !t.lifecycle.is_discarded()
                && !map.contains_key(&t.engine_tab_id)
                && (t.url == url || t.url == "about:blank")
        }) {
            map.insert(tab.engine_tab_id, cid);
            let last_known = self.ext_last_known_session_id.entry(ext_id.to_owned()).or_insert(0);
            *last_known = (*last_known).max(cid);
            self.announce_active_tab_for(ext_id);
        }
    }

    pub(super) fn flush_pending_rpcs_for(&mut self, ext_id: &str) -> Vec<ExtEffect> {
        let mut ready = Vec::new();
        let mut keep = Vec::new();
        for rpc in std::mem::take(&mut self.pending_rpcs) {
            if rpc.ext_id == ext_id {
                ready.push(rpc);
            } else {
                keep.push(rpc);
            }
        }
        self.pending_rpcs = keep;
        let mut effects = Vec::new();
        for rpc in ready {
            effects.extend(self.dispatch_rpc(&rpc.session_id, &rpc.ext_id, rpc.req_id, &rpc.name, &rpc.args));
        }
        effects
    }
    pub(super) fn resume_confirmed_session(&mut self, sid: &str, should_resume: bool) {
        let sw_tid = self
            .sessions
            .get(sid)
            .filter(|s| s.kind == SessionKind::ServiceWorker && !s.target_id.is_empty())
            .map(|s| s.target_id.clone());
        if should_resume {
            let _ = self.send_cdp("Runtime.runIfWaitingForDebugger", json!({}), Some(sid));
        }
        // Now that BOTH `Fetch.enable` + `scriptFirstStatement` AND post-load verification
        // (`ext.loaded == true`) have confirmed, safely release and detach any duplicate SW
        // sessions held for this target so Chromium's waitForDebugger throttle never deadlocks.
        if let Some(tid) = sw_tid
            && let Some(dups) = self.deferred_dup_sw_detaches.remove(&tid)
        {
            let mut batch = Vec::new();
            for (dup_sid, dup_waiting) in dups {
                if dup_waiting {
                    batch.push(json!({ "id": self.alloc_id(), "sessionId": dup_sid, "method": "Runtime.runIfWaitingForDebugger", "params": {} }));
                }
                batch.push(json!({ "id": self.alloc_id(), "method": "Target.detachFromTarget", "params": { "sessionId": dup_sid } }));
            }
            self.pipe.send_batch(&batch);
        }
    }

    pub(super) fn resume_sessions_loaded_for(&mut self, ext_id: &str) {
        let mut remaining = Vec::new();
        let mut to_resume = Vec::new();
        for (sid, should_resume) in std::mem::take(&mut self.pending_loaded_resume) {
            if self.sessions.get(&sid).is_some_and(|s| s.ext_id == ext_id) {
                to_resume.push((sid, should_resume));
            } else if self.sessions.contains_key(&sid) {
                remaining.push((sid, should_resume));
            }
        }
        self.pending_loaded_resume = remaining;
        for (sid, should_resume) in to_resume {
            self.resume_confirmed_session(&sid, should_resume);
        }
    }

    pub(super) fn drop_loaded_resumes_for(&mut self, ext_id: &str) {
        self.pending_loaded_resume.retain(|(sid, _)| self.sessions.get(sid).is_some_and(|s| s.ext_id != ext_id));
    }
}
