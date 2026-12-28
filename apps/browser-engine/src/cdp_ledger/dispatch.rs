use super::*;

/// Hard engine-side byte cap on `Runtime.evaluate` / `Runtime.callFunctionOn` CDP responses
/// (enforced BEFORE JSON parsing and IPC forwarding so giant eval results cannot OOM engine or UI).
pub(crate) const MAX_CDP_EVAL_RESPONSE_BYTES: usize = 1024 * 1024;
/// Hard engine-side byte cap on all other CDP responses (`Page.captureScreenshot`, AX tree, etc.).
pub(crate) const MAX_CDP_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn max_cdp_response_bytes(method: &str) -> usize {
    if matches!(method, "Runtime.evaluate" | "Runtime.callFunctionOn") {
        MAX_CDP_EVAL_RESPONSE_BYTES
    } else {
        MAX_CDP_RESPONSE_BYTES
    }
}

/// Sends what a tab's observer queued (resumes, nested auto-attach, frame-tree fetches) after
/// each `cef::do_message_loop_work`, looping until empty (capped at 16 passes) in case a send
/// synchronously delivers another callback into `outbox`.
pub(crate) fn flush_outbox(ledger: &Mutex<EngineCdpLedger>, host: &cef::BrowserHost) {
    for _ in 0..16 {
        let out = std::mem::take(&mut ledger.lock().unwrap().outbox);
        if out.is_empty() {
            break;
        }
        for m in out {
            host.send_dev_tools_message(Some(m.as_bytes()));
        }
    }
}

/// Whether a tab's agent calls are checked against inherited `Default` grants: a controlled,
/// non-isolated, non-preview tab (Guard 1's scope).
pub(crate) fn grant_gated(t: &crate::engine::ManagedTab) -> bool {
    !t.isolated && t.preview.is_none() && t.prompts.agent_driven.load(std::sync::atomic::Ordering::Acquire)
}

/// The granted origin `reach` touches in tab `t`, if any (`Some(None)`: cannot tell, refused).
pub(crate) fn granted_origin(
    t: &crate::engine::ManagedTab,
    permissions: &crate::permissions::PermissionTracker,
    reach: &Reach,
) -> Option<Option<String>> {
    t.cdp_ledger.lock().unwrap().granted_origin(reach, &|o| permissions.has_inherited_default_grant(o))
}

/// Validates and dispatches one `HostMsg::TypedCdpCall`: whole extension tabs are refused,
/// `Input.*` routes through the serialized per-tab [`crate::input_guard::InputGuard`],
/// `Page.handleJavaScriptDialog` refuses while a user prompt/leave dialog is active, profiling is
/// refused while extensions are active (a recorded difference), and the ledger decides the rest.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_typed_cdp_call(
    tab_id: u64,
    request_id: u64,
    not_ready_reason: Option<&str>,
    t: &crate::engine::ManagedTab,
    prompt_shared: &crate::prompts::PromptShared,
    permissions: &crate::permissions::PermissionTracker,
    next_cdp_id: &std::sync::atomic::AtomicI32,
    out_tx: &crate::output::Output,
    extensions_active: bool,
    method: String,
    mut params: Value,
    session_id: Option<String>,
    frame_id: Option<String>,
) {
    use cef::{ImplBrowser, ImplBrowserHost};
    use serde_json::json;
    use std::sync::atomic::Ordering;

    let surface = crate::engine::classify_surface(Some(&t.browser), t.is_popup, &t.snap, &t.prompts, &t.cdp_ledger);
    let profiling = ["HeapProfiler.", "Profiler.", "Tracing."].iter().any(|p| method.starts_with(p));
    let reach = grant_gated(t)
        .then(|| t.cdp_ledger.lock().unwrap().reach(&method, session_id.as_deref(), frame_id.as_deref(), &params));
    let oopif_inherited_blocked = reach.as_ref().is_some_and(|r| granted_origin(t, permissions, r).is_some());
    let reply = |ok: bool, result: Value| {
        let _ = out_tx.send(EngineMsg::CdpResponse { tab_id, request_id, ok, result });
    };
    if method == "Page.handleJavaScriptDialog" && (t.prompts.has_leave_dialog() || t.prompts.is_covered()) {
        return reply(
            false,
            json!({ "message": "The user is answering a prompt over this page. Wait for them, or use another tab." }),
        );
    }
    if method.starts_with("Input.") {
        if let Some(reason) = not_ready_reason {
            return reply(false, json!({ "message": reason }));
        }
        if oopif_inherited_blocked {
            return reply(false, json!({ "message": crate::permissions::INHERITED_PERMISSION_MSG }));
        }
        if session_id.is_some() {
            return reply(false, json!({ "message": "Input DevTools calls must target the page root session." }));
        }
        if let Err(e) = browser_policy::check_typed_cdp(&method, &params, true) {
            return reply(false, json!({ "message": e }));
        }
        t.cdp_ledger.lock().unwrap().app_attached = true;
        if t.render_mode.is_awake() {
            crate::input_fps::boost(tab_id, &t.host);
        }
        if let Err(msg) =
            t.input_guard.lock().unwrap().enqueue(crate::input_guard::InputCall::single(request_id, method, params))
        {
            return reply(false, json!({ "message": msg }));
        }
        crate::input_guard::pump(
            tab_id,
            &t.input_guard,
            &t.browser,
            &t.host,
            t.is_popup,
            t.isolated,
            t.preview.is_some(),
            &t.snap,
            &t.prompts,
            permissions,
            &t.cdp_ledger,
            &t.emulation_scale,
            &t.cdp_id_map,
            next_cdp_id,
            out_tx,
        );
        return;
    }
    let trace_start_pid = if method == "Tracing.start" {
        let pid = t.prompts.committed_main_renderer_pid(Some(&t.browser));
        if pid == 0
            && let Some(f) = t.browser.main_frame()
        {
            crate::tab_client::ping_renderer_pid(&f);
        }
        pid
    } else {
        0
    };
    let checked = if let Some(reason) = not_ready_reason {
        Err(reason.to_owned())
    } else if oopif_inherited_blocked {
        Err(crate::permissions::INHERITED_PERMISSION_MSG.into())
    } else if surface == crate::engine::Surface::WholeTab {
        Err(EXTENSION_SURFACE.into())
    } else if profiling && extensions_active {
        Err("Agent browser tools cannot profile pages while browser extensions are active.".into())
    } else if profiling && session_id.is_some() {
        Err("Agent profiling commands only target the tab's own main renderer process.".into())
    } else if method == "Tracing.start" && params.get("transferMode").and_then(Value::as_str) != Some("ReportEvents") {
        Err("Tracing.start only permits transferMode 'ReportEvents'.".into())
    } else if method == "Tracing.start" && trace_start_pid == 0 {
        Err("Tab renderer process ID is not ready yet; wait for the page to load and retry browser.trace.start.".into())
    } else if method == "Tracing.end" && !prompt_shared.is_trace_owner(tab_id) {
        Err("No active performance trace is owned by this tab.".into())
    } else if let Err(e) = browser_policy::check_typed_cdp(&method, &params, true) {
        Err(e)
    } else {
        t.cdp_ledger.lock().unwrap().verify_typed_call(&method, &mut params, session_id.as_deref(), frame_id.as_deref())
    };
    let post = match checked {
        Err(err) => return reply(false, json!({ "message": err })),
        Ok(Dispatch::ReplayWebTargets { replay }) => {
            for (params, session_id) in replay {
                let _ = out_tx.send(EngineMsg::CdpEvent {
                    tab_id,
                    method: "Target.attachedToTarget".into(),
                    params,
                    session_id,
                });
            }
            return reply(true, json!({}));
        }
        Ok(Dispatch::ReEnable) => {
            let disable = t.cdp_ledger.lock().unwrap().runtime_disable(session_id.as_deref());
            t.host.send_dev_tools_message(Some(disable.as_bytes()));
            for binding in [
                Some(t.passkeys.binding_msg(session_id.as_deref())),
                Some(t.media_gate.binding_msg(session_id.as_deref())),
                Some(t.notification_gate.binding_msg(session_id.as_deref())),
                t.clipboard_gate.binding_msg(session_id.as_deref()),
            ]
            .into_iter()
            .flatten()
            {
                t.host.send_dev_tools_message(Some(binding.as_bytes()));
            }
            Post::None
        }
        Ok(Dispatch::Send(post)) => post,
    };
    let started_trace = method == "Tracing.start";
    if started_trace {
        if let Err(owner) = prompt_shared.try_claim_trace(tab_id) {
            let msg = if owner == tab_id {
                "A performance trace is already active in this tab. Use browser.trace.stop({tabID}) to finish it before starting another."
            } else {
                "Another tab owns the active performance trace. Wait for its owner to finish; do not stop or replace another tab's recording."
            };
            return reply(false, json!({ "message": msg }));
        }
        t.prompts.trace_pid.store(trace_start_pid, Ordering::Release);
    }
    let msg_id = next_cdp_id.fetch_add(1, Ordering::Relaxed);
    t.cdp_id_map.lock().unwrap().insert(
        msg_id,
        CdpPending::Raw {
            request_id,
            max_bytes: max_cdp_response_bytes(&method),
            typed: Some((post, session_id.clone())),
            reach,
            is_tracing_start: started_trace,
        },
    );
    let mut payload = json!({ "id": msg_id, "method": method, "params": params });
    if let Some(sid) = session_id {
        payload["sessionId"] = Value::String(sid);
    }
    let raw = payload.to_string();
    if t.host.send_dev_tools_message(Some(raw.as_bytes())) != 1 {
        if started_trace {
            t.prompts.trace_pid.store(0, Ordering::Release);
            prompt_shared.release_trace(tab_id);
        }
        t.cdp_id_map.lock().unwrap().remove(&msg_id);
        reply(false, json!({ "message": "send_dev_tools_message rejected" }));
    }
}

pub(crate) fn handle_site_cookies(
    tab_id: u64,
    request_id: u64,
    not_ready_reason: Option<&str>,
    t: &crate::engine::ManagedTab,
    next_cdp_id: &std::sync::atomic::AtomicI32,
    out_tx: &crate::output::Output,
) {
    use cef::ImplBrowserHost;
    use serde_json::json;
    use std::sync::atomic::Ordering;

    if let Some(reason) = not_ready_reason {
        let _ = out_tx.send(crate::wire::EngineMsg::CdpResponse {
            tab_id,
            request_id,
            ok: false,
            result: json!({ "message": reason }),
        });
        return;
    }
    let url = t.snap.lock().unwrap().url.clone();
    if browser_policy::destination_origin(&url).is_none() {
        let _ = out_tx.send(crate::wire::EngineMsg::CdpResponse {
            tab_id,
            request_id,
            ok: true,
            result: json!({ "cookies": 0 }),
        });
        return;
    }
    let msg_id = next_cdp_id.fetch_add(1, Ordering::Relaxed);
    t.cdp_id_map.lock().unwrap().insert(msg_id, crate::handlers::CdpPending::CookieCount(request_id));
    let raw = json!({
        "id": msg_id,
        "method": "Network.getCookies",
        "params": { "urls": [url] },
    })
    .to_string();
    if t.host.send_dev_tools_message(Some(raw.as_bytes())) != 1 {
        t.cdp_id_map.lock().unwrap().remove(&msg_id);
        let _ = out_tx.send(crate::wire::EngineMsg::CdpResponse {
            tab_id,
            request_id,
            ok: false,
            result: json!({ "message": "send_dev_tools_message rejected" }),
        });
    }
}

/// Top-level JSON envelope fields of a raw CDP message extracted without building a `Value` AST.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TopLevelCdp {
    pub id: Option<i32>,
    pub has_method: bool,
    pub has_session_id: bool,
}

/// Streaming depth-tracking scanner that inspects ONLY root-level (`depth == 1`) JSON keys so
/// nested `"id"`/`"sessionId"` inside `params` or `result` can never spoof reply/event routing.
pub(crate) fn scan_top_level_cdp(raw: &[u8]) -> TopLevelCdp {
    let mut out = TopLevelCdp::default();
    let n = raw.len();
    let mut i = 0usize;
    while i < n && raw[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= n || raw[i] != b'{' {
        return out;
    }
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    let mut expect_key = false;
    while i < n {
        let b = raw[i];
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'{' => {
                depth += 1;
                if depth == 1 {
                    expect_key = true;
                }
                i += 1;
            }
            b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
                i += 1;
            }
            b',' => {
                if depth == 1 {
                    expect_key = true;
                }
                i += 1;
            }
            b'"' if depth == 1 && expect_key => {
                expect_key = false;
                let key_start = i + 1;
                i += 1;
                let mut esc = false;
                while i < n {
                    if esc {
                        esc = false;
                    } else if raw[i] == b'\\' {
                        esc = true;
                    } else if raw[i] == b'"' {
                        break;
                    }
                    i += 1;
                }
                let key = &raw[key_start..i.min(n)];
                if i < n {
                    i += 1;
                }
                while i < n && raw[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < n && raw[i] == b':' {
                    i += 1;
                    while i < n && raw[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if key == b"method" {
                        out.has_method = true;
                        break;
                    } else if key == b"sessionId" {
                        out.has_session_id = true;
                    } else if key == b"id" {
                        let num_start = i;
                        if i < n && raw[i] == b'-' {
                            i += 1;
                        }
                        while i < n && raw[i].is_ascii_digit() {
                            i += 1;
                        }
                        if let Ok(s) = std::str::from_utf8(&raw[num_start..i]) {
                            out.id = s.parse::<i32>().ok();
                        }
                    }
                }
            }
            b'"' => {
                in_str = true;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    out
}
