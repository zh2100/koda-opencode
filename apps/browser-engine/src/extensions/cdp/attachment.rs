use super::*;

impl ExtensionHost {
    fn consume_expected_for_ext(&mut self, ext_id: &str, url: &str) -> Option<SessionKind> {
        let is_manifest = url.ends_with("/manifest.json") && self.seed_session_id.is_none();
        let pos = self.expected_targets.iter().position(|t| match t {
            ExpectedTarget::SeedProbe { ext_id: id } => is_manifest && id == ext_id,
            ExpectedTarget::Popup { ext_id: id } => !is_manifest && id == ext_id,
            ExpectedTarget::ExtensionPage { ext_id: id } => !is_manifest && id == ext_id,
            _ => false,
        });
        pos.and_then(|i| match self.expected_targets.remove(i)? {
            ExpectedTarget::SeedProbe { .. } => Some(SessionKind::SeedProbe),
            ExpectedTarget::Popup { .. } => Some(SessionKind::PopupPage),
            ExpectedTarget::ExtensionPage { .. } => Some(SessionKind::ExtensionPage),
            _ => None,
        })
    }

    pub(super) fn handle_attached(&mut self, params: &Value) -> Vec<ExtEffect> {
        let mut effects = Vec::new();
        let Some(sid) = params.get("sessionId").and_then(Value::as_str) else {
            return effects;
        };
        let waiting = params.get("waitingForDebugger").and_then(Value::as_bool).unwrap_or(false);
        let tinfo = params.get("targetInfo").unwrap_or(&Value::Null);
        let ttype = tinfo.get("type").and_then(Value::as_str).unwrap_or("");
        let target_id = tinfo.get("targetId").and_then(Value::as_str).unwrap_or("").to_owned();
        let url = tinfo.get("url").and_then(Value::as_str).unwrap_or("");

        // 1. Extension service worker: match strictly by verified extension ID.
        if ttype == "service_worker"
            && let Some(ext_id) = extension_id_from_url(url)
            && self.extensions.contains_key(ext_id)
        {
            // Never attach a second concurrent CDP session to the same service-worker target
            // (e.g. from a child page's `Target.setAutoAttach` when the browser target already
            // attached it), which causes competing `Debugger`/`Runtime.evaluate` races.
            // Until BOTH the primary session's `Fetch.enable` confirms (`fetch_confirmed == true`)
            // AND post-load `verify_extension_file_access_disabled` passes (`ext.loaded == true`),
            // hold this duplicate quiet (never resuming it); if either fails or never confirms,
            // the worker stays paused forever (fail closed).
            if !target_id.is_empty()
                && let Some(primary_fetch_confirmed) = self
                    .sessions
                    .values()
                    .find(|s| s.kind == SessionKind::ServiceWorker && s.target_id == target_id)
                    .map(|s| s.fetch_confirmed)
            {
                let ext_loaded = self.extensions.get(ext_id).is_some_and(|e| e.loaded);
                if !primary_fetch_confirmed || !ext_loaded {
                    let list = self.deferred_dup_sw_detaches.entry(target_id).or_default();
                    if list.len() < 64 {
                        list.push((sid.to_owned(), waiting));
                    }
                } else {
                    let mut batch = Vec::new();
                    if waiting {
                        batch.push(json!({ "id": self.alloc_id(), "sessionId": sid, "method": "Runtime.runIfWaitingForDebugger", "params": {} }));
                    }
                    batch.push(json!({ "id": self.alloc_id(), "method": "Target.detachFromTarget", "params": { "sessionId": sid } }));
                    self.pipe.send_batch(&batch);
                }
                return effects;
            }
            let ext_id = ext_id.to_owned();
            self.sessions.insert(
                sid.to_owned(),
                AttachedSession {
                    ext_id: ext_id.clone(),
                    target_id,
                    kind: SessionKind::ServiceWorker,
                    url: url.to_owned(),
                    chromium_tab_id: None,
                    main_frame_id: None,
                    last_popup_size: None,
                    attach_started: Instant::now(),
                    pause_started: None,
                    pending_shim_eval_id: None,
                    was_paused: waiting,
                    is_iframe: false,
                    setup_failed: false,
                    setup_pending: 0,
                    resume_when_ready: None,
                    fetch_confirmed: false,
                    shimmed: false,
                },
            );
            if waiting {
                let fetch_id = self.alloc_id();
                self.pending_fetch_resume.insert(fetch_id, (sid.to_owned(), true));
                // Track every pre-resume setup command + `Fetch.enable` so resume fires strictly
                // after all confirm cleanly (fail-closed on any setup error, READER-7 #592 R1).
                let batch = vec![
                    json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Runtime.enable", "params": {} }),
                    auto_attach_cmd(self.alloc_setup_id(sid), sid),
                    json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Runtime.addBinding", "params": { "name": "__ocExtCall" } }),
                    json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Debugger.enable", "params": {} }),
                    json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "EventBreakpoints.setInstrumentationBreakpoint", "params": { "eventName": "scriptFirstStatement" } }),
                    fetch_enable_cmd(fetch_id, sid),
                ];
                // Resume happens strictly in `handle_cdp_reply` after all setup commands + `fetch_id` confirm.
                self.pipe.send_batch(&batch);
            } else {
                let fetch_id = self.alloc_id();
                self.pending_fetch_resume.insert(fetch_id, (sid.to_owned(), false));
                let eval_id = self.alloc_id();
                if let Some(s) = self.sessions.get_mut(sid) {
                    s.pause_started = Some(Instant::now());
                    s.pending_shim_eval_id = Some(eval_id);
                }
                let perms = self.extensions.get(&ext_id).map(|e| e.manifest.permissions.as_slice()).unwrap_or(&[]);
                let code = shim_source(false, perms);
                let batch = vec![
                    json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Runtime.enable", "params": {} }),
                    auto_attach_cmd(self.alloc_setup_id(sid), sid),
                    fetch_enable_cmd(fetch_id, sid),
                    json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Runtime.addBinding", "params": { "name": "__ocExtCall" } }),
                    json!({ "id": eval_id, "sessionId": sid, "method": "Runtime.evaluate", "params": { "expression": code, "returnByValue": true } }),
                ];
                self.pipe.send_batch(&batch);
            }
            effects.extend(self.maybe_start_seed_probe());
            return effects;
        }

        // Extension dedicated/shared workers (including `blob:chrome-extension://<id>/...` workers)
        // and extension iframes: attach ONLY `Target.setAutoAttach` + `Fetch.enable`
        // (never install `__ocExtCall` or `shim.js`), and await `Fetch.enable`'s reply before
        // resuming (`review-rd274.md` Round-2 §1a-c & Round-3 §1).
        if matches!(ttype, "worker" | "shared_worker" | "iframe")
            && let Some(ext_id) = super::super::manifest::extension_id_from_target_url(url)
            && self.extensions.contains_key(ext_id)
        {
            self.sessions.insert(
                sid.to_owned(),
                AttachedSession {
                    ext_id: ext_id.to_owned(),
                    target_id,
                    kind: SessionKind::FileGuardOnly,
                    url: url.to_owned(),
                    chromium_tab_id: None,
                    main_frame_id: None,
                    last_popup_size: None,
                    attach_started: Instant::now(),
                    pause_started: None,
                    pending_shim_eval_id: None,
                    was_paused: false,
                    is_iframe: ttype == "iframe",
                    setup_failed: false,
                    setup_pending: 0,
                    resume_when_ready: None,
                    fetch_confirmed: false,
                    shimmed: false,
                },
            );
            let fetch_id = self.alloc_id();
            self.pending_fetch_resume.insert(fetch_id, (sid.to_owned(), waiting));
            let mut batch = vec![auto_attach_cmd(self.alloc_setup_id(sid), sid)];
            if ttype == "iframe" {
                // Neutralize native `chrome.tabs`/`windows`/etc. inside extension iframes while
                // keeping `chrome.runtime` native (never installs `__ocExtCall`, READER-12 C2).
                batch.push(
                    json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Page.enable", "params": {} }),
                );
                batch.push(json!({
                    "id": self.alloc_setup_id(sid),
                    "sessionId": sid,
                    "method": "Page.addScriptToEvaluateOnNewDocument",
                    "params": { "source": IFRAME_LOCKDOWN_JS }
                }));
            }
            batch.push(fetch_enable_cmd(fetch_id, sid));
            self.pipe.send_batch(&batch);
            return effects;
        }

        // Never attach shims to iframes, dedicated/shared workers, or non-page targets;
        // include MV2 `background_page` so it is never detached unshimmed (READER-12 #441).
        let is_page_like = matches!(ttype, "page" | "other" | "background_page");
        let ext_target = if is_page_like
            && let Some(ext_id) = super::super::manifest::extension_id_from_target_url(url)
            && self.extensions.contains_key(ext_id)
        {
            // Identity match: also consume any matching queued expected target so it is never stranded.
            let kind = self.consume_expected_for_ext(ext_id, url).unwrap_or_else(|| {
                if url.ends_with("/manifest.json") && self.seed_session_id.is_none() {
                    SessionKind::SeedProbe
                } else {
                    SessionKind::ExtensionPage
                }
            });
            Some((ext_id.to_owned(), kind))
        } else if is_page_like && (url.is_empty() || url == "about:blank") {
            match self.expected_targets.pop_front() {
                Some(ExpectedTarget::Popup { ext_id }) if self.extensions.contains_key(&ext_id) => {
                    Some((ext_id, SessionKind::PopupPage))
                }
                Some(ExpectedTarget::ExtensionPage { ext_id }) if self.extensions.contains_key(&ext_id) => {
                    Some((ext_id, SessionKind::ExtensionPage))
                }
                Some(ExpectedTarget::SeedProbe { ext_id }) if self.extensions.contains_key(&ext_id) => {
                    Some((ext_id, SessionKind::SeedProbe))
                }
                _ => None,
            }
        } else {
            None
        };

        if let Some((ext_id, kind)) = ext_target {
            self.sessions.insert(
                sid.to_owned(),
                AttachedSession {
                    ext_id: ext_id.clone(),
                    target_id,
                    kind,
                    url: url.to_owned(),
                    chromium_tab_id: None,
                    main_frame_id: None,
                    last_popup_size: None,
                    attach_started: Instant::now(),
                    pause_started: None,
                    pending_shim_eval_id: None,
                    was_paused: false,
                    is_iframe: false,
                    setup_failed: false,
                    setup_pending: 0,
                    resume_when_ready: None,
                    fetch_confirmed: false,
                    shimmed: false,
                },
            );
            let fetch_id = self.alloc_id();
            self.pending_fetch_resume.insert(fetch_id, (sid.to_owned(), waiting));
            let mut batch = vec![
                json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Runtime.enable", "params": {} }),
                json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Page.enable", "params": {} }),
                auto_attach_cmd(self.alloc_setup_id(sid), sid),
            ];
            if kind != SessionKind::SeedProbe {
                let perms = self.extensions.get(&ext_id).map(|e| e.manifest.permissions.as_slice()).unwrap_or(&[]);
                let code = shim_source(kind == SessionKind::PopupPage, perms);
                batch.push(json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Runtime.addBinding", "params": { "name": "__ocExtCall" } }));
                batch.push(json!({ "id": self.alloc_setup_id(sid), "sessionId": sid, "method": "Page.addScriptToEvaluateOnNewDocument", "params": { "source": code } }));
                if let Some(s) = self.sessions.get_mut(sid) {
                    self.metrics.page_boots += 1;
                    push_bounded(
                        &mut self.metrics.page_attach_to_resume_us,
                        s.attach_started.elapsed().as_micros() as u64,
                    );
                }
            }
            batch.push(fetch_enable_cmd(fetch_id, sid));
            // Resume happens strictly in `handle_cdp_reply` after all setup commands + `fetch_id` confirm.
            self.pipe.send_batch(&batch);
            return effects;
        }

        // Regular web tabs, isolated tabs, iframes, site workers: resume & detach immediately.
        // Consume one matching queued `WebTab`/`IsolatedTab` when a page-like non-empty web tab
        // attaches so stale web expectations never desync a later pre-commit extension page.
        if is_page_like
            && !url.is_empty()
            && url != "about:blank"
            && let Some(pos) = self
                .expected_targets
                .iter()
                .position(|t| matches!(t, ExpectedTarget::WebTab | ExpectedTarget::IsolatedTab))
        {
            self.expected_targets.remove(pos);
        }
        let mut batch = Vec::new();
        if waiting {
            batch.push(json!({ "id": self.alloc_id(), "sessionId": sid, "method": "Runtime.runIfWaitingForDebugger", "params": {} }));
        }
        batch.push(
            json!({ "id": self.alloc_id(), "method": "Target.detachFromTarget", "params": { "sessionId": sid } }),
        );
        self.pipe.send_batch(&batch);
        effects
    }

    pub(super) fn handle_binding_call(&mut self, sid: &str, payload: Value) -> Vec<ExtEffect> {
        let mut effects = Vec::new();
        let Some(sess_ext_id) = self.sessions.get(sid).map(|s| s.ext_id.clone()) else {
            return effects;
        };
        let op = payload.get("op").and_then(Value::as_str).unwrap_or("");
        match op {
            "shim_ready" => {
                if let Some(sess) = self.sessions.get_mut(sid) {
                    sess.shimmed = true;
                }
                if let Some(cid) = self.active_chromium_tab_id_for(&sess_ext_id) {
                    self.push_to_session(sid, &json!({ "kind": "active_tab", "tabId": cid }));
                }
                self.trigger_tab_id_probe_for(&sess_ext_id);
            }
            "subscribe" => {
                let Some(name) = payload.get("name").and_then(Value::as_str) else {
                    return effects;
                };
                // Exact allow-list of supported events (prevents unbounded `subscribers` OOM).
                if !rpc::is_supported_event(name) {
                    return effects;
                }
                let allowed =
                    self.extensions.get(&sess_ext_id).is_some_and(|e| rpc::is_event_allowed(&e.manifest, name));
                if !allowed {
                    return effects;
                }
                let listen = payload.get("listen").and_then(Value::as_bool).unwrap_or(true);
                let is_sw = self.sessions.get(sid).is_some_and(|s| s.kind == SessionKind::ServiceWorker);
                let ext_version = self
                    .is_loaded_extension(&sess_ext_id)
                    .then(|| self.extensions.get(&sess_ext_id).map(|e| e.manifest.version.clone()))
                    .flatten();
                if listen {
                    self.subscribers
                        .entry(name.to_owned())
                        .or_default()
                        .entry(sess_ext_id.clone())
                        .or_default()
                        .insert(sid.to_owned());
                    if name == "tabs.onActivated" {
                        self.announce_active_tab_for(&sess_ext_id);
                    }
                    if is_sw
                        && super::super::sw_wake::is_wakeable_event(name)
                        && let Some(ref version) = ext_version
                    {
                        self.sw_wake.record_sw_listener(&sess_ext_id, version, name, true);
                        // Atomically drain and deliver any queued wake events for this event
                        // strictly once to the woken service worker session.
                        for (ev_name, ev_args) in self.sw_wake.take_matching(&sess_ext_id, name) {
                            let msg = json!({ "kind": "event", "name": ev_name, "args": ev_args });
                            self.push_to_session(sid, &msg);
                        }
                    }
                } else if let Some(by_ext) = self.subscribers.get_mut(name)
                    && let Some(set) = by_ext.get_mut(&sess_ext_id)
                {
                    set.remove(sid);
                    let any_sw_left = set
                        .iter()
                        .any(|other| self.sessions.get(other).is_some_and(|s| s.kind == SessionKind::ServiceWorker));
                    if is_sw
                        && !any_sw_left
                        && super::super::sw_wake::is_wakeable_event(name)
                        && let Some(ref version) = ext_version
                    {
                        self.sw_wake.record_sw_listener(&sess_ext_id, version, name, false);
                    }
                    if set.is_empty() {
                        by_ext.remove(&sess_ext_id);
                    }
                    if by_ext.is_empty() {
                        self.subscribers.remove(name);
                    }
                }
            }
            "popup_size" => {
                if self.sessions.get(sid).is_some_and(|s| s.kind == SessionKind::PopupPage)
                    && let (Some(w), Some(h)) =
                        (payload.get("width").and_then(Value::as_u64), payload.get("height").and_then(Value::as_u64))
                {
                    let clamped = (w.clamp(25, 800) as u32, h.clamp(25, 600) as u32);
                    let changed = self.sessions.get(sid).is_none_or(|s| s.last_popup_size != Some(clamped));
                    if changed && self.allow_popup_resize(&sess_ext_id) {
                        if let Some(s) = self.sessions.get_mut(sid) {
                            s.last_popup_size = Some(clamped);
                        }
                        effects.push(ExtEffect::PopupResized {
                            ext_id: sess_ext_id,
                            width: clamped.0,
                            height: clamped.1,
                        });
                    }
                }
            }
            "self_tab" => {
                // Binding an extension page's own Chromium tab ID (`tabs.ts:345-349`); strictly
                // restricted to `ExtensionPage` sessions and re-validated against `visible_tabs` +
                // `extension_id_from_url == ext_id` in `rpc.rs` so no page can forge another tab.
                if let Some(cid_i64) = payload.get("id").and_then(Value::as_i64)
                    && cid_i64 > 0
                    && cid_i64 < (i32::MAX - 1024) as i64
                    && let Some(sess) = self.sessions.get_mut(sid)
                    && sess.kind == SessionKind::ExtensionPage
                {
                    sess.chromium_tab_id = Some(cid_i64 as i32);
                }
            }
            "tab_seen" => {
                // Scoped strictly to `sess_ext_id` and bounded around `seed_session_id` so one
                // extension can never poison another extension's tab IDs (`review-rd294.md` #6).
                if let (Some(cid_i64), Some(url)) =
                    (payload.get("id").and_then(Value::as_i64), payload.get("url").and_then(Value::as_str))
                    && cid_i64 > 0
                    && cid_i64 < (i32::MAX - 1024) as i64
                {
                    self.reconcile_chromium_tab_id(&sess_ext_id, cid_i64 as i32, url);
                }
            }
            "probe_tabs_reply" => {
                // Strictly require matching `ext_id`, `probe_id`, AND `sid` against `probe_in_flight`.
                let probe_id = payload.get("probeId").and_then(Value::as_i64);
                let matched = self
                    .probe_in_flight
                    .get(&sess_ext_id)
                    .is_some_and(|p| Some(p.probe_id) == probe_id && p.sid == sid);
                if !matched {
                    return effects;
                }
                let in_flight = self.probe_in_flight.remove(&sess_ext_id).unwrap();
                if let Some(found) = payload.get("found").and_then(Value::as_array) {
                    self.apply_probed_tabs_for(&sess_ext_id, found, &in_flight.candidates);
                }
                effects.extend(self.flush_pending_rpcs_for(&sess_ext_id));
            }
            "call" => {
                self.metrics.rpc_calls += 1;
                let req_id = payload.get("reqId").and_then(Value::as_i64).unwrap_or(0);
                let name = payload.get("name").and_then(Value::as_str).unwrap_or("").to_owned();
                let args = payload.get("args").and_then(Value::as_array).cloned().unwrap_or_default();
                let needs_tab_ids = matches!(
                    name.as_str(),
                    "tabs.query"
                        | "tabs.get"
                        | "tabs.getCurrent"
                        | "windows.get"
                        | "windows.getCurrent"
                        | "windows.getLastFocused"
                        | "windows.getAll"
                );
                if needs_tab_ids
                    && self.has_unbound_visible_tab_for(&sess_ext_id)
                    && self.seed_session_id.is_some()
                    && self.pending_rpcs.len() < MAX_PENDING_RPCS
                {
                    self.pending_rpcs.push(PendingRpc {
                        session_id: sid.to_owned(),
                        ext_id: sess_ext_id.clone(),
                        req_id,
                        name,
                        args,
                    });
                    self.trigger_tab_id_probe_for(&sess_ext_id);
                    return effects;
                }
                effects.extend(self.dispatch_rpc(sid, &sess_ext_id, req_id, &name, &args));
            }
            _ => {}
        }
        effects
    }
}
