use super::*;

wrap_resource_request_handler! {
    pub struct TabResourceRequestHandler {
        file_roots: Arc<Mutex<Vec<String>>>,
        context_ready: Arc<AtomicBool>,
        prompts: Arc<crate::prompts::TabPrompts>,
        is_main_navigation: bool,
        is_subframe_navigation: bool,
        isolated: bool,
    }

    impl ResourceRequestHandler {
        // Sub-resources (`img`, `script`, `link`, `fetch`, `XHR`) may never read `file:` URLs
        // outside the tab's allowed workspace roots (`pane.ts:103-107`), and no non-`about:blank`
        // request may run before an isolated context finishes preference verification (or while suspended).
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            let url = request.map(|r| CefString::from(&r.url()).to_string()).unwrap_or_default();
            if !self.context_ready.load(Ordering::Acquire) {
                return if url.trim().eq_ignore_ascii_case("about:blank") {
                    ReturnValue::CONTINUE
                } else {
                    ReturnValue::CANCEL
                };
            }
            let roots = self.file_roots.lock().unwrap().clone();
            if browser_policy::subresource_allowed(&url, &roots) {
                ReturnValue::CONTINUE
            } else {
                ReturnValue::CANCEL
            }
        }

        fn on_resource_redirect(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _response: Option<&mut Response>,
            new_url: Option<&mut CefString>,
        ) {
            let Some(new_url) = new_url else { return };
            if !self.context_ready.load(Ordering::Acquire) {
                *new_url = CefString::from("");
                return;
            }
            let target = new_url.to_string();
            if crate::extensions::manifest::is_pdf_extension_url(&target) {
                *new_url = CefString::from("");
                return;
            }
            // A redirected navigation lands on a new origin: its device and file-system guards are
            // locked there before it commits, as `on_before_browse` does (READER-7 N9/N10).
            if self.isolated
                && (self.is_main_navigation || self.is_subframe_navigation)
                && let Some(ctx) = browser.as_ref().and_then(|b| b.host()).and_then(|h| h.request_context())
            {
                crate::permissions::block_device_permission_guards_for_origin(&ctx, &target);
            }
            let roots = self.file_roots.lock().unwrap().clone();
            if !browser_policy::subresource_allowed(&target, &roots) {
                *new_url = CefString::from("");
            } else if self.is_main_navigation {
                self.prompts.set_pending_top_url(Some(target));
            } else if self.is_subframe_navigation
                && crate::extensions::manifest::is_extension_scheme(&target)
                && let Some(f) = frame
            {
                // Track strictly sub-frame navigations (`is_navigation && !is_main`), never
                // ordinary `<script>`/`<img>` subresource redirects inside web iframes
                // (`review-rd274.md` Round-4 §4).
                let fid = CefString::from(&f.identifier()).to_string();
                self.prompts.mark_pending_ext_subframe(fid);
            }
        }

        // Never launch external OS protocol handlers (`mailto:`, `ms-calculator:`, ...) from CEF.
        fn on_protocol_execution(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            allow_os_execution: Option<&mut ::std::os::raw::c_int>,
        ) {
            if let Some(allow) = allow_os_execution {
                *allow = 0;
            }
        }
    }
}

/// Extension & isolation navigation policy attached to a managed tab's `TabRequestHandler`.
#[derive(Clone)]
pub struct TabExtPolicy {
    pub allowed_ext_ids: Arc<Mutex<Vec<String>>>,
    pub popup_ext_id: Option<String>,
    pub isolated: bool,
}

wrap_request_handler! {
    pub struct TabRequestHandler {
        tab_id: u64,
        file_roots: Arc<Mutex<Vec<String>>>,
        ext_policy: TabExtPolicy,
        preview: Option<Arc<crate::preview::PreviewGrant>>,
        context_ready: Arc<AtomicBool>,
        snap: Arc<Mutex<TabSnapshot>>,
        prompt_shared: crate::prompts::PromptShared,
        prompts: Arc<crate::prompts::TabPrompts>,
        media_gate: Arc<crate::media_gate::TabMediaGate>,
        input_guard: Arc<Mutex<crate::input_guard::InputGuard>>,
        emulation_scale: Arc<std::sync::atomic::AtomicU32>,
        next_cdp_id: Arc<std::sync::atomic::AtomicI32>,
        permissions: Arc<crate::permissions::PermissionTracker>,
        context_scope_id: Option<String>,
        diagnostics: Arc<crate::diagnostics::TabDiagnostics>,
        out_tx: Output,
        events: std::sync::mpsc::Sender<crate::Event>,
    }

    impl RequestHandler {
        // Navigation and redirect guard (`chromium.ts:432-446`): main-frame navigations require
        // `about:blank`, credential-free `http:`/`https:`, a `file:` URL inside `file_roots`, or
        // (for non-isolated, non-agent user/popup tabs only) a loaded `chrome-extension://<id>/`
        // page; preview tabs stay strictly confined to their own `oc-preview://<grant_host>/`
        // origin; popup main frames stay strictly on their own `chrome-extension://<id>/` origin;
        // isolated tabs refuse `chrome-extension:` in every frame; sub-frames additionally forbid
        // `file:` URLs outside `file_roots`.
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            user_gesture: ::std::os::raw::c_int,
            _is_redirect: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let (is_main, sub_frame_id) = match frame.as_deref() {
                Some(f) if f.is_main() != 1 => (false, Some(CefString::from(&f.identifier()).to_string())),
                _ => (true, None),
            };
            let (url, referrer) = request
                .map(|r| (CefString::from(&r.url()).to_string(), CefString::from(&r.referrer_url()).to_string()))
                .unwrap_or_default();
            // Fail closed before `on_request_context_initialized` finishes verifying prefs
            // (and while a remote context is suspended): cancel every non-`about:blank` navigation.
            if !self.context_ready.load(Ordering::Acquire) {
                return i32::from(!url.trim().eq_ignore_ascii_case("about:blank"));
            }
            if is_main
                && self.context_scope_id.is_none()
                && self.preview.is_none()
                && self.prompts.agent_driven.load(Ordering::Acquire)
                && self.permissions.has_inherited_default_grant(&url)
            {
                let _ = self.out_tx.send(EngineMsg::ControlledPermissionRefused {
                    tab_id: self.tab_id,
                    url: Some(url),
                });
                return 1;
            }
            if self.context_scope_id.is_some()
                && let Some(ctx) = browser.as_ref().and_then(|b| b.host()).and_then(|h| h.request_context())
            {
                crate::permissions::block_device_permission_guards_for_origin(&ctx, &url);
            }
            if let Some(grant) = &self.preview {
                if is_main {
                    if grant.allows_main_navigation(&url) {
                        self.prompts.set_pending_top_url(Some(url));
                        return 0;
                    }
                    if user_gesture != 0
                        && url.len() <= crate::prompts::MAX_POPUP_URL_BYTES
                        && browser_policy::destination_origin(&url).is_some()
                    {
                        let _ = self.out_tx.send(EngineMsg::PopupBlocked { tab_id: self.tab_id, url });
                    } else {
                        let _ = self.out_tx.send(EngineMsg::Refused {
                            tab_id: self.tab_id,
                            reason: browser_policy::Refusal::Workspace.code().to_owned(),
                        });
                    }
                    return 1;
                }
                return i32::from(!grant.allows_subframe_navigation(&url));
            }
            let is_agent = self.prompts.agent_driven.load(Ordering::Relaxed);
            // Chromium's PDF viewer, as official's Electron shows it: only as the frame Chromium puts
            // in a PDF document (official lets the viewer's own frames through, `chromium.ts:963`).
            // A page can't frame it (none of its pages is web-accessible) and no main frame goes there.
            if crate::extensions::manifest::is_pdf_extension_url(&url) {
                if !is_main {
                    return 0;
                }
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: browser_policy::Refusal::Blocked.code().to_owned(),
                });
                return 1;
            }
            // Block extension-origin URLs (`chrome-extension:`, `blob:chrome-extension:`, ...) in
            // EVERY frame (main AND sub-frames) on isolated tabs and agent-driven tabs (`review-rd274.md` §1).
            if (self.ext_policy.isolated || is_agent)
                && crate::extensions::manifest::is_extension_scheme(&url)
            {
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: browser_policy::Refusal::Blocked.code().to_owned(),
                });
                return 1;
            }
            // Block non-user extension-initiated navigations on agent-driven tabs (READER-12 C2).
            if is_agent
                && user_gesture == 0
                && !referrer.is_empty()
                && crate::extensions::manifest::is_extension_scheme(&referrer)
            {
                return 1;
            }
            if is_main && let Some(own_id) = &self.ext_policy.popup_ext_id {
                let target = crate::extensions::manifest::extension_id_from_url(&url);
                if !is_agent
                    && target == Some(own_id.as_str())
                    && self.ext_policy.allowed_ext_ids.lock().unwrap().iter().any(|id| id == own_id)
                {
                    self.prompts.set_pending_top_url(Some(url));
                    return 0;
                }
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: browser_policy::Refusal::Blocked.code().to_owned(),
                });
                return 1;
            }
            if is_main
                && !is_agent
                && let Some(ext_id) = crate::extensions::manifest::extension_id_from_url(&url)
                && self.ext_policy.allowed_ext_ids.lock().unwrap().iter().any(|id| id == ext_id)
            {
                self.prompts.set_pending_top_url(Some(url));
                return 0;
            }
            let roots = self.file_roots.lock().unwrap().clone();
            if let Some(why) = browser_policy::frame_guard(&url, is_main, &roots) {
                if is_main
                    && user_gesture != 0
                    && !is_agent
                    && !self.ext_policy.isolated
                    && self.ext_policy.popup_ext_id.is_none()
                    && browser_policy::classify_app_link(&url, browser_policy::AppSchemeSource::Page).is_some()
                {
                    let _ = self.out_tx.send(EngineMsg::AppLinkBlocked { tab_id: self.tab_id, url });
                } else {
                    let _ = self.out_tx.send(EngineMsg::Refused {
                        tab_id: self.tab_id,
                        reason: why.code().to_owned(),
                    });
                }
                return 1;
            }
            if is_main {
                self.prompts.set_pending_top_url(Some(url.clone()));
            } else if crate::extensions::manifest::is_extension_scheme(&url)
                && let Some(fid) = sub_frame_id
            {
                self.prompts.mark_pending_ext_subframe(fid);
            }
            emit_web_nav(
                &self.events,
                self.tab_id,
                frame.as_deref(),
                url,
                crate::extensions::web_nav::WebNavKind::BeforeNavigate,
            );
            0
        }

        fn on_open_urlfrom_tab(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            if !self.context_ready.load(Ordering::Acquire) {
                return 1;
            }
            let url = target_url.map(CefString::to_string).unwrap_or_default();
            // With the PDF viewer off, Chromium swaps a PDF in a sub-frame for its own placeholder, a
            // `data:` page of about 30 kB, and opens it through here without a gesture; CEF would load
            // it in the main frame, over the page. It stays cancelled, but silently: no top-level
            // page was asked for, so the tab gets no refusal (official refuses only what a main frame
            // navigates to, `chromium.ts:975`, `:991-992`). A `data:` page opened with a gesture is
            // still refused below; one the top frame navigates to, in `on_before_browse`.
            if user_gesture == 0
                && *target_disposition.as_ref() == sys::cef_window_open_disposition_t::CEF_WOD_CURRENT_TAB
                && url.trim_start().get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
            {
                return 1;
            }
            if self.preview.is_some() {
                if user_gesture != 0
                    && url.len() <= crate::prompts::MAX_POPUP_URL_BYTES
                    && browser_policy::destination_origin(&url).is_some()
                {
                    let _ = self.out_tx.send(EngineMsg::PopupBlocked { tab_id: self.tab_id, url });
                } else {
                    let _ = self.out_tx.send(EngineMsg::Refused {
                        tab_id: self.tab_id,
                        reason: browser_policy::Refusal::Workspace.code().to_owned(),
                    });
                }
                return 1;
            }
            let is_agent = self.prompts.agent_driven.load(Ordering::Relaxed);
            if crate::extensions::manifest::is_pdf_extension_url(&url) {
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: browser_policy::Refusal::Blocked.code().to_owned(),
                });
                return 1;
            }
            if (self.ext_policy.isolated || is_agent)
                && crate::extensions::manifest::is_extension_scheme(&url)
            {
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: browser_policy::Refusal::Blocked.code().to_owned(),
                });
                return 1;
            }
            use sys::cef_window_open_disposition_t as D;
            let opens_new_tab = matches!(
                *target_disposition.as_ref(),
                D::CEF_WOD_NEW_BACKGROUND_TAB
                    | D::CEF_WOD_NEW_FOREGROUND_TAB
                    | D::CEF_WOD_NEW_POPUP
                    | D::CEF_WOD_NEW_WINDOW
            );
            if let Some(own_id) = &self.ext_policy.popup_ext_id {
                let target = crate::extensions::manifest::extension_id_from_url(&url);
                if !is_agent
                    && target == Some(own_id.as_str())
                    && self.ext_policy.allowed_ext_ids.lock().unwrap().iter().any(|id| id == own_id)
                {
                    if opens_new_tab {
                        if url.len() > crate::prompts::MAX_POPUP_URL_BYTES
                            || user_gesture == 0
                            || !self.prompts.popup_credit.swap(false, Ordering::AcqRel)
                        {
                            return 1;
                        }
                        let background = *target_disposition.as_ref() == D::CEF_WOD_NEW_BACKGROUND_TAB;
                        let _ = self.out_tx.send(EngineMsg::PopupOpen {
                            tab_id: self.tab_id,
                            url,
                            background,
                        });
                        return 1;
                    }
                    return 0;
                }
                // Links opened in a new tab from a popup (`target="_blank"`) require a user
                // gesture, one-shot `popup_credit`, and `MAX_POPUP_URL_BYTES` (`popup.ts:169-180`;
                // READER-12 #441 Should-Fix #2).
                if opens_new_tab
                    && url.len() <= crate::prompts::MAX_POPUP_URL_BYTES
                    && user_gesture != 0
                    && browser_policy::destination_origin(&url).is_some()
                    && self.prompts.popup_credit.swap(false, Ordering::AcqRel)
                {
                    let background = *target_disposition.as_ref() == D::CEF_WOD_NEW_BACKGROUND_TAB;
                    let _ = self.out_tx.send(EngineMsg::PopupOpen {
                        tab_id: self.tab_id,
                        url,
                        background,
                    });
                    return 1;
                }
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: browser_policy::Refusal::Blocked.code().to_owned(),
                });
                return 1;
            }
            if !is_agent
                && let Some(ext_id) = crate::extensions::manifest::extension_id_from_url(&url)
                && self.ext_policy.allowed_ext_ids.lock().unwrap().iter().any(|id| id == ext_id)
            {
                if opens_new_tab {
                    if url.len() > crate::prompts::MAX_POPUP_URL_BYTES
                        || user_gesture == 0
                        || !self.prompts.popup_credit.swap(false, Ordering::AcqRel)
                    {
                        return 1;
                    }
                    let background = *target_disposition.as_ref() == D::CEF_WOD_NEW_BACKGROUND_TAB;
                    let _ = self.out_tx.send(EngineMsg::PopupOpen {
                        tab_id: self.tab_id,
                        url,
                        background,
                    });
                    return 1;
                }
                return 0;
            }
            let roots = self.file_roots.lock().unwrap().clone();
            if url.len() > crate::prompts::MAX_POPUP_URL_BYTES {
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: browser_policy::Refusal::Web.code().to_owned(),
                });
                return 1;
            }
            if let Some(why) = browser_policy::frame_guard(&url, true, &roots) {
                if user_gesture != 0
                    && !is_agent
                    && !self.ext_policy.isolated
                    && self.ext_policy.popup_ext_id.is_none()
                    && browser_policy::classify_app_link(&url, browser_policy::AppSchemeSource::Page).is_some()
                {
                    let _ = self.out_tx.send(EngineMsg::AppLinkBlocked { tab_id: self.tab_id, url });
                } else {
                    let _ = self.out_tx.send(EngineMsg::Refused {
                        tab_id: self.tab_id,
                        reason: why.code().to_owned(),
                    });
                }
                return 1;
            }
            if opens_new_tab {
                if user_gesture != 0 && self.prompts.popup_credit.swap(false, Ordering::AcqRel) {
                    let background = *target_disposition.as_ref() == D::CEF_WOD_NEW_BACKGROUND_TAB;
                    let _ = self.out_tx.send(EngineMsg::PopupOpen {
                        tab_id: self.tab_id,
                        url,
                        background,
                    });
                } else {
                    // Reject synthetic modifier-click bypasses (e.g. `new MouseEvent('click', { ctrlKey: true })`)
                    // without a real user gesture by converting to the blocked-popup bar (`review-rd-engine.md`).
                    let _ = self.out_tx.send(EngineMsg::PopupBlocked {
                        tab_id: self.tab_id,
                        url,
                    });
                }
                return 1;
            }
            if matches!(
                *target_disposition.as_ref(),
                D::CEF_WOD_OFF_THE_RECORD | D::CEF_WOD_NEW_PICTURE_IN_PICTURE
            ) {
                return 1;
            }
            0
        }

        fn auth_credentials(
            &self,
            _browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            is_proxy: ::std::os::raw::c_int,
            host: Option<&CefString>,
            port: ::std::os::raw::c_int,
            realm: Option<&CefString>,
            scheme: Option<&CefString>,
            callback: Option<&mut AuthCallback>,
        ) -> ::std::os::raw::c_int {
            if self.preview.is_some() {
                if let Some(cb) = callback {
                    cb.cancel();
                }
                return 1;
            }
            crate::prompts::handle_auth_credentials(
                self.tab_id,
                &self.prompt_shared,
                &self.prompts,
                &self.snap,
                &self.out_tx,
                origin_url,
                is_proxy,
                host,
                port,
                realm,
                scheme,
                callback,
            )
        }

        // Client certificate requests are always cancelled so no client cert is ever sent (`#63002`).
        fn on_select_client_certificate(
            &self,
            _browser: Option<&mut Browser>,
            _is_proxy: ::std::os::raw::c_int,
            _host: Option<&CefString>,
            _port: ::std::os::raw::c_int,
            _certificates: Option<&[Option<X509Certificate>]>,
            callback: Option<&mut SelectClientCertificateCallback>,
        ) -> ::std::os::raw::c_int {
            if let Some(cb) = callback {
                cb.select(None);
            }
            1
        }

        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            is_navigation: ::std::os::raw::c_int,
            _is_download: ::std::os::raw::c_int,
            request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut ::std::os::raw::c_int>,
        ) -> Option<ResourceRequestHandler> {
            if let Some(grant) = &self.preview {
                return crate::preview::context::handle_resource_request(grant, frame, request, is_navigation, request_initiator);
            }
            let is_main = frame.is_none_or(|f| f.is_main() == 1);
            let is_main_navigation = is_navigation != 0 && is_main;
            let is_subframe_navigation = is_navigation != 0 && !is_main;
            Some(TabResourceRequestHandler::new(
                self.file_roots.clone(),
                self.context_ready.clone(),
                self.prompts.clone(),
                is_main_navigation,
                is_subframe_navigation,
                self.context_scope_id.is_some(),
            ))
        }

        // The page's renderer went away (crashed, killed, out of memory): the tab keeps its address,
        // and a reload loads it in a new renderer, as Desktop's crashed tab does.
        fn on_render_process_terminated(
            &self,
            browser: Option<&mut Browser>,
            status: TerminationStatus,
            error_code: i32,
            error_string: Option<&CefString>,
        ) {
            self.prompts.reset_on_crash(self.tab_id, &self.out_tx);
            if self.prompt_shared.release_trace(self.tab_id)
                && let Some(host) = browser.and_then(|b| b.host())
            {
                let id = self.next_cdp_id.fetch_add(1, Ordering::Relaxed);
                let msg = serde_json::json!({ "id": id, "method": "Tracing.end", "params": {} }).to_string();
                host.send_dev_tools_message(Some(msg.as_bytes()));
            }
            self.emulation_scale.store(1.0f32.to_bits(), Ordering::Release);
            self.input_guard
                .lock()
                .unwrap()
                .reset_all(self.tab_id, &self.out_tx, "The page crashed before input completed.");
            let err_str = error_string.map(CefString::to_string).unwrap_or_default();
            let (_, was_playback) = self.media_gate.reset_audible();
            let (url, was_loading) = {
                let mut s = self.snap.lock().unwrap();
                let was_loading = s.loading;
                s.loading = false;
                s.audible = false;
                s.load_error = Some("page_crashed".into());
                let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
                (s.url.clone(), was_loading)
            };
            if was_playback {
                let _ = self.events.send(crate::Event::TabMeta {
                    tab_id: self.tab_id,
                    url: None,
                    title: None,
                    loading: None,
                    audible: Some(false),
                });
            }
            self.diagnostics.report_renderer_terminated(
                self.tab_id,
                status,
                error_code,
                &err_str,
                &url,
                was_loading,
                self.prompts.agent_driven.load(std::sync::atomic::Ordering::Relaxed),
                &self.out_tx,
            );
        }
    }
}
