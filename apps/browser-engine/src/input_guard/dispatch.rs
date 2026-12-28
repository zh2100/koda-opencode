use super::*;

/// Flushes a queued probe/dispatch batch, enforces probe timeout, or starts the next queued
/// `Input.*` call outside any CEF DevTools observer callback.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pump(
    tab_id: u64,
    guard: &Mutex<InputGuard>,
    browser: &Browser,
    host: &BrowserHost,
    is_popup: bool,
    isolated: bool,
    is_preview: bool,
    snap: &Mutex<TabSnapshot>,
    prompts: &TabPrompts,
    permissions: &PermissionTracker,
    ledger: &Mutex<EngineCdpLedger>,
    emulation_scale: &AtomicU32,
    cdp_id_map: &Mutex<HashMap<i32, CdpPending>>,
    next_cdp_id: &AtomicI32,
    out_tx: &Output,
) {
    loop {
        let next = {
            let mut g = guard.lock().unwrap();
            if let Some(ref op) = g.active
                && op.stage.is_probe()
                && op.started_at.elapsed() >= PROBE_TIMEOUT
            {
                let timed_out = g.active.take().unwrap();
                let req_id = timed_out.stage.request_id();
                let gid = timed_out.stage.group_id();
                g.drop_group(gid);
                drop(g);
                {
                    let mut map = cdp_id_map.lock().unwrap();
                    for mid in timed_out.msg_ids {
                        map.remove(&mid);
                    }
                }
                let _ = out_tx.send(EngineMsg::CdpResponse {
                    tab_id,
                    request_id: req_id,
                    ok: false,
                    result: json!({ "message": CHANGED }),
                });
                continue;
            }
            if let Some(batch) = g.pending_send.take() {
                let msg_ids: Vec<i32> = batch.messages.iter().map(|(id, _)| *id).collect();
                let req_id = batch.stage.request_id();
                let gid = batch.stage.group_id();
                g.active = Some(ActiveOp { msg_ids, started_at: Instant::now(), stage: batch.stage });
                Some((req_id, gid, batch.messages))
            } else if g.active.is_some() {
                return;
            } else {
                let Some(mut call) = g.queue.pop_front() else { return };
                match prepare_call(
                    &mut call,
                    browser,
                    is_popup,
                    isolated,
                    is_preview,
                    snap,
                    prompts,
                    permissions,
                    ledger,
                    emulation_scale,
                    next_cdp_id,
                ) {
                    Ok(batch) => {
                        let msg_ids: Vec<i32> = batch.messages.iter().map(|(id, _)| *id).collect();
                        let req_id = batch.stage.request_id();
                        let gid = batch.stage.group_id();
                        g.active = Some(ActiveOp { msg_ids, started_at: Instant::now(), stage: batch.stage });
                        Some((req_id, gid, batch.messages))
                    }
                    Err(msg) => {
                        let req_id = call.request_id;
                        let gid = call.group_id;
                        g.drop_group(gid);
                        drop(g);
                        let _ = out_tx.send(EngineMsg::CdpResponse {
                            tab_id,
                            request_id: req_id,
                            ok: false,
                            result: json!({ "message": msg }),
                        });
                        continue;
                    }
                }
            }
        };
        if let Some((request_id, group_id, messages)) = next {
            {
                let mut map = cdp_id_map.lock().unwrap();
                for (mid, _) in &messages {
                    map.insert(*mid, CdpPending::InputGuard);
                }
            }
            let mut send_failed = false;
            for (_, raw) in &messages {
                if host.send_dev_tools_message(Some(raw.as_bytes())) != 1 {
                    send_failed = true;
                    break;
                }
            }
            if send_failed {
                {
                    let mut map = cdp_id_map.lock().unwrap();
                    for (mid, _) in &messages {
                        map.remove(mid);
                    }
                }
                {
                    let mut g = guard.lock().unwrap();
                    g.active = None;
                    g.drop_group(group_id);
                }
                let _ = out_tx.send(EngineMsg::CdpResponse {
                    tab_id,
                    request_id,
                    ok: false,
                    result: json!({ "message": "send_dev_tools_message rejected" }),
                });
                continue;
            }
            return;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_call(
    call: &mut InputCall,
    browser: &Browser,
    is_popup: bool,
    isolated: bool,
    is_preview: bool,
    snap: &Mutex<TabSnapshot>,
    prompts: &TabPrompts,
    permissions: &PermissionTracker,
    ledger: &Mutex<EngineCdpLedger>,
    emulation_scale: &AtomicU32,
    next_cdp_id: &AtomicI32,
) -> Result<QueuedBatch, &'static str> {
    if prompts.is_covered() {
        return Err(COVERED);
    }
    if classify_surface(Some(browser), is_popup, snap, prompts, ledger) == Surface::WholeTab {
        return Err(WHOLE_TAB);
    }
    let (unprepared, start_excl_rev, whole_tab_granted) = {
        let l = ledger.lock().unwrap();
        let g = is_grant_gated(isolated, is_preview, prompts)
            && l.granted_origin(&Reach::WholeTab, &|o| permissions.has_inherited_default_grant(o)).is_some();
        (l.is_unprepared(), l.exclusion_revision, g)
    };
    if whole_tab_granted {
        return Err(INHERITED_PERMISSION_MSG);
    }
    if unprepared {
        return Err(UNPREPARED);
    }
    if !browser_main_input_ok(Some(browser), ledger) {
        return Err(CHANGED);
    }
    match call.method.as_str() {
        "Input.dispatchMouseEvent" | "Input.dispatchDragEvent" => {
            let (Some(x), Some(y)) = (
                call.params.get("x").and_then(Value::as_f64).filter(|v| v.is_finite()),
                call.params.get("y").and_then(Value::as_f64).filter(|v| v.is_finite()),
            ) else {
                return Err(CHANGED);
            };
            let (rx, ry) = (x.round(), y.round());
            let scale1 = read_emulation_scale(emulation_scale);
            let id = next_cdp_id.fetch_add(1, Ordering::Relaxed);
            let raw = json!({ "id": id, "method": "Page.getLayoutMetrics", "params": {} }).to_string();
            let owned = InputCall {
                request_id: call.request_id,
                method: std::mem::take(&mut call.method),
                params: call.params.take(),
                silent: call.silent,
                group_id: call.group_id,
            };
            Ok(QueuedBatch {
                messages: vec![(id, raw)],
                stage: Stage::Metrics1 { call: owned, start_excl_rev, rx, ry, scale1 },
            })
        }
        "Input.dispatchKeyEvent" | "Input.insertText" => {
            check_focused_frame(browser, ledger, prompts)?;
            prompts.agent_input();
            let id = next_cdp_id.fetch_add(1, Ordering::Relaxed);
            let raw = json!({ "id": id, "method": call.method, "params": call.params }).to_string();
            Ok(QueuedBatch {
                messages: vec![(id, raw)],
                stage: Stage::Dispatched { request_id: call.request_id, silent: call.silent, group_id: call.group_id },
            })
        }
        "Input.setInterceptDrags" => {
            let id = next_cdp_id.fetch_add(1, Ordering::Relaxed);
            let raw = json!({ "id": id, "method": call.method, "params": call.params }).to_string();
            Ok(QueuedBatch {
                messages: vec![(id, raw)],
                stage: Stage::Dispatched { request_id: call.request_id, silent: call.silent, group_id: call.group_id },
            })
        }
        _ => Err(UNSUPPORTED_INPUT),
    }
}
