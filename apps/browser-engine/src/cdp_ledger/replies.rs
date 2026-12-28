use super::*;

impl TabCdpObserver {
    /// Holds a gated `getUserMedia` for the bar, or returns the deny answer to send at once: a
    /// preview tab, prompts off, an unknown or insecure context, or an embedded frame of another
    /// origin (the same rules as `TabPermissionHandler::on_request_media_access_permission`).
    pub(super) fn hold_media_ask(&self, browser: Option<&Browser>, ask: crate::media_gate::MediaAsk) -> Option<String> {
        // The live main frame, as `on_request_media_access_permission` reads it: the snapshot can
        // lag a navigation that just committed.
        let live = browser
            .and_then(cef::ImplBrowser::main_frame)
            .map(|f| cef::CefString::from(&cef::ImplFrame::url(&f)).to_string());
        let top = live
            .filter(|u| !u.trim().is_empty())
            .or_else(|| Some(self.snap.lock().unwrap().url.clone()))
            .and_then(|u| crate::prompts::origin_of(&u));
        let origin = ask.origin.as_deref().and_then(crate::prompts::origin_of);
        let ok = !self.is_preview
            && self.context_ready.load(std::sync::atomic::Ordering::Acquire)
            && self.prompt_shared.enabled.load(std::sync::atomic::Ordering::Relaxed)
            && origin.is_some()
            && origin == top
            && origin.as_deref().is_some_and(crate::prompts::is_secure_origin);
        let (Some(origin), Some(top), true) = (origin, top, ok) else {
            return Some(ask.deny_msg);
        };
        let prompt = crate::wire::PermissionPrompt {
            id: self.prompt_shared.next_id(),
            origin,
            top_origin: top,
            kinds: ask.kinds,
            is_media: true,
        };
        self.prompts.hold_media_gate(self.tab_id, prompt, ask.allow_msg, ask.deny_msg, &self.out_tx)
    }

    /// Authoritative browser-process verdict for `navigator.clipboard.write{Text}` matching
    /// official `site-permissions.ts:152-157`, `page-prompts.ts:453,468`, and
    /// `policy.ts:95,111,132-135` (READER-7 N5).
    pub(super) fn answer_clipboard_ask(
        &self,
        browser: Option<&Browser>,
        ask: crate::clipboard_gate::ClipboardAsk,
    ) -> String {
        // Gate on `agent_driven` itself (NOT `agent_owns_dialogs()`): official keeps clipboard
        // writes refused even after human takeover (`control === "reclaimed"`, `policy.ts:132-135`).
        if self.is_preview
            || self.prompts.agent_driven.load(std::sync::atomic::Ordering::Acquire)
            || !self.context_ready.load(std::sync::atomic::Ordering::Acquire)
        {
            return ask.deny_msg;
        }
        let live = browser
            .and_then(cef::ImplBrowser::main_frame)
            .map(|f| cef::CefString::from(&cef::ImplFrame::url(&f)).to_string());
        let top_raw = live
            .filter(|u| !u.trim().is_empty())
            .or_else(|| Some(self.snap.lock().unwrap().url.clone()))
            .unwrap_or_default();
        let req_raw = ask.origin.as_deref().unwrap_or("");
        if crate::extensions::manifest::is_extension_scheme(req_raw) {
            let req_id = crate::extensions::manifest::extension_id_from_url(req_raw);
            let top_id = crate::extensions::manifest::extension_id_from_url(&top_raw);
            let allowed = !self.isolated
                && req_id.is_some()
                && req_id == top_id
                && req_id.is_some_and(|id| {
                    self.clipboard_gate.ext_has_clipboard_write(id)
                        && self.allowed_ext_ids.lock().unwrap().iter().any(|a| a == id)
                });
            return if allowed { ask.allow_msg } else { ask.deny_msg };
        }
        let top = crate::prompts::origin_of(&top_raw);
        let origin = crate::prompts::origin_of(req_raw);
        let allowed =
            origin.is_some() && origin == top && origin.as_deref().is_some_and(crate::prompts::is_secure_origin);
        if allowed { ask.allow_msg } else { ask.deny_msg }
    }

    pub(super) fn surface(&self, browser: Option<&Browser>) -> crate::engine::Surface {
        crate::engine::classify_surface(browser, self.is_popup, &self.snap, &self.prompts, &self.cdp_ledger)
    }

    /// Guard 1b: the tab's committed origin holds an inherited `Default` grant (controlled tabs only).
    pub(super) fn blocked_url(&self, browser: Option<&Browser>) -> Option<Option<String>> {
        self.permissions.tab_blocked_url(browser, self.isolated, self.is_preview, &self.snap, &self.prompts)
    }

    /// Advances the person's Copy image pipeline (`menu_extras.rs`): resource bytes -> isolated
    /// world -> PNG re-encode, with isolated-world DOM `<img>` fallback (for CSP `sandbox`
    /// documents such as GitHub attachments) and `BrowserHost::download_image` fallback. Any
    /// terminal failure logs a privacy-safe diagnostic and emits `EngineMsg::CopyImageFailed`.
    pub(super) fn copy_image_step(
        &self,
        browser: Option<&Browser>,
        step: CdpPending,
        ok: bool,
        fits: bool,
        reply: Option<&Value>,
    ) {
        use crate::menu_extras::{
            CopyImageSource, EncodeOutcome, ResourceContent, encode_dom_image_request, encode_request,
            parse_encode_outcome, report_copy_image_failure, resource_content, start_download_image_fallback,
            world_request,
        };
        let next_id = || self.next_cdp_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let try_download = |url: &str, stage: &str, reason: &str| {
            let started = !self.is_preview
                && browser
                    .and_then(cef::ImplBrowser::host)
                    .is_some_and(|host| start_download_image_fallback(self.tab_id, &host, url, &self.out_tx));
            if !started {
                report_copy_image_failure(self.tab_id, url, stage, reason, &self.out_tx);
            }
        };
        let send_next = |id: i32, pending: CdpPending, msg: String| {
            self.id_map.lock().unwrap().insert(id, pending);
            self.send_all(browser, vec![msg]);
        };
        match step {
            CdpPending::CopyImageContent { frame_id, url } => {
                if !fits {
                    report_copy_image_failure(self.tab_id, &url, "resource", "too_large", &self.out_tx);
                    return;
                }
                let source = if ok && let Some(val) = reply {
                    match resource_content(val) {
                        ResourceContent::Bytes(b64) => CopyImageSource::Bytes { b64, url },
                        ResourceContent::TooLarge => {
                            report_copy_image_failure(self.tab_id, &url, "resource", "too_large", &self.out_tx);
                            return;
                        }
                        ResourceContent::Missing => CopyImageSource::Dom { url },
                    }
                } else {
                    // `Page.getResourceContent` fails with "No resource with given URL found" on
                    // CSP-sandboxed top-level images (e.g. GitHub attachments); fall back to
                    // drawing the frame's own `<img>` in an isolated world (#1805).
                    CopyImageSource::Dom { url }
                };
                let id = next_id();
                send_next(id, CdpPending::CopyImageWorld { source }, world_request(id, &frame_id));
            }
            CdpPending::CopyImageWorld { source } => {
                if !fits {
                    report_copy_image_failure(self.tab_id, source.url(), "isolated_world", "too_large", &self.out_tx);
                    return;
                }
                let id = next_id();
                let encoded = if ok && let Some(val) = reply {
                    match &source {
                        CopyImageSource::Bytes { b64, .. } => encode_request(id, val, b64),
                        CopyImageSource::Dom { url } => encode_dom_image_request(id, val, url),
                    }
                } else {
                    None
                };
                let url = source.url().to_owned();
                if let Some(msg) = encoded {
                    send_next(id, CdpPending::CopyImageEncode { url }, msg);
                } else {
                    try_download(&url, "isolated_world", "world_failed");
                }
            }
            CdpPending::CopyImageEncode { url } => {
                if !fits {
                    report_copy_image_failure(self.tab_id, &url, "encode", "too_large", &self.out_tx);
                    return;
                }
                let outcome = if ok && let Some(val) = reply {
                    parse_encode_outcome(val)
                } else {
                    EncodeOutcome::Retryable("eval_failed")
                };
                match outcome {
                    EncodeOutcome::Png(png_b64) => {
                        let _ = self.out_tx.send(EngineMsg::CopiedImage { tab_id: self.tab_id, png_b64 });
                    }
                    EncodeOutcome::TooLarge => {
                        report_copy_image_failure(self.tab_id, &url, "encode", "too_large", &self.out_tx);
                    }
                    EncodeOutcome::Retryable(reason) => {
                        try_download(&url, "encode", reason);
                    }
                }
            }
            _ => {}
        }
    }

    /// Advances host-bridged text Copy/Cut (`menu_extras.rs`) without touching CEF's OS clipboard.
    pub(super) fn copy_selection_step(&self, browser: Option<&Browser>, step: CdpPending, reply: &Value) {
        match step {
            CdpPending::CopySelectionWorld { cut, session_id } => {
                let id = self.next_cdp_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if let Some(msg) = crate::menu_extras::copy_selection_eval_request(id, reply, session_id.as_deref()) {
                    self.id_map.lock().unwrap().insert(id, CdpPending::CopySelectionRead { cut });
                    self.send_all(browser, vec![msg]);
                }
            }
            CdpPending::CopySelectionRead { cut } => {
                if let Some((text, can_cut)) = crate::menu_extras::copy_selection_result(reply)
                    && !text.is_empty()
                    && (!cut || can_cut)
                {
                    let _ = self.out_tx.send(EngineMsg::CopiedText { tab_id: self.tab_id, text });
                    if cut
                        && let Some(frame) = browser.and_then(|b| {
                            cef::ImplBrowser::focused_frame(b).or_else(|| cef::ImplBrowser::main_frame(b))
                        })
                    {
                        cef::ImplFrame::del(&frame);
                    }
                }
            }
            _ => {}
        }
    }

    /// The granted origin an agent call's `reach` touches now, on a tab Guard 1 covers.
    pub(super) fn reach_granted(&self, reach: &Reach) -> Option<Option<String>> {
        if self.isolated || self.is_preview || !self.prompts.agent_driven.load(std::sync::atomic::Ordering::Acquire) {
            return None;
        }
        let ledger = self.cdp_ledger.lock().unwrap();
        ledger.granted_origin(reach, &|o| self.permissions.has_inherited_default_grant(o))
    }

    /// Replaces a reply with the generic refusal when Guard 1b holds, or when a frame the call
    /// reached holds an inherited grant by the time it answers (a grant or navigation mid-flight);
    /// `true` when refused.
    pub(super) fn refuse_reply(&self, browser: Option<&Browser>, request_id: u64, reach: Option<&Reach>) -> bool {
        let url = match self.blocked_url(browser) {
            Some(url) => url,
            None => match reach.and_then(|r| self.reach_granted(r)) {
                Some(origin) => origin,
                None => return false,
            },
        };
        let _ = self.out_tx.send(EngineMsg::ControlledPermissionRefused { tab_id: self.tab_id, url });
        let _ = self.out_tx.send(EngineMsg::CdpResponse {
            tab_id: self.tab_id,
            request_id,
            ok: false,
            result: serde_json::json!({ "message": crate::permissions::INHERITED_PERMISSION_MSG }),
        });
        true
    }

    /// CEF's DevTools observer list forbids re-entrancy, so nothing is sent from a callback: the
    /// messages wait in the ledger's outbox for [`flush_outbox`] after this loop turn, and an
    /// immediate `Event::Pump(0)` wakes the loop outside busy windows (e.g. macOS idle).
    pub(super) fn release_trace_start(&self, browser: Option<&Browser>, end_chromium: bool) {
        self.prompts.trace_pid.store(0, std::sync::atomic::Ordering::Release);
        self.prompt_shared.release_trace(self.tab_id);
        if end_chromium {
            let id = self.next_cdp_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let msg = serde_json::json!({ "id": id, "method": "Tracing.end", "params": {} }).to_string();
            self.send_all(browser, vec![msg]);
        }
    }

    pub(super) fn send_all(&self, _browser: Option<&Browser>, messages: Vec<String>) {
        if !messages.is_empty() {
            self.cdp_ledger.lock().unwrap().outbox.extend(messages);
            let _ = self.events.send(crate::Event::Pump(0));
        }
    }

    pub(super) fn too_big(&self, request_id: u64, max_bytes: usize) {
        let _ = self.out_tx.send(EngineMsg::CdpResponse {
            tab_id: self.tab_id,
            request_id,
            ok: false,
            result: serde_json::json!({
                "message": format!("CDP response exceeded maximum allowed size ({max_bytes} bytes).")
            }),
        });
    }

    /// Re-checks the tab at reply time so an extension frame appearing mid-flight never leaks into
    /// a response (`review-rd274.md` Round-5 §2): a raw call is refused on any extension frame, a
    /// typed call on a whole extension tab or when the ledger's after-check fails.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_reply(
        &self,
        browser: Option<&Browser>,
        request_id: u64,
        typed: Option<(Post, Option<String>)>,
        grants_checked: bool,
        is_tracing_start: bool,
        ok: bool,
        mut val: Value,
    ) {
        // A hit test answers with the frame under the point, which the call itself never named.
        if grants_checked
            && let Some((Post::Hit, _)) = &typed
            && let Some(fid) = val.get("frameId").and_then(Value::as_str)
            && self.refuse_reply(browser, request_id, Some(&Reach::Frames(vec![fid.to_owned()])))
        {
            return;
        }
        let surface = self.surface(browser);
        let refused = match &typed {
            None => surface != crate::engine::Surface::Clean,
            Some(_) => surface == crate::engine::Surface::WholeTab,
        };
        let (checked, wake) = if refused {
            (Err(EXTENSION_SURFACE.to_owned()), false)
        } else if let (Some((post, sid)), true) = (&typed, ok) {
            let mut ledger = self.cdp_ledger.lock().unwrap();
            let before = ledger.outbox.len();
            let res = ledger.finish_typed(post, sid.as_deref(), &mut val);
            (res, ledger.outbox.len() > before)
        } else {
            (Ok(()), false)
        };
        if wake {
            let _ = self.events.send(crate::Event::Pump(0));
        }
        if is_tracing_start && (!ok || checked.is_err()) {
            self.release_trace_start(browser, ok);
        }
        let (ok, result) = match checked {
            Ok(()) => (ok, val),
            Err(message) => (false, serde_json::json!({ "message": message })),
        };
        let _ = self.out_tx.send(EngineMsg::CdpResponse { tab_id: self.tab_id, request_id, ok, result });
    }
}

/// A preview's internal `oc-preview://` addresses reach the agent as the page's display URL, as
/// official maps console text, sources and request URLs (`diagnostics.ts:43,47,157`).
pub(super) fn scrub_preview_urls(grant: &crate::preview::PreviewGrant, value: &mut Value) {
    match value {
        Value::String(s) if s.to_ascii_lowercase().contains("oc-preview:") => *s = replace_preview_urls(grant, s),
        Value::Array(items) => items.iter_mut().for_each(|v| scrub_preview_urls(grant, v)),
        Value::Object(map) => map.values_mut().for_each(|v| scrub_preview_urls(grant, v)),
        _ => {}
    }
}

fn replace_preview_urls(grant: &crate::preview::PreviewGrant, s: &str) -> String {
    // ASCII lowercasing keeps every byte offset.
    let lower = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    while let Some(off) = lower[at..].find("oc-preview:") {
        let start = at + off;
        out.push_str(&s[at..start]);
        let end =
            s[start..].find(|c: char| c.is_whitespace() || "\"'<>()[]".contains(c)).map_or(s.len(), |e| start + e);
        out.push_str(&grant.sanitize_reported_url(&s[start..end]));
        at = end;
    }
    out.push_str(&s[at..]);
    out
}
