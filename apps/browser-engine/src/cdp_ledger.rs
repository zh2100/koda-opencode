//! Typed and raw agent CDP dispatch, reply checks and event forwarding for one tab. Every frame,
//! session, context and object rule is decided by `EngineCdpLedger` (`frame_authority.rs`); the
//! app never decides one.

mod dispatch;
pub(crate) use dispatch::*;
mod replies;
use replies::scrub_preview_urls;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::output::Output;
use crate::wire::{EngineMsg, TabSnapshot};
use cef::rc::Rc as _;
use cef::{
    Browser, DevToolsMessageObserver, ImplBrowserHost, ImplDevToolsMessageObserver, WrapDevToolsMessageObserver,
    wrap_dev_tools_message_observer,
};

use serde_json::Value;

pub use crate::frame_authority::EngineCdpLedger;
use crate::frame_authority::{Dispatch, Post, Reach};

const EXTENSION_SURFACE: &str =
    "Agent browser tools cannot read or act on extension pages or tabs with extension frames.";

pub enum CdpPending {
    /// An app call. `typed` carries what a typed reply still needs and the call's session; a raw
    /// call (`None`) is refused at reply time on any extension frame.
    /// `reach` is what an agent call on a controlled `Default` tab can act in, checked again
    /// against inherited grants when the reply comes back (`None`: not checked).
    Raw {
        request_id: u64,
        max_bytes: usize,
        typed: Option<(Post, Option<String>)>,
        reach: Option<Reach>,
        is_tracing_start: bool,
    },
    InputGuard,
    CookieCount(u64),
    ClearSite {
        request_id: u64,
        origin: String,
    },
    /// The person's Copy image (`menu_extras.rs`): the image's bytes, an isolated world in its
    /// frame, then the PNG re-encode (falling back to the frame's DOM `<img>` under CSP
    /// `sandbox` and CEF's `download_image`). Nothing of it reaches an agent.
    CopyImageContent {
        frame_id: String,
        url: String,
    },
    CopyImageWorld {
        source: crate::menu_extras::CopyImageSource,
    },
    CopyImageEncode {
        url: String,
    },
    /// Host-bridged text Copy/Cut (`menu_extras.rs`): isolated world then DOM selection read.
    CopySelectionWorld {
        cut: bool,
        session_id: Option<String>,
    },
    CopySelectionRead {
        cut: bool,
    },
}

pub struct PendingClear {
    pub tab_id: u64,
    pub request_id: u64,
    pub origin: String,
    pub cookies: Vec<(String, String, String)>,
}

wrap_dev_tools_message_observer! {
    pub struct TabCdpObserver {
        tab_id: u64,
        is_popup: bool,
        isolated: bool,
        is_preview: bool,
        preview: Option<Arc<crate::preview::PreviewGrant>>,
        snap: Arc<Mutex<TabSnapshot>>,
        id_map: Arc<Mutex<HashMap<i32, CdpPending>>>,
        internal_picked: Arc<Mutex<Vec<i64>>>,
        pending_clears: Arc<Mutex<Vec<PendingClear>>>,
        cdp_ledger: Arc<Mutex<crate::cdp_ledger::EngineCdpLedger>>,
        passkeys: Arc<crate::passkeys::TabPasskeyGate>,
        media_gate: Arc<crate::media_gate::TabMediaGate>,
        notification_gate: Arc<crate::notification_gate::TabNotificationGate>,
        clipboard_gate: Arc<crate::clipboard_gate::TabClipboardGate>,
        allowed_ext_ids: Arc<Mutex<Vec<String>>>,
        context_ready: Arc<std::sync::atomic::AtomicBool>,
        prompt_shared: crate::prompts::PromptShared,
        input_guard: Arc<Mutex<crate::input_guard::InputGuard>>,
        emulation_scale: Arc<std::sync::atomic::AtomicU32>,
        next_cdp_id: Arc<std::sync::atomic::AtomicI32>,
        prompts: Arc<crate::prompts::TabPrompts>,
        permissions: Arc<crate::permissions::PermissionTracker>,
        extensions_active: bool,
        events: std::sync::mpsc::Sender<crate::Event>,
        out_tx: Output,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            browser: Option<&mut Browser>,
            message_id: i32,
            success: i32,
            result: Option<&[u8]>,
        ) {
            if message_id >= crate::frame_authority::INTERNAL_ID_BASE {
                let body = result.and_then(|b| serde_json::from_slice::<Value>(b).ok());
                let send = self.cdp_ledger.lock().unwrap().on_internal_reply(message_id, success != 0, body.as_ref());
                self.send_all(browser.as_deref(), send.unwrap_or_default());
                return;
            }
            if message_id >= crate::extensions::sw_wake::SW_WAKE_ID_BASE {
                return;
            }
            if message_id >= crate::passkeys::PASSKEY_ID_BASE {
                if message_id >= crate::clipboard_gate::CLIPBOARD_GATE_ID_BASE {
                    let body = result.and_then(|b| serde_json::from_slice::<Value>(b).ok());
                    if let Some(rm) = self.clipboard_gate.on_reply(message_id, success != 0, body.as_ref()) {
                        self.send_all(browser.as_deref(), vec![rm]);
                    }
                    if let Some(url) = self.clipboard_gate.take_first_load()
                        && let Some(frame) = browser.as_deref().and_then(cef::ImplBrowser::main_frame)
                    {
                        self.prompts.set_pending_top_url(Some(url.clone()));
                        cef::ImplFrame::load_url(&frame, Some(&cef::CefString::from(url.as_str())));
                    }
                    return;
                }
                if self.passkeys.on_reply(message_id, success != 0) {
                    let _ = self.out_tx.send(EngineMsg::Refused {
                        tab_id: self.tab_id,
                        reason: "browser.passkeys.unrestricted".to_owned(),
                    });
                }
                // Agent commands held for this reply run (or are refused) on the loop's next turn
                // (`EngineManager::release_passkey_held`).
                let _ = self.events.send(crate::Event::Pump(0));
                return;
            }
            let Some(pending) = self.id_map.lock().unwrap().remove(&message_id) else {
                return;
            };
            if matches!(pending, CdpPending::InputGuard) {
                if let Some(req_id) = self.input_guard.lock().unwrap().active_request_id(message_id)
                    && self.refuse_reply(browser.as_deref(), req_id, Some(&Reach::WholeTab))
                {
                    let (evict, wake) = self.input_guard.lock().unwrap().abort_msg_id(self.tab_id, message_id, &self.out_tx, None);
                    {
                        let mut map = self.id_map.lock().unwrap();
                        for mid in evict { map.remove(&mid); }
                    }
                    if wake {
                        let _ = self.events.send(crate::Event::Pump(0));
                    }
                    return;
                }
                let val = result.and_then(|b| serde_json::from_slice::<Value>(b).ok()).unwrap_or(Value::Null);
                let wake = self.input_guard.lock().unwrap().on_reply(
                    self.tab_id,
                    message_id,
                    success != 0,
                    val,
                    browser.as_deref(),
                    self.is_popup,
                    self.isolated,
                    self.is_preview,
                    &self.snap,
                    &self.prompts,
                    &self.permissions,
                    &self.cdp_ledger,
                    &self.emulation_scale,
                    &self.next_cdp_id,
                    &self.out_tx,
                );
                if wake {
                    let _ = self.events.send(crate::Event::Pump(0));
                }
                return;
            }
            if let CdpPending::CopyImageContent { .. }
                | CdpPending::CopyImageWorld { .. }
                | CdpPending::CopyImageEncode { .. } = pending
            {
                // A reply larger than any image the engine sends on is rejected before it is parsed.
                let fits = result.is_none_or(|b| b.len() <= crate::menu_extras::MAX_COPIED_IMAGE_B64 + 65_536);
                let val = if fits {
                    result.and_then(|b| serde_json::from_slice::<Value>(b).ok())
                } else {
                    None
                };
                self.copy_image_step(browser.as_deref(), pending, success != 0, fits, val.as_ref());
                return;
            }
            if let CdpPending::CopySelectionWorld { .. } | CdpPending::CopySelectionRead { .. } = pending {
                let fits = result.is_some_and(|b| b.len() <= crate::menu_extras::MAX_COPIED_TEXT_BYTES + 65_536);
                if success != 0 && fits {
                    let val = result.and_then(|b| serde_json::from_slice::<Value>(b).ok()).unwrap_or(Value::Null);
                    self.copy_selection_step(browser.as_deref(), pending, &val);
                }
                return;
            }
            // Guard 1b (reply-side choke point): re-check committed origin uniformly before ANY
            // `CdpPending` variant (`Raw`, `CookieCount`, `ClearSite`) leaves the engine.
            let (CdpPending::Raw { request_id, .. }
            | CdpPending::CookieCount(request_id)
            | CdpPending::ClearSite { request_id, .. }) = &pending
            else {
                unreachable!()
            };
            let reach = match &pending {
                CdpPending::Raw { reach, .. } => reach.as_ref(),
                _ => None,
            };
            let is_tracing_start = matches!(pending, CdpPending::Raw { is_tracing_start: true, .. });
            if self.refuse_reply(browser.as_deref(), *request_id, reach) {
                if is_tracing_start {
                    self.release_trace_start(browser.as_deref(), success != 0);
                }
                return;
            }
            if let CdpPending::Raw { request_id, max_bytes, typed, reach, is_tracing_start } = pending {
                // Enforce hard byte cap BEFORE parsing JSON or forwarding across IPC.
                if result.is_some_and(|b| b.len() > max_bytes) {
                    if is_tracing_start {
                        self.release_trace_start(browser.as_deref(), success != 0);
                    }
                    return self.too_big(request_id, max_bytes);
                }
                let val = result
                    .and_then(|b| serde_json::from_slice::<Value>(b).ok())
                    .unwrap_or(Value::Null);
                return self.finish_reply(browser.as_deref(), request_id, typed, reach.is_some(), is_tracing_start, success != 0, val);
            }
            let val = result
                .and_then(|b| serde_json::from_slice::<Value>(b).ok())
                .unwrap_or(Value::Null);
            match pending {
                CdpPending::Raw { .. }
                | CdpPending::InputGuard
                | CdpPending::CopyImageContent { .. }
                | CdpPending::CopyImageWorld { .. }
                | CdpPending::CopyImageEncode { .. }
                | CdpPending::CopySelectionWorld { .. }
                | CdpPending::CopySelectionRead { .. } => unreachable!(),
                CdpPending::CookieCount(req_id) => {
                    let count = val.get("cookies").and_then(Value::as_array).map_or(0, Vec::len);
                    let _ = self.out_tx.send(EngineMsg::CdpResponse {
                        tab_id: self.tab_id,
                        request_id: req_id,
                        ok: success != 0,
                        result: serde_json::json!({ "cookies": count }),
                    });
                }
                CdpPending::ClearSite { request_id, origin } => {
                    if success == 0 {
                        let _ = self.out_tx.send(EngineMsg::CdpResponse {
                            tab_id: self.tab_id,
                            request_id,
                            ok: false,
                            result: val,
                        });
                        return;
                    }
                    let cookies = val
                        .get("cookies")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|c| {
                                    Some((
                                        c.get("name")?.as_str()?.to_owned(),
                                        c.get("domain")?.as_str()?.to_owned(),
                                        c.get("path")?.as_str().unwrap_or("/").to_owned(),
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    self.pending_clears.lock().unwrap().push(PendingClear {
                        tab_id: self.tab_id,
                        request_id,
                        origin,
                        cookies,
                    });
                }
            }
        }

        fn on_dev_tools_message(
            &self,
            browser: Option<&mut Browser>,
            message: Option<&[u8]>,
        ) -> ::std::os::raw::c_int {
            let Some(raw) = message else { return 0 };
            // Pre-parse size gate using strict depth-1 top-level JSON scanning (zero AST allocation):
            // - Events (`method` at depth 1) over `MAX_CDP_RESPONSE_BYTES` (16 MiB) are dropped
            //   UNPARSED before `serde_json::from_slice` so `console.log("A".repeat(100e6))` never
            //   allocates a giant JSON AST (all bookkeeping events stay well below 16 MiB; a
            //   `Target.attachedToTarget` carries a URL Chromium caps at 2 MiB, so its resume below
            //   is never skipped).
            // - Top-level replies (`id`, no `method`, no `sessionId`) return `0` immediately so
            //   CEF delivers them ONCE to `on_dev_tools_method_result` (pre-parse cap check).
            // - Flattened OOPIF replies (`id` + `sessionId`) over `max_bytes` reject BEFORE parse.
            if raw.len() > crate::cdp_ledger::MAX_CDP_EVAL_RESPONSE_BYTES {
                let top = crate::cdp_ledger::scan_top_level_cdp(raw);
                if top.has_method {
                    if raw.len() > crate::cdp_ledger::MAX_CDP_RESPONSE_BYTES {
                        return 1;
                    }
                } else if let Some(msg_id) = top.id {
                    if !top.has_session_id {
                        return 0;
                    }
                    let over = {
                        let mut map = self.id_map.lock().unwrap();
                        match map.get(&msg_id) {
                            Some(CdpPending::Raw { max_bytes, .. }) if raw.len() > *max_bytes => {
                                map.remove(&msg_id)
                            }
                            Some(CdpPending::InputGuard)
                                if raw.len() > crate::cdp_ledger::MAX_CDP_RESPONSE_BYTES =>
                            {
                                map.remove(&msg_id)
                            }
                            _ => None,
                        }
                    };
                    if let Some(CdpPending::Raw { request_id, max_bytes, .. }) = over {
                        self.too_big(request_id, max_bytes);
                        return 1;
                    }
                    if matches!(over, Some(CdpPending::InputGuard)) {
                        let (evict, wake) = self.input_guard.lock().unwrap().abort_msg_id(
                            self.tab_id,
                            msg_id,
                            &self.out_tx,
                            Some("Input probe response exceeded size limit."),
                        );
                        {
                            let mut map = self.id_map.lock().unwrap();
                            for mid in evict { map.remove(&mid); }
                        }
                        if wake {
                            let _ = self.events.send(crate::Event::Pump(0));
                        }
                        return 1;
                    }
                    if raw.len() > crate::cdp_ledger::MAX_CDP_RESPONSE_BYTES {
                        return 1;
                    }
                } else if raw.len() > crate::cdp_ledger::MAX_CDP_RESPONSE_BYTES {
                    return 1;
                }
            }
            let Ok(mut val) = serde_json::from_slice::<Value>(raw) else { return 0 };
            // Flattened OOPIF responses carry both `"id"` and `"sessionId"`; CEF's
            // `on_dev_tools_method_result` omits them, so handle them directly here.
            if let Some(msg_id) = val.get("id").and_then(Value::as_i64) {
                if val.get("sessionId").is_none() {
                    return 0;
                }
                let (ok, payload) = match val.get_mut("error") {
                    Some(err) => (false, err.take()),
                    None => (true, val.get_mut("result").map(Value::take).unwrap_or(Value::Null)),
                };
                let msg_id = msg_id as i32;
                if msg_id >= crate::frame_authority::INTERNAL_ID_BASE {
                    let send = self.cdp_ledger.lock().unwrap().on_internal_reply(msg_id, ok, Some(&payload));
                    self.send_all(browser.as_deref(), send.unwrap_or_default());
                    return 1;
                }
                if msg_id >= crate::extensions::sw_wake::SW_WAKE_ID_BASE {
                    return 1;
                }
                if msg_id >= crate::clipboard_gate::CLIPBOARD_GATE_ID_BASE {
                    if let Some(rm) = self.clipboard_gate.on_reply(msg_id, ok, Some(&payload)) {
                        self.send_all(browser.as_deref(), vec![rm]);
                    }
                    return 1;
                }
                if msg_id >= crate::passkeys::PASSKEY_ID_BASE {
                    return 1;
                }
                let pending = self.id_map.lock().unwrap().remove(&msg_id);
                if matches!(pending, Some(CdpPending::InputGuard)) {
                    if let Some(req_id) = self.input_guard.lock().unwrap().active_request_id(msg_id)
                        && self.refuse_reply(browser.as_deref(), req_id, Some(&Reach::WholeTab))
                    {
                        let (evict, wake) = self.input_guard.lock().unwrap().abort_msg_id(self.tab_id, msg_id, &self.out_tx, None);
                        {
                            let mut map = self.id_map.lock().unwrap();
                            for mid in evict { map.remove(&mid); }
                        }
                        if wake {
                            let _ = self.events.send(crate::Event::Pump(0));
                        }
                        return 1;
                    }
                    let wake = self.input_guard.lock().unwrap().on_reply(
                        self.tab_id,
                        msg_id,
                        ok,
                        payload,
                        browser.as_deref(),
                        self.is_popup,
                        self.isolated,
                        self.is_preview,
                        &self.snap,
                        &self.prompts,
                        &self.permissions,
                        &self.cdp_ledger,
                        &self.emulation_scale,
                        &self.next_cdp_id,
                        &self.out_tx,
                    );
                    if wake {
                        let _ = self.events.send(crate::Event::Pump(0));
                    }
                    return 1;
                }
                if let Some(step @ (CdpPending::CopySelectionWorld { .. } | CdpPending::CopySelectionRead { .. })) = pending {
                    if ok && raw.len() <= crate::menu_extras::MAX_COPIED_TEXT_BYTES + 65_536 {
                        self.copy_selection_step(browser.as_deref(), step, &payload);
                    }
                    return 1;
                }
                let Some(CdpPending::Raw { request_id, max_bytes, typed, reach, .. }) = pending else {
                    return 0;
                };
                if self.refuse_reply(browser.as_deref(), request_id, reach.as_ref()) {
                    return 1;
                }
                if raw.len() > max_bytes {
                    self.too_big(request_id, max_bytes);
                    return 1;
                }
                self.finish_reply(browser.as_deref(), request_id, typed, reach.is_some(), false, ok, payload);
                return 1;
            }
            let Some(method) = val.get("method").and_then(Value::as_str).map(str::to_owned) else {
                return 0;
            };
            let session_id = val.get("sessionId").and_then(Value::as_str).map(str::to_owned);
            let mut params = val
                .as_object_mut()
                .and_then(|o| o.remove("params"))
                .unwrap_or(Value::Null);
            if method == "Overlay.inspectNodeRequested"
                && let Some(backend_id) = params["backendNodeId"].as_i64()
            {
                self.internal_picked.lock().unwrap().push(backend_id);
            }
            if method == "Target.detachedFromTarget"
                && let Some(detached_sid) = params.get("sessionId").and_then(Value::as_str)
            {
                let (evict, wake) = self
                    .input_guard
                    .lock()
                    .unwrap()
                    .abort_session(self.tab_id, detached_sid, &self.out_tx);
                if !evict.is_empty() {
                    let mut map = self.id_map.lock().unwrap();
                    for mid in evict { map.remove(&mid); }
                }
                if wake {
                    let _ = self.events.send(crate::Event::Pump(0));
                }
            }
            // The ledger sees every event first; a paused child's resume goes out from here,
            // before any filter below.
            let (mut obs, app_attached) = {
                let mut ledger = self.cdp_ledger.lock().unwrap();
                let obs = ledger.observe_event(&method, &params, session_id.as_deref());
                (obs, ledger.app_attached)
            };
            if let Some(child_sid) = obs.new_web_session.as_deref() {
                // Attach the passkey wrapper (and renderer file-chooser intercept when controlled
                // or preview) on the paused OOPIF BEFORE `Runtime.runIfWaitingForDebugger` (the
                // last message in `obs.send`), matching `chromium.ts:619`.
                let resume = obs.send.pop();
                obs.send.extend(self.passkeys.attach_messages(Some(child_sid)));
                obs.send.extend(self.media_gate.attach_messages(Some(child_sid)));
                obs.send.extend(self.notification_gate.attach_messages(Some(child_sid)));
                obs.send.extend(self.clipboard_gate.attach_messages(Some(child_sid)));
                if self.is_preview || self.prompts.agent_owns_dialogs() {
                    obs.send.push(self.passkeys.file_chooser_intercept_msg(true, Some(child_sid)));
                }
                if let Some(r) = resume {
                    obs.send.push(r);
                }
            }
            // Only a picker the intercept cancelled is reported (official `file-choosers.ts:9-11`).
            if method == "Page.fileChooserOpened" && (self.is_preview || self.prompts.agent_owns_dialogs()) {
                let _ = self.out_tx.send(EngineMsg::FileChooserBlocked { tab_id: self.tab_id });
            }
            let (pk_send, pk_consumed) = self.passkeys.observe_event(
                &method,
                &params,
                session_id.as_deref(),
                &self.snap,
                &self.out_tx,
            );
            obs.send.extend(pk_send);
            let mg = self.media_gate.observe_event(&method, &params, session_id.as_deref());
            let mg_consumed = mg.consumed;
            if let Some(audible) = mg.snap_audible_changed {
                let mut s = self.snap.lock().unwrap();
                if s.audible != audible {
                    s.audible = audible;
                    let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
                }
            }
            if let Some(audible) = mg.playback_audible_changed {
                let _ = self.events.send(crate::Event::TabMeta {
                    tab_id: self.tab_id,
                    url: None,
                    title: None,
                    loading: None,
                    audible: Some(audible),
                });
            }
            if let Some(ask) = mg.ask
                && let Some(deny) = self.hold_media_ask(browser.as_deref(), ask)
            {
                obs.send.push(deny);
            }
            let (ng_consumed, ng_effect) = self.notification_gate.observe_event(&method, &params, session_id.as_deref());
            match ng_effect {
                // `page:<tab>` keeps them apart from extensions' own; the origin goes under the
                // page's text, so a page can't pass for the app or another site.
                Some(crate::notification_gate::NotificationEffect::Show { notif_id, origin, title, body }) => {
                    let host = url::Url::parse(&origin).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or(origin);
                    let _ = self.out_tx.send(EngineMsg::ExtensionNotificationShow {
                        ext_id: format!("page:{}", self.tab_id),
                        ext_name: title,
                        notif_id,
                        body: if body.is_empty() { host } else { format!("{body}\n{host}") },
                    });
                }
                Some(crate::notification_gate::NotificationEffect::Close { notif_id }) => {
                    let _ = self.out_tx.send(EngineMsg::ExtensionNotificationClear { ext_id: format!("page:{}", self.tab_id), notif_id });
                }
                None => {}
            }
            let (cb_consumed, cb_sync, cb_ask) = self.clipboard_gate.observe_event(&method, &params, session_id.as_deref());
            obs.send.extend(cb_sync);
            if let Some(ask) = cb_ask {
                obs.send.push(self.answer_clipboard_ask(browser.as_deref(), ask));
            }
            self.send_all(browser.as_deref(), obs.send);
            if pk_consumed || mg_consumed || ng_consumed || cb_consumed || !app_attached {
                return 1;
            }
            for (frame_id, sid) in obs.excluded {
                let _ = self.out_tx.send(EngineMsg::CdpEvent {
                    tab_id: self.tab_id,
                    method: "Rune.frameExcluded".into(),
                    params: serde_json::json!({ "frameId": frame_id, "sessionId": sid }),
                    session_id: None,
                });
            }
            let whole_tab = self.surface(browser.as_deref()) == crate::engine::Surface::WholeTab;
            let blocked = self.blocked_url(browser.as_deref()).is_some();
            if !whole_tab && !blocked {
                for (attach, parent_sid) in obs.announce {
                    let _ = self.out_tx.send(EngineMsg::CdpEvent {
                        tab_id: self.tab_id,
                        method: "Target.attachedToTarget".into(),
                        params: attach,
                        session_id: parent_sid,
                    });
                }
            }
            // `#274` Round-5 §4: with extensions active, `Page.*` events stay in the engine (frames
            // reach the app through pruned `Page.getFrameTree` replies), and pop-up/navigation
            // requests are never forwarded.
            if !obs.forward
                || method.starts_with("ServiceWorker.")
                || (self.extensions_active && method.starts_with("Page."))
                || matches!(method.as_str(), "Page.frameRequestedNavigation" | "Page.windowOpen")
                || whole_tab
                || blocked
            {
                return 1;
            }
            // Browser-wide CDP trace isolation (official `packages/gui-plugins/src/browser/profiling.ts:221-240`):
            // filter `Tracing.dataCollected` strictly to this tab's renderer OS PID before events
            // ever cross IPC (zero browser/GPU/other-tab/remote/preview events).
            if method == "Tracing.dataCollected" {
                let target_pid = self.prompts.trace_pid.load(std::sync::atomic::Ordering::Acquire);
                if target_pid == 0 {
                    return 1;
                }
                let want = u64::from(target_pid);
                let kept = if let Some(arr) = params.get_mut("value").and_then(Value::as_array_mut) {
                    arr.retain(|ev| ev.get("pid").and_then(Value::as_u64) == Some(want));
                    !arr.is_empty()
                } else {
                    false
                };
                if !kept {
                    return 1;
                }
                if let Some(obj) = params.as_object_mut() {
                    obj.insert("rendererPid".into(), serde_json::json!(target_pid));
                }
            } else if method == "Tracing.tracingComplete" {
                let start_pid = self.prompts.trace_pid.swap(0, std::sync::atomic::Ordering::AcqRel);
                self.prompt_shared.release_trace(self.tab_id);
                if start_pid == 0 {
                    return 1;
                }
                let cur_pid = self.prompts.committed_main_renderer_pid(browser.as_deref());
                if let Some(obj) = params.as_object_mut() {
                    if cur_pid != start_pid {
                        obj.insert("dataLossOccurred".into(), serde_json::json!(true));
                    }
                    obj.insert("rendererPid".into(), serde_json::json!(start_pid));
                }
            }
            if let Some(grant) = &self.preview {
                scrub_preview_urls(grant, &mut params);
            }
            let _ = self.out_tx.send(EngineMsg::CdpEvent {
                tab_id: self.tab_id,
                method,
                params,
                session_id,
            });
            1
        }
    }
}
