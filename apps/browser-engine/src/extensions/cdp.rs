//! CDP session attachment, service worker / extension page shim injection, SW restart handling,
//! default-world & off-origin binding enforcement, bounded probe/timeout handling, and
//! deterministic Chromium `tabId` probing.

#![forbid(unsafe_code)]

mod reply;

mod attachment;
mod probes;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::manifest::{extension_id_from_url, is_valid_ext_id};
use super::{
    AttachedSession, ExecutionContextMeta, ExpectedTarget, ExtEffect, ExtensionHost, PendingRpc, ProbeInFlight,
    SessionKind, rpc, shim_source,
};

const MAX_METRIC_SAMPLES: usize = 256;
const MAX_PENDING_RPCS: usize = 256;
const MAX_BINDING_PAYLOAD_BYTES: usize = 256 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

impl ExtensionHost {
    pub fn on_cdp_message(&mut self, msg: Value) -> Vec<ExtEffect> {
        let mut effects = Vec::new();
        if let Some(id) = msg.get("id").and_then(Value::as_i64) {
            return self.handle_cdp_reply(id, &msg);
        }
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            return effects;
        };
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let session_id = msg.get("sessionId").and_then(Value::as_str).map(str::to_owned);

        match method {
            "Target.attachedToTarget" => effects.extend(self.handle_attached(&params)),
            "Target.detachedFromTarget" => {
                if let Some(sid) = params.get("sessionId").and_then(Value::as_str) {
                    self.cleanup_detached_session(sid);
                }
            }
            "Runtime.exceptionThrown" => {
                if let Some(sid) = session_id
                    && let Some(ext_id) = self
                        .sessions
                        .get(&sid)
                        .filter(|s| s.kind == SessionKind::ServiceWorker)
                        .map(|s| s.ext_id.clone())
                {
                    self.metrics.sw_uncaught_exceptions += 1;
                    if self.metrics.sw_exception_samples.len() < 16 {
                        let details = params.get("exceptionDetails");
                        let desc = details
                            .and_then(|d| d.pointer("/exception/description").or_else(|| d.get("text")))
                            .and_then(Value::as_str)
                            .unwrap_or("uncaught exception");
                        let sample: String = format!("{ext_id}: {desc}").chars().take(200).collect();
                        self.metrics.sw_exception_samples.push(sample);
                    }
                }
            }
            "Fetch.requestPaused" => {
                if let Some(sid) = session_id
                    && let Some(req_id) = params.get("requestId").and_then(Value::as_str)
                {
                    // Any request matching our `file://*` / `blob:file://*` Fetch patterns from
                    // an extension service worker, offscreen document, or extension page fails
                    // closed immediately (`review-rd274.md` §2).
                    let _ = self.send_cdp(
                        "Fetch.failRequest",
                        json!({ "requestId": req_id, "errorReason": "BlockedByClient" }),
                        Some(&sid),
                    );
                }
            }
            "Page.frameNavigated" => {
                if let Some(sid) = session_id
                    && let Some(frame) = params.get("frame")
                    && frame.get("parentId").is_none()
                    && let Some(url) = frame.get("url").and_then(Value::as_str)
                {
                    let frame_id = frame.get("id").and_then(Value::as_str).map(str::to_owned);
                    let should_detach = match self.sessions.get_mut(&sid) {
                        Some(sess) if sess.kind != SessionKind::ServiceWorker => {
                            if extension_id_from_url(url) == Some(sess.ext_id.as_str()) {
                                sess.main_frame_id = frame_id;
                                sess.url = url.to_owned();
                                false
                            } else {
                                // Main frame left `chrome-extension://<ext_id>/` (or an initially
                                // blank target turned out to be a web/isolated tab): detach NOW.
                                true
                            }
                        }
                        _ => false,
                    };
                    if should_detach {
                        self.detach_session(&sid);
                    }
                }
            }
            "Runtime.executionContextCreated" => {
                if let Some(sid) = session_id
                    && let Some(ctx) = params.get("context")
                    && let Some(ctx_id) = ctx.get("id").and_then(Value::as_i64)
                    && let Some(sess) = self.sessions.get_mut(&sid)
                {
                    let origin =
                        ctx.get("origin").and_then(Value::as_str).unwrap_or("").trim_end_matches('/').to_owned();
                    let aux = ctx.get("auxData");
                    let (is_default, ctx_type, frame_id) = if sess.kind == SessionKind::ServiceWorker {
                        (true, "default".to_owned(), None)
                    } else {
                        let def = aux.and_then(|a| a.get("isDefault")).and_then(Value::as_bool).unwrap_or(false);
                        let ty = aux.and_then(|a| a.get("type")).and_then(Value::as_str).unwrap_or("").to_owned();
                        let fid = aux.and_then(|a| a.get("frameId")).and_then(Value::as_str).map(str::to_owned);
                        if def
                            && ty == "default"
                            && sess.main_frame_id.is_none()
                            && extension_id_from_url(&origin) == Some(sess.ext_id.as_str())
                        {
                            sess.main_frame_id = fid.clone();
                        }
                        (def, ty, fid)
                    };
                    self.execution_contexts
                        .insert((sid, ctx_id), ExecutionContextMeta { origin, is_default, ctx_type, frame_id });
                }
            }
            "Runtime.executionContextDestroyed" => {
                if let Some(sid) = session_id
                    && let Some(ctx_id) = params.get("executionContextId").and_then(Value::as_i64)
                {
                    self.execution_contexts.remove(&(sid.clone(), ctx_id));
                    if self.sessions.get(&sid).is_some_and(|s| s.kind == SessionKind::ServiceWorker)
                        && !self.execution_contexts.keys().any(|(s, _)| s == &sid)
                    {
                        self.remove_session_subscribers(&sid);
                    }
                }
            }
            "Runtime.executionContextsCleared" => {
                if let Some(sid) = session_id {
                    self.execution_contexts.retain(|(s, _), _| s != &sid);
                    if self.sessions.get(&sid).is_some_and(|s| s.kind == SessionKind::ServiceWorker) {
                        self.remove_session_subscribers(&sid);
                    }
                }
            }
            "Inspector.targetCrashed" => {
                if let Some(sid) = session_id
                    && let Some(sess) = self.sessions.get_mut(&sid)
                {
                    sess.shimmed = false;
                    sess.pending_shim_eval_id = None;
                    sess.setup_failed = false;
                    sess.setup_pending = 0;
                    sess.resume_when_ready = None;
                    sess.fetch_confirmed = false;
                    self.execution_contexts.retain(|(s, _), _| s != &sid);
                    self.pending_setup_cmds.retain(|_, s| s != &sid);
                    self.pending_fetch_resume.retain(|_, (s, _)| s != &sid);
                    self.pending_loaded_resume.retain(|(s, _)| s != &sid);
                    self.remove_session_subscribers(&sid);
                }
            }
            "Inspector.targetReloadedAfterCrash" => {
                if let Some(sid) = session_id
                    && let Some((kind, is_iframe)) = self.sessions.get_mut(&sid).map(|sess| {
                        sess.attach_started = Instant::now();
                        sess.pause_started = None;
                        sess.pending_shim_eval_id = None;
                        sess.was_paused = true;
                        sess.setup_failed = false;
                        sess.setup_pending = 0;
                        sess.resume_when_ready = None;
                        sess.fetch_confirmed = false;
                        sess.shimmed = false;
                        (sess.kind, sess.is_iframe)
                    })
                {
                    self.execution_contexts.retain(|(s, _), _| s != &sid);
                    self.pending_setup_cmds.retain(|_, s| s != &sid);
                    self.pending_fetch_resume.retain(|_, (s, _)| s != &sid);
                    self.pending_loaded_resume.retain(|(s, _)| s != &sid);
                    self.remove_session_subscribers(&sid);
                    let fetch_id = self.alloc_id();
                    self.pending_fetch_resume.insert(fetch_id, (sid.clone(), true));
                    let batch = match kind {
                        SessionKind::ServiceWorker => vec![
                            json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "Runtime.enable", "params": {} }),
                            auto_attach_cmd(self.alloc_setup_id(&sid), &sid),
                            json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "Runtime.addBinding", "params": { "name": "__ocExtCall" } }),
                            json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "Debugger.enable", "params": {} }),
                            json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "EventBreakpoints.setInstrumentationBreakpoint", "params": { "eventName": "scriptFirstStatement" } }),
                            fetch_enable_cmd(fetch_id, &sid),
                        ],
                        SessionKind::FileGuardOnly => {
                            let mut cmds = vec![auto_attach_cmd(self.alloc_setup_id(&sid), &sid)];
                            if is_iframe {
                                // Re-apply iframe API lockdown on crash reload (READER-7 #592 R2).
                                cmds.push(json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "Page.enable", "params": {} }));
                                cmds.push(json!({
                                    "id": self.alloc_setup_id(&sid),
                                    "sessionId": sid,
                                    "method": "Page.addScriptToEvaluateOnNewDocument",
                                    "params": { "source": IFRAME_LOCKDOWN_JS }
                                }));
                            }
                            cmds.push(fetch_enable_cmd(fetch_id, &sid));
                            cmds
                        }
                        SessionKind::ExtensionPage | SessionKind::PopupPage | SessionKind::SeedProbe => {
                            let mut cmds = vec![
                                json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "Runtime.enable", "params": {} }),
                                json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "Page.enable", "params": {} }),
                                auto_attach_cmd(self.alloc_setup_id(&sid), &sid),
                            ];
                            if kind != SessionKind::SeedProbe {
                                let ext_id = self.sessions.get(&sid).map(|s| s.ext_id.clone()).unwrap_or_default();
                                let perms = self
                                    .extensions
                                    .get(&ext_id)
                                    .map(|e| e.manifest.permissions.as_slice())
                                    .unwrap_or(&[]);
                                let code = shim_source(kind == SessionKind::PopupPage, perms);
                                cmds.push(json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "Runtime.addBinding", "params": { "name": "__ocExtCall" } }));
                                cmds.push(json!({ "id": self.alloc_setup_id(&sid), "sessionId": sid, "method": "Page.addScriptToEvaluateOnNewDocument", "params": { "source": code } }));
                            }
                            cmds.push(fetch_enable_cmd(fetch_id, &sid));
                            cmds
                        }
                    };
                    // `Runtime.runIfWaitingForDebugger` is deferred until BOTH `fetch_id` AND every
                    // setup command in `batch` reply cleanly (READER-7 #592 R1).
                    self.pipe.send_batch(&batch);
                }
            }
            "Debugger.paused" => {
                if let Some(sid) = session_id
                    && let Some((kind, ext_id)) = self.sessions.get(&sid).map(|s| (s.kind, s.ext_id.clone()))
                {
                    let perms = self.extensions.get(&ext_id).map(|e| e.manifest.permissions.as_slice()).unwrap_or(&[]);
                    let code = shim_source(kind == SessionKind::PopupPage, perms);
                    let pause_now = Instant::now();
                    let eval_id = self.send_cdp(
                        "Runtime.evaluate",
                        json!({ "expression": code, "returnByValue": true }),
                        Some(&sid),
                    );
                    if let Some(s) = self.sessions.get_mut(&sid) {
                        s.pause_started = Some(pause_now);
                        s.pending_shim_eval_id = Some(eval_id);
                    }
                }
            }
            "Runtime.bindingCalled" => {
                if let Some(sid) = session_id
                    && params.get("name").and_then(Value::as_str) == Some("__ocExtCall")
                    && let Some(payload_str) = params.get("payload").and_then(Value::as_str)
                    && payload_str.len() <= MAX_BINDING_PAYLOAD_BYTES
                    && let Ok(payload) = serde_json::from_str::<Value>(payload_str)
                {
                    // Defense-in-depth (`review-rd274.md` §3):
                    // 1. Require tracked `executionContextId` origin == `chrome-extension://<ext_id>`.
                    // 2. For pages/popups, strictly require `isDefault == true && type == "default"`
                    //    (rejecting content-script isolated worlds) AND main frame match.
                    // 3. Drop invalid sub-frame / isolated-world calls without detaching the parent
                    //    extension page (prevents a web iframe inside an extension page from DoS-ing it).
                    let ctx_id = params.get("executionContextId").and_then(Value::as_i64);
                    let check = (|| -> Option<(bool, bool)> {
                        let sess = self.sessions.get(&sid)?;
                        let meta = ctx_id.and_then(|cid| self.execution_contexts.get(&(sid.clone(), cid)))?;
                        let origin_ok = extension_id_from_url(&meta.origin) == Some(sess.ext_id.as_str());
                        let world_ok = match sess.kind {
                            SessionKind::ServiceWorker => true,
                            SessionKind::FileGuardOnly | SessionKind::SeedProbe => false,
                            SessionKind::ExtensionPage | SessionKind::PopupPage => {
                                let frame_ok = sess.main_frame_id.is_none() || meta.frame_id == sess.main_frame_id;
                                meta.is_default && meta.ctx_type == "default" && frame_ok
                            }
                        };
                        let is_main_world_violation = sess.kind == SessionKind::ServiceWorker
                            || (meta.is_default
                                && (sess.main_frame_id.is_none() || meta.frame_id == sess.main_frame_id));
                        Some((origin_ok && world_ok, is_main_world_violation))
                    })();
                    match check {
                        Some((true, _)) => effects.extend(self.handle_binding_call(&sid, payload)),
                        Some((false, true)) => self.detach_session(&sid),
                        _ => {}
                    }
                }
            }
            "Page.loadEventFired" => {
                if let Some(sid) = session_id
                    && self.sessions.get(&sid).is_some_and(|s| s.kind == SessionKind::SeedProbe)
                    && self.seed_eval_id.is_none()
                {
                    let eval_id = self.send_cdp(
                        "Runtime.evaluate",
                        json!({
                            "expression": "new Promise(r => chrome.tabs.getCurrent(t => r(t ? t.id : -1)))",
                            "awaitPromise": true,
                            "returnByValue": true
                        }),
                        Some(&sid),
                    );
                    self.seed_eval_id = Some(eval_id);
                }
            }
            _ => {}
        }
        effects
    }

    pub(super) fn tick_timeouts(&mut self) -> Vec<ExtEffect> {
        let mut effects = Vec::new();
        let expired: Vec<(String, String)> = self
            .probe_in_flight
            .iter()
            .filter(|(_, p)| p.sent_at.elapsed() >= PROBE_TIMEOUT)
            .map(|(ext_id, p)| (ext_id.clone(), p.sid.clone()))
            .collect();
        for (ext_id, stale_sid) in expired {
            self.failed_probe_sessions.insert(stale_sid);
            self.probe_in_flight.remove(&ext_id);
            self.trigger_tab_id_probe_for(&ext_id);
            if !self.probe_in_flight.contains_key(&ext_id) {
                effects.extend(self.flush_pending_rpcs_for(&ext_id));
            }
        }
        effects
    }

    pub(super) fn on_frame_dropped(&mut self) -> Vec<ExtEffect> {
        let mut effects = Vec::new();
        let dropped: Vec<(String, ProbeInFlight)> = self.probe_in_flight.drain().collect();
        for (ext_id, probe) in dropped {
            self.failed_probe_sessions.insert(probe.sid);
            self.trigger_tab_id_probe_for(&ext_id);
            if !self.probe_in_flight.contains_key(&ext_id) {
                effects.extend(self.flush_pending_rpcs_for(&ext_id));
            }
        }
        effects
    }

    pub(super) fn on_pipe_closed(&mut self) -> Vec<ExtEffect> {
        let mut effects = Vec::new();
        self.probe_in_flight.clear();
        self.pending_rpcs.clear();
        for (ext_id, ids) in std::mem::take(&mut self.notifications) {
            effects.extend(
                ids.into_iter().map(|notif_id| ExtEffect::NotificationClear { ext_id: ext_id.clone(), notif_id }),
            );
        }
        if !self.filters_ready_emitted {
            self.filters_ready_emitted = true;
            effects.push(ExtEffect::FiltersReady);
        }
        for (_, ext_id) in std::mem::take(&mut self.pending_uninstall_cmd) {
            effects.push(ExtEffect::ExtensionUninstalled {
                ext_id,
                ok: false,
                error: Some("Extension CDP pipe closed.".into()),
            });
        }
        for (_, ext_id) in std::mem::take(&mut self.pending_uninstall_upgrade) {
            effects.push(ExtEffect::ExtensionUninstalled {
                ext_id,
                ok: false,
                error: Some("Extension CDP pipe closed.".into()),
            });
        }
        for (_, ext_id) in std::mem::take(&mut self.pending_reload_cmd) {
            self.extensions.remove(&ext_id);
            effects.push(ExtEffect::ExtensionReloaded {
                ext_id,
                ok: false,
                error: Some("Extension CDP pipe closed.".into()),
            });
        }
        effects
    }

    fn detach_session(&mut self, sid: &str) {
        self.cleanup_detached_session(sid);
        let _ = self.send_cdp("Target.detachFromTarget", json!({ "sessionId": sid }), None);
    }

    fn cleanup_detached_session(&mut self, sid: &str) {
        if let Some(removed) = self.sessions.remove(sid)
            && removed.kind == SessionKind::ServiceWorker
            && !removed.target_id.is_empty()
            && let Some(dups) = self.deferred_dup_sw_detaches.remove(&removed.target_id)
        {
            // Primary SW detached before `Fetch.enable` confirmed: detach any queued duplicate
            // sessions WITHOUT sending `Runtime.runIfWaitingForDebugger` (fail closed).
            for (dup_sid, _) in dups {
                let _ = self.send_cdp("Target.detachFromTarget", json!({ "sessionId": dup_sid }), None);
            }
        }
        self.deferred_dup_sw_detaches.retain(|_, list| {
            list.retain(|(dup_sid, _)| dup_sid != sid);
            !list.is_empty()
        });
        self.execution_contexts.retain(|(s, _), _| s != sid);
        self.pending_setup_cmds.retain(|_, s| s != sid);
        self.pending_fetch_resume.retain(|_, (s, _)| s != sid);
        self.pending_loaded_resume.retain(|(s, _)| s != sid);
        self.failed_probe_sessions.remove(sid);
        let detached_probe_ext =
            self.probe_in_flight.iter().find(|(_, p)| p.sid == sid).map(|(ext_id, _)| ext_id.clone());
        if let Some(ext_id) = detached_probe_ext {
            self.probe_in_flight.remove(&ext_id);
            self.trigger_tab_id_probe_for(&ext_id);
        }
        self.remove_session_subscribers(sid);
    }

    fn remove_session_subscribers(&mut self, sid: &str) {
        self.subscribers.retain(|_, by_ext| {
            by_ext.retain(|_, set| {
                set.remove(sid);
                !set.is_empty()
            });
            !by_ext.is_empty()
        });
    }

    fn alloc_setup_id(&mut self, sid: &str) -> i64 {
        let id = self.alloc_id();
        self.pending_setup_cmds.insert(id, sid.to_owned());
        if let Some(sess) = self.sessions.get_mut(sid) {
            sess.setup_pending = sess.setup_pending.saturating_add(1);
        }
        id
    }

    fn try_complete_session_setup(&mut self, sid: &str) {
        let ready = self.sessions.get_mut(sid).and_then(|sess| {
            if sess.setup_failed || sess.setup_pending > 0 {
                return None;
            }
            let should_resume = sess.resume_when_ready.take()?;
            sess.fetch_confirmed = true;
            Some((sess.ext_id.clone(), should_resume))
        });
        if let Some((ext_id, should_resume)) = ready {
            if self.extensions.get(&ext_id).is_some_and(|e| e.loaded) {
                self.resume_confirmed_session(sid, should_resume);
            } else if !self.pending_loaded_resume.iter().any(|(s, _)| s == sid) {
                self.pending_loaded_resume.push((sid.to_owned(), should_resume));
            }
        }
    }
}

const IFRAME_LOCKDOWN_JS: &str = r#"(() => {
  const allowed = new Set(["runtime", "i18n", "storage", "dom"]);
  const alwaysLock = [
    "tabs", "windows", "action", "browserAction", "pageAction", "contextMenus", "webNavigation",
    "downloads", "management", "notifications", "permissions", "history", "bookmarks", "sessions",
    "privacy", "fontSettings", "identity", "sidePanel", "search", "contentSettings",
    "desktopCapture", "tabCapture", "pageCapture", "webAuthenticationProxy", "browsingData",
    "system", "userScripts", "tts", "ttsEngine", "debugger", "proxy", "topSites", "readingList",
    "tabGroups", "omnibox", "devtools", "extension", "commands", "webRequest",
    "declarativeNetRequest", "scripting", "offscreen", "cookies", "alarms", "idle", "power",
    "app", "csi", "loadTimes", "gcm", "instanceID", "declarativeContent"
  ];
  const lockProp = (obj, prop) => {
    try { Object.defineProperty(obj, prop, { value: undefined, configurable: false, enumerable: false, writable: false }); } catch {}
  };
  for (const rootName of ["chrome", "browser"]) {
    let root;
    try { root = globalThis[rootName]; } catch { continue; }
    if (!root || typeof root !== "object") continue;
    let keys = [];
    try { keys = Object.getOwnPropertyNames(root); } catch {}
    for (const k of keys) {
      if (!allowed.has(k)) lockProp(root, k);
    }
    for (const api of alwaysLock) lockProp(root, api);
    try {
      const rt = root.runtime;
      if (rt && typeof rt === "object") {
        lockProp(rt, "connectNative");
        lockProp(rt, "sendNativeMessage");
      }
    } catch {}
  }
})();"#;

fn push_bounded(vec: &mut Vec<u64>, val: u64) {
    if vec.len() < MAX_METRIC_SAMPLES {
        vec.push(val);
    }
}

fn fetch_enable_cmd(id: i64, sid: &str) -> Value {
    json!({
        "id": id,
        "sessionId": sid,
        "method": "Fetch.enable",
        "params": {
            "patterns": [
                { "urlPattern": "file://*" },
                { "urlPattern": "blob:file://*" },
                { "urlPattern": "filesystem:file://*" }
            ]
        }
    })
}

fn auto_attach_cmd(id: i64, sid: &str) -> Value {
    json!({
        "id": id,
        "sessionId": sid,
        "method": "Target.setAutoAttach",
        "params": {
            "autoAttach": true,
            "waitForDebuggerOnStart": true,
            "flatten": true
        }
    })
}
