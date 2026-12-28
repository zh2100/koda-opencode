use super::*;

impl EngineManager {
    pub(super) fn release_preview(&self, tab_id: u64, grant: Option<&Arc<PreviewGrant>>) {
        if let Some(g) = grant {
            g.revoke();
        }
        self.previews.cancel_tab_proxies(tab_id);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_tab(
        &mut self,
        tab_id: u64,
        url: &str,
        width_pt: f32,
        height_pt: f32,
        scale: f32,
        focused: bool,
        file_roots: Vec<String>,
        context: crate::wire::ContextKind,
        preview_spec: Option<PreviewSpec>,
        agent_driven: bool,
        isolated_flag: bool,
        allow_extension_pages: bool,
        is_popup: bool,
        ext_open_request_id: Option<u64>,
    ) {
        // Cleanly release any prior browser/grant/context on duplicate `tab_id` before opening.
        if let Some(prev) = self.tabs.remove(&tab_id) {
            self.permissions.on_tab_closed(tab_id);
            self.release_preview(tab_id, prev.preview.as_ref());
            prev.menu.cancel_all();
            prev.prompts.dismiss_all();
            prev.download_alive.store(false, Ordering::Release);
            prev.host.close_browser(1);
            self.downloads.close_tab(tab_id, prev.download_gen);
            for old_gen in prev.prior_download_gens {
                self.downloads.close_tab(tab_id, old_gen);
            }
            self.release_tab_context(tab_id);
            if !prev.isolated
                && !prev.is_popup
                && let Some(ext) = &mut self.extensions
            {
                ext.on_tab_closed(tab_id);
            }
        }
        // Normalize legacy `isolated: true` into a dedicated per-tab `ContextKind::Private`.
        let mut effective_context = if isolated_flag && context.is_default() && preview_spec.is_none() {
            crate::wire::ContextKind::Private
        } else {
            context
        };
        let mut preview_grant: Option<Arc<PreviewGrant>> = None;
        let mut refused_reason: Option<String> = None;
        let (mut refused_inherited_url, mut first_load_url): (Option<String>, Option<String>) = (None, None);
        let mut req_ctx: Option<RequestContext>;
        let context_ready;
        let deferred_initial;
        let tab_generation;
        let mut proxy_cfg = None;
        let mut is_allowed_ext_url: Option<String> = None;
        let mut allowed_ext_list: Vec<String> = Vec::new();
        let (initial_url, display_url, isolated, allow_extension_pages, is_popup) = if let Some(spec) =
            preview_spec.clone()
        {
            let (grant, internal, display) = match self.previews.create_grant(tab_id, spec, self.home.as_deref()) {
                Ok(v) => v,
                Err(code) => {
                    // Fail closed immediately — never fall through to `Default` context!
                    let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason: code.to_owned() });
                    return;
                }
            };
            let ctx_kind = grant.context_kind();
            let hooks = crate::preview::context::preview_context_hooks(
                grant.clone(),
                self.previews.clone(),
                self.out_tx.clone(),
            );
            let resolved_ctx = match self.contexts.resolve_with_hooks(&ctx_kind, tab_id, &internal, hooks) {
                Ok(r) => r,
                Err(fatal) => {
                    self.release_preview(tab_id, Some(&grant));
                    for tid in fatal.close_tabs {
                        self.close_and_refuse_tab(tid, fatal.reason);
                    }
                    let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason: fatal.reason.to_owned() });
                    return;
                }
            };
            effective_context = ctx_kind;
            preview_grant = Some(grant);
            req_ctx = resolved_ctx.request_context;
            context_ready = resolved_ctx.ready;
            deferred_initial = resolved_ctx.deferred_initial;
            tab_generation = resolved_ctx.generation;
            let init = if resolved_ctx.defer_initial_load { "about:blank".to_owned() } else { internal };
            (init, display, true, false, false)
        } else {
            let isolated = effective_context.is_isolated();
            let allow_ext = allow_extension_pages && !isolated && !agent_driven;
            let is_popup_valid = is_popup && allow_ext;
            let loaded_ext_list: Vec<String> = if allow_ext {
                self.extensions
                    .as_ref()
                    .map(|e| e.list_actions().into_iter().map(|a| a.ext_id).collect())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let matched_ext = crate::extensions::manifest::extension_id_from_url(url)
                .filter(|id| loaded_ext_list.iter().any(|allowed| allowed == id))
                .map(str::to_owned);
            if is_popup && (!is_popup_valid || matched_ext.is_none()) {
                let _ = self
                    .out_tx
                    .send(EngineMsg::Refused { tab_id, reason: browser_policy::Refusal::Blocked.code().to_owned() });
                return;
            }
            // Only tabs opened directly on an extension URL may navigate main frames inside that
            // extension's origin; regular web tabs keep `allowed_ext_list` empty.
            allowed_ext_list = matched_ext.clone().into_iter().collect();
            is_allowed_ext_url = matched_ext;
            let target_url = if is_allowed_ext_url.is_some() {
                url
            } else if let Some(why) = browser_policy::frame_guard(url, true, &file_roots) {
                refused_reason = Some(why.code().to_owned());
                "about:blank"
            } else if agent_driven && !isolated && self.permissions.has_inherited_default_grant(url) {
                refused_inherited_url = Some(url.to_owned());
                "about:blank"
            } else {
                url
            };
            let resolved_ctx = match self.contexts.resolve(&effective_context, tab_id, target_url) {
                Ok(r) => r,
                Err(fatal) => {
                    for tid in fatal.close_tabs {
                        self.close_and_refuse_tab(tid, fatal.reason);
                    }
                    let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason: fatal.reason.to_owned() });
                    return;
                }
            };
            if let Some((sid, applied, activate_ready)) = resolved_ctx.proxy_updated {
                for t in self.tabs.values_mut() {
                    if let crate::wire::ContextKind::RemoteServer { server_id: id, proxy: cur } = &mut t.context
                        && id.trim() == sid
                    {
                        *cur = Some(applied.clone());
                        *t.prompts.proxy.lock().unwrap() = Some(applied.clone());
                    }
                }
                if let Some(ready) = activate_ready {
                    ready.store(true, Ordering::Release);
                }
            }
            proxy_cfg = resolved_ctx.proxy;
            req_ctx = resolved_ctx.request_context;
            context_ready = resolved_ctx.ready;
            deferred_initial = resolved_ctx.deferred_initial;
            tab_generation = resolved_ctx.generation;
            self.seed_remote_partition(&effective_context);
            let sign_in_defers = !resolved_ctx.defer_initial_load
                && self.gate_remote_open(&effective_context, tab_id, tab_generation, target_url);
            if sign_in_defers {
                deferred_initial.store(true, Ordering::Release);
            }
            let (init, display) = crate::clipboard_gate::first_load_urls(
                agent_driven,
                resolved_ctx.defer_initial_load || sign_in_defers,
                is_allowed_ext_url.is_some(),
                target_url,
                &mut first_load_url,
            );
            (init, display, isolated, allow_ext, is_popup_valid)
        };
        let is_preview = preview_grant.is_some();
        let file_roots = Arc::new(Mutex::new(if is_preview { Vec::new() } else { file_roots }));
        let allowed_ext_ids = Arc::new(Mutex::new(allowed_ext_list));
        let view_state = Arc::new(Mutex::new(ViewRectState {
            width_pt: width_pt.max(1.0),
            height_pt: height_pt.max(1.0),
            scale: scale.max(1.0),
        }));
        let snap = Arc::new(Mutex::new(TabSnapshot {
            tab_id,
            url: display_url,
            title: "New tab".into(),
            loading: refused_reason.is_none(),
            can_go_back: false,
            can_go_forward: false,
            zoom: 1.0,
            cursor: CursorKind::Default,
            load_error: None,
            favicon: None,
            context: effective_context.redacted(),
            preview: preview_grant.as_ref().map(|g| g.kind.tag()),
            agent_driven,
            document: 0,
            audible: false,
        }));
        #[cfg(windows)]
        let frames: FrameRing =
            self.gpu.clone().map(|gpu| Arc::new(Mutex::new(crate::d3d_frames::TabFrames::new(gpu, tab_id))));
        #[cfg(target_os = "linux")]
        let frames: FrameRing = self.transport.frames().map(|f| Arc::new(Mutex::new(f)));
        #[cfg(target_os = "macos")]
        let frames: FrameRing = Arc::new(Mutex::new(crate::frame_crop::RepaintNeed::Idle));
        #[cfg(any(windows, target_os = "linux"))]
        let shared_texture = frames.is_some();
        #[cfg(target_os = "macos")]
        let shared_texture = true;
        let awake = Arc::new(AtomicBool::new(true));
        let render = TabRenderHandler::new(
            tab_id,
            view_state.clone(),
            self.mach_port.clone(),
            self.out_tx.clone(),
            Arc::new(AtomicU64::new(0)),
            awake.clone(),
            frames.clone(),
            #[cfg(target_os = "linux")]
            self.events.clone(),
            #[cfg(not(target_os = "linux"))]
            (),
        );
        let prompts = Arc::new(crate::prompts::TabPrompts::default());
        prompts.open_as(agent_driven, preview_grant.is_some());
        *prompts.proxy.lock().unwrap() = proxy_cfg;
        let favicon = Arc::new(crate::favicon::TabFavicon::default());
        let diagnostics = Arc::new(crate::diagnostics::TabDiagnostics::default());
        let menu_state = Arc::new(crate::menu::TabMenuState::default());
        let scope_id = crate::permissions::context_scope_id(&effective_context, tab_id);
        if scope_id.is_some()
            && let Some(ctx) = req_ctx.as_ref()
        {
            crate::permissions::block_device_permission_guards_for_origin(ctx, &initial_url);
        }
        let media_gate = Arc::new(crate::media_gate::TabMediaGate::new());
        let display = TabDisplayHandler::new(
            tab_id,
            preview_grant.clone(),
            snap.clone(),
            prompts.clone(),
            media_gate.clone(),
            self.permissions.clone(),
            scope_id.clone(),
            favicon,
            self.out_tx.clone(),
            self.events.clone(),
        );
        let load = TabLoadHandler::new(
            tab_id,
            file_roots.clone(),
            preview_grant.clone(),
            snap.clone(),
            prompts.clone(),
            media_gate.clone(),
            diagnostics.clone(),
            deferred_initial.clone(),
            self.out_tx.clone(),
            self.events.clone(),
        );
        let input_guard = Arc::new(Mutex::new(crate::input_guard::InputGuard::default()));
        let emulation_scale = Arc::new(std::sync::atomic::AtomicU32::new(1.0f32.to_bits()));
        let request = TabRequestHandler::new(
            tab_id,
            file_roots.clone(),
            TabExtPolicy {
                allowed_ext_ids: allowed_ext_ids.clone(),
                popup_ext_id: is_popup.then(|| is_allowed_ext_url.clone()).flatten(),
                isolated,
            },
            preview_grant.clone(),
            context_ready.clone(),
            snap.clone(),
            self.prompt_shared.clone(),
            prompts.clone(),
            media_gate.clone(),
            input_guard.clone(),
            emulation_scale.clone(),
            self.next_cdp_id.clone(),
            self.permissions.clone(),
            scope_id,
            diagnostics,
            self.out_tx.clone(),
            self.events.clone(),
        );
        let download_gen = self.downloads.alloc_tab_gen();
        let download_alive = Arc::new(AtomicBool::new(true));
        let block_downloads = is_popup
            || is_preview
            || matches!(
                effective_context,
                crate::wire::ContextKind::Preview { .. } | crate::wire::ContextKind::Artifact { .. }
            );
        let download = crate::downloads::TabDownloadHandler::new(
            tab_id,
            download_gen,
            download_alive.clone(),
            block_downloads,
            effective_context.is_isolated(),
            context_ready.clone(),
            prompts.clone(),
            self.downloads.clone(),
            self.out_tx.clone(),
        );
        let life_span = crate::prompts::TabLifeSpanHandler::new(
            tab_id,
            is_preview,
            context_ready.clone(),
            prompts.clone(),
            self.out_tx.clone(),
        );
        let jsdialog = crate::prompts::TabDialogHandler::new(
            tab_id,
            self.prompt_shared.clone(),
            prompts.clone(),
            preview_grant.clone(),
            self.out_tx.clone(),
        );
        let permission = crate::prompts::TabPermissionHandler::new(
            tab_id,
            is_preview,
            context_ready.clone(),
            self.prompt_shared.clone(),
            prompts.clone(),
            self.out_tx.clone(),
        );
        let dialog =
            crate::prompts::TabFileDialogHandler::new(tab_id, is_preview, prompts.clone(), self.out_tx.clone());
        let find = crate::find::TabFindHandler::new(
            tab_id,
            self.out_tx.clone(),
            std::sync::Arc::new(crate::find::FindState::default()),
        );
        let ext_menus = (!isolated && !is_popup && preview_grant.is_none())
            .then(|| self.extensions.as_ref().map(|e| e.context_menu_catalog()))
            .flatten();
        let context_menu = crate::menu::TabContextMenuHandler::new(
            tab_id,
            self.prompt_shared.clone(),
            prompts.clone(),
            file_roots.clone(),
            preview_grant.clone(),
            ext_menus,
            menu_state.clone(),
            self.out_tx.clone(),
        );
        let mut client = SidecarTabClient::new(
            render,
            display,
            load,
            request,
            download,
            life_span,
            jsdialog,
            permission,
            dialog,
            find,
            context_menu,
            crate::tab_client::TabFrameHandler::new(tab_id, prompts.clone(), self.events.clone()),
            prompts.clone(),
        );

        let mut win_info = WindowInfo::default().set_as_windowless(Default::default());
        win_info.shared_texture_enabled = i32::from(shared_texture);
        win_info.external_begin_frame_enabled = 0;

        let browser_settings = crate::clipboard_gate::browser_settings(BASE_COLOR, is_preview || agent_driven);

        // Hard fail-closed invariant: an isolated or preview tab must NEVER open without a
        // dedicated `CefRequestContext` (falling back to `None` would open it inside `Default`).
        if ((effective_context.is_isolated() || is_preview) && req_ctx.is_none())
            || (req_ctx.is_none() && !self.default_locked)
        {
            self.release_preview(tab_id, preview_grant.as_ref());
            self.release_tab_context(tab_id);
            let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason: "browser.context.unavailable".to_owned() });
            return;
        }

        // Tell ExtensionHost what kind of OSR target CEF is about to create synchronously.
        self.expect_ext_tab_target(isolated, is_preview, is_popup, is_allowed_ext_url.as_deref());

        let Some(browser) = cef::browser_host_create_browser_sync(
            Some(&win_info),
            Some(&mut client),
            Some(&CefString::from(initial_url.as_str())),
            Some(&browser_settings),
            crate::tab_client::print_gate_info(agent_driven || is_preview).as_mut(),
            req_ctx.as_mut(),
        ) else {
            self.release_preview(tab_id, preview_grant.as_ref());
            self.release_tab_context(tab_id);
            if let Some(ext) = &mut self.extensions {
                ext.cancel_expected_target();
            }
            if let Some(req_id) = ext_open_request_id
                && let Some((sid, rpc_id, _)) = self.pending_ext_opens.remove(&req_id)
                && let Some(ext) = &mut self.extensions
            {
                ext.fail_tab_create(&sid, rpc_id, "Could not create browser tab.");
            }
            let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason: "browser.context.unavailable".to_owned() });
            return;
        };
        let Some(host) = browser.host() else {
            self.release_preview(tab_id, preview_grant.as_ref());
            self.release_tab_context(tab_id);
            if let Some(ext) = &mut self.extensions {
                ext.cancel_expected_target();
            }
            let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason: "browser.context.unavailable".to_owned() });
            return;
        };
        // Initial visibility, FPS throttling, and GPU frame ring release are applied
        // uniformly via `self.on_tab_opened` right after insertion into `self.tabs`.

        let cdp_id_map = Arc::new(Mutex::new(HashMap::new()));
        let cdp_ledger = Arc::new(Mutex::new(crate::cdp_ledger::EngineCdpLedger::with_registered_exts(
            self.registered_ext_ids.clone(),
        )));
        let passkeys = Arc::new(crate::passkeys::TabPasskeyGate::new(tab_id, agent_driven));
        let notification_gate = Arc::new(crate::notification_gate::TabNotificationGate::new());
        let ext_cw =
            is_allowed_ext_url.as_deref().is_some_and(|id| self.ext_clipboard_write_ids.lock().unwrap().contains(id));
        let clipboard_gate = Arc::new(crate::clipboard_gate::TabClipboardGate::new(
            is_popup,
            is_preview,
            agent_driven,
            ext_cw,
            self.ext_clipboard_write_ids.clone(),
            first_load_url,
        ));
        let internal_picked = Arc::new(Mutex::new(Vec::new()));
        let pending_clears = Arc::new(Mutex::new(Vec::new()));
        let mut observer = TabCdpObserver::new(
            tab_id,
            is_popup,
            isolated,
            is_preview,
            preview_grant.clone(),
            snap.clone(),
            cdp_id_map.clone(),
            internal_picked.clone(),
            pending_clears.clone(),
            cdp_ledger.clone(),
            passkeys.clone(),
            media_gate.clone(),
            notification_gate.clone(),
            clipboard_gate.clone(),
            allowed_ext_ids.clone(),
            context_ready,
            self.prompt_shared.clone(),
            input_guard.clone(),
            emulation_scale.clone(),
            self.next_cdp_id.clone(),
            prompts.clone(),
            self.permissions.clone(),
            self.extensions.is_some(),
            self.events.clone(),
            self.out_tx.clone(),
        );
        let cdp_reg = host.add_dev_tools_message_observer(Some(&mut observer));
        // Extension tabs/popups use `arm_extension_tab` (`ExtensionDeferred`, #695-B1) so gates keep `Page`/`Runtime` while `Target.setAutoAttach` waits for any web commit.
        let mut arm = if is_popup || is_allowed_ext_url.is_some() {
            cdp_ledger.lock().unwrap().arm_extension_tab()
        } else {
            cdp_ledger.lock().unwrap().arm()
        };
        arm.extend(passkeys.attach_messages(None));
        arm.extend(media_gate.attach_messages(None));
        arm.extend(notification_gate.attach_messages(None));
        arm.extend(clipboard_gate.attach_messages(None));
        if agent_driven || is_preview {
            arm.push(passkeys.file_chooser_intercept_msg(true, None));
        }
        if !passkeys.native() || agent_driven {
            arm.extend(passkeys.enforce_messages());
        }
        for raw in arm {
            host.send_dev_tools_message(Some(raw.as_bytes()));
        }
        if let Some(dark) = self.dark {
            self.send_color_scheme(&host, dark);
        }
        // Only consume preserved hibernated download generations after browser creation succeeds.
        let prior_download_gens = self.hibernated_downloads.remove(&tab_id).unwrap_or_default();
        self.tabs.insert(
            tab_id,
            ManagedTab {
                browser,
                host,
                file_roots,
                allowed_ext_ids,
                allow_extension_pages,
                isolated,
                is_popup,
                preview: preview_grant,
                #[cfg(target_os = "linux")]
                preview_spec,
                view_state,
                snap,
                cdp_id_map,
                cdp_ledger,
                passkeys,
                media_gate,
                notification_gate,
                clipboard_gate,
                input_guard,
                emulation_scale,
                internal_picked,
                pending_clears,
                prompts,
                menu: menu_state,
                download_gen,
                prior_download_gens,
                download_alive,
                context: effective_context,
                last_loading: false,
                generation: tab_generation,
                deferred_initial,
                _cdp_reg: cdp_reg,
                held_buttons: 0,
                render_mode: lifecycle::TabRenderMode::AwakeBackground,
                awake,
                #[cfg(target_os = "linux")]
                shown: focused,
                frames,
                screen_info_sync: crate::frame_crop::ScreenInfoSync::Idle,
            },
        );
        self.on_tab_opened(tab_id, focused, is_popup);
        if !isolated && !is_preview && !is_popup {
            self.notify_ext_tab_opened(
                tab_id,
                &initial_url,
                width_pt,
                height_pt,
                focused,
                ext_open_request_id,
                agent_driven,
            );
        }
        if let Some(reason) = refused_reason {
            let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason });
        }
        if let Some(refused_url) = refused_inherited_url {
            let _ = self.out_tx.send(EngineMsg::ControlledPermissionRefused { tab_id, url: Some(refused_url) });
        }
    }

    pub(super) fn close_and_refuse_tab(&mut self, tab_id: u64, reason: &str) {
        let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason: reason.to_owned() });
        self.close_managed_tab(tab_id);
    }

    pub(super) fn send_color_scheme(&self, host: &BrowserHost, dark: bool) {
        let value = if dark { "dark" } else { "light" };
        self.send_internal_cdp(
            host,
            "Emulation.setEmulatedMedia",
            json!({ "features": [{ "name": "prefers-color-scheme", "value": value }] }),
        );
    }
}
