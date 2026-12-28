use super::*;

impl EngineManager {
    pub(super) fn handle_msg(&mut self, msg: HostMsg) -> bool {
        match msg {
            HostMsg::Hello { mach_service, prompts, extensions, download_save, tab_lifecycle, .. } => {
                self.prompt_shared.enabled.store(prompts, Ordering::Relaxed);
                self.app_handles_ext_tabs = extensions;
                self.downloads.set_download_save_enabled(download_save);
                self.on_hello_lifecycle(tab_lifecycle);
                #[cfg(not(target_os = "macos"))]
                let _ = mach_service;
                #[cfg(target_os = "macos")]
                if let Some(name) = mach_service {
                    let port = crate::handlers::lookup_mach_port(&name);
                    self.mach_port.store(port, Ordering::Relaxed);
                }
                let _ = self.out_tx.send(EngineMsg::Ready {
                    chromium_major: sys::CHROME_VERSION_MAJOR as u32,
                    pid: std::process::id(),
                    downloads: true,
                    policy: true,
                    prompts,
                    popups: true,
                    find: true,
                    context_menu: prompts,
                    partitions: true,
                    remote_proxy: true,
                    agent_tools: true,
                    preview: true,
                    permission_sync: true,
                    preview_credit: true,
                    frame_authority: true,
                    extensions: true,
                    cookies: true,
                    agent_files: true,
                    passkeys: true,
                    trace_isolation: true,
                    menu_extras: true,
                    tab_lifecycle: true,
                    tab_hibernation: true,
                    retain_hidden_frame: true,
                    host_clipboard: true,
                    #[cfg(target_os = "linux")]
                    x11_clipboard: crate::linux_gpu::is_x11(),
                    #[cfg(not(target_os = "linux"))]
                    x11_clipboard: false,
                });
                for (&tab_id, t) in &self.tabs {
                    t.menu.cancel_all();
                    if prompts {
                        t.prompts.replay_pending(tab_id, &self.out_tx);
                    } else {
                        t.prompts.dismiss_all();
                    }
                }
                for ext_id in &self.rejected_exts {
                    let _ = self.out_tx.send(EngineMsg::ExtensionIntegrityFailed { ext_id: ext_id.clone() });
                }
                if self.extensions.as_ref().is_none_or(|e| e.filters_ready()) {
                    let _ = self.out_tx.send(EngineMsg::ExtensionFiltersReady);
                }
                if !self.tabs.is_empty() {
                    let list: Vec<TabSnapshot> = self.tabs.values().map(|t| t.snap.lock().unwrap().clone()).collect();
                    let _ = self.out_tx.send(EngineMsg::TabList { tabs: list });
                    for t in self.tabs.values_mut() {
                        t.screen_info_sync.step(crate::frame_crop::ScreenInfoEvent::Cleared);
                        #[cfg(windows)]
                        if let Some(ring) = &t.frames {
                            ring.lock().unwrap().forget_reads();
                        }
                        #[cfg(target_os = "linux")]
                        if let Some(ring) = &t.frames {
                            let _ = ring.lock().unwrap().step(crate::dmabuf_frames::Event::Released);
                        }
                        #[cfg(target_os = "macos")]
                        crate::frame_crop::step_repaint(
                            &mut t.frames.lock().unwrap(),
                            crate::frame_crop::RepaintEvent::Cleared,
                        );
                        if !tab_lifecycle && t.render_mode.is_awake() {
                            t.host.invalidate(PaintElementType::default());
                        }
                    }
                }
            }
            HostMsg::OpenTab {
                tab_id,
                url,
                width_pt,
                height_pt,
                scale,
                focused,
                file_roots: _,
                context,
                preview,
                agent_driven,
                isolated,
                allow_extension_pages,
                is_popup,
                ext_open_request_id,
            } => {
                // Raw `file://` is banned unconditionally engine-wide; local workspace previews use
                // isolated `oc-preview://` grants instead of `file_roots`.
                self.open_tab(
                    tab_id,
                    &url,
                    width_pt,
                    height_pt,
                    scale,
                    focused,
                    Vec::new(),
                    context,
                    preview,
                    agent_driven,
                    isolated,
                    allow_extension_pages,
                    is_popup,
                    ext_open_request_id,
                );
            }
            HostMsg::ClickExtension { ext_id } => self.cmd_click_extension(&ext_id),
            HostMsg::ListExtensions { request_id } => self.cmd_list_extensions(request_id),
            HostMsg::UninstallExtension { ext_id } => self.cmd_uninstall_extension(&ext_id),
            HostMsg::ReloadExtension { ext_id } => self.cmd_reload_extension(&ext_id),
            HostMsg::CancelExtensionOpenTab { request_id } => self.cmd_cancel_extension_open_tab(request_id),
            HostMsg::ExtensionMetrics { request_id } => self.cmd_extension_metrics(request_id),
            HostMsg::SetTabPolicy { tab_id, file_roots: _ } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.file_roots.lock().unwrap().clear();
                }
            }
            HostMsg::CloseTab { tab_id } => self.close_managed_tab(tab_id),
            HostMsg::FocusTab { tab_id } => self.handle_focus_tab(tab_id),
            HostMsg::SetVisibleTabs { tab_ids } => self.handle_set_visible_tabs(tab_ids),
            HostMsg::SetTabUnthrottled { tab_id, active } => self.handle_set_tab_unthrottled(tab_id, active),
            HostMsg::FreezeTab { tab_id, frozen } => self.handle_freeze_tab(tab_id, frozen),
            HostMsg::HibernateTab { tab_id } => self.handle_hibernate_tab(tab_id),
            HostMsg::DropHiddenFrame { tab_id } => self.handle_drop_hidden_frame(tab_id),
            HostMsg::Navigate { tab_id, url } => {
                if let Some((is_preview, is_popup, snap_url, is_agent, isolated, ext_allowed, roots)) =
                    self.tabs.get(&tab_id).map(|t| {
                        let snap_url = t.snap.lock().unwrap().url.clone();
                        let is_agent = t.prompts.agent_driven.load(Ordering::Relaxed);
                        let ext_allowed = crate::extensions::manifest::extension_id_from_url(&url)
                            .is_some_and(|id| t.allowed_ext_ids.lock().unwrap().iter().any(|a| a == id));
                        (
                            t.preview.is_some(),
                            t.is_popup,
                            snap_url,
                            is_agent,
                            t.isolated,
                            ext_allowed,
                            t.file_roots.lock().unwrap().clone(),
                        )
                    })
                {
                    if is_preview {
                        // A preview tab stays inside its isolated context; web navigations open in a normal context.
                        let _ = self.out_tx.send(EngineMsg::Refused {
                            tab_id,
                            reason: browser_policy::Refusal::Workspace.code().to_owned(),
                        });
                        return true;
                    }
                    // Popups stay strictly on their own `chrome-extension://<id>/` origin.
                    if is_popup {
                        let own = crate::extensions::manifest::extension_id_from_url(&snap_url);
                        let target = crate::extensions::manifest::extension_id_from_url(&url);
                        if own != target || target.is_none() {
                            let _ = self.out_tx.send(EngineMsg::Refused {
                                tab_id,
                                reason: browser_policy::Refusal::Blocked.code().to_owned(),
                            });
                            return true;
                        }
                    }
                    let ext_ok = !is_agent && !isolated && ext_allowed;
                    if !ext_ok && let Some(why) = browser_policy::frame_guard(&url, true, &roots) {
                        let _ = self.out_tx.send(EngineMsg::Refused { tab_id, reason: why.code().to_owned() });
                    } else if is_agent
                        && !isolated
                        && self.tabs.get(&tab_id).is_some_and(|t| t.preview.is_none())
                        && self.permissions.has_inherited_default_grant(&url)
                    {
                        let _ = self.out_tx.send(EngineMsg::ControlledPermissionRefused { tab_id, url: Some(url) });
                    } else {
                        match self.contexts.gate_navigation(tab_id, &url) {
                            Ok(true) => {
                                self.ensure_tab_unfrozen(tab_id);
                                if self.gate_remote_sign_in_nav(tab_id, &url) {
                                    self.mark_tab_waiting_sign_in(tab_id);
                                } else if let Some(t) = self.tabs.get(&tab_id) {
                                    t.deferred_initial.store(false, Ordering::Release);
                                    if !t.clipboard_gate.replace_held_first_load(&url)
                                        && let Some(frame) = t.browser.main_frame()
                                    {
                                        t.prompts.set_pending_top_url(Some(url.clone()));
                                        frame.load_url(Some(&CefString::from(url.as_str())));
                                    }
                                }
                            }
                            Ok(false) => {
                                self.cookies.cancel_tab_gate(tab_id);
                                if let Some(t) = self.tabs.get(&tab_id) {
                                    t.deferred_initial
                                        .store(!url.trim().eq_ignore_ascii_case("about:blank"), Ordering::Release);
                                }
                            }
                            Err("browser.proxy.required") => {
                                // Transient proxy suspension: hold navigation & report refusal
                                // without destroying the user's open page.
                                let _ = self
                                    .out_tx
                                    .send(EngineMsg::Refused { tab_id, reason: "browser.proxy.required".to_owned() });
                            }
                            Err(reason) => self.close_and_refuse_tab(tab_id, reason),
                        }
                    }
                }
            }
            HostMsg::Back { tab_id } => {
                self.ensure_tab_unfrozen(tab_id);
                self.cancel_tab_sign_in_gate(tab_id, false);
                if let Some(t) = self.tabs.get(&tab_id) {
                    if self.contexts.is_tab_ready(tab_id) {
                        if !self.refuse_history_nav_if_inherited(tab_id, t, -1) {
                            t.browser.go_back();
                        }
                    } else if self.contexts.is_tab_suspended(tab_id) {
                        let _ = self
                            .out_tx
                            .send(EngineMsg::Refused { tab_id, reason: "browser.proxy.required".to_owned() });
                    }
                }
            }
            HostMsg::Forward { tab_id } => {
                self.ensure_tab_unfrozen(tab_id);
                self.cancel_tab_sign_in_gate(tab_id, false);
                if let Some(t) = self.tabs.get(&tab_id) {
                    if self.contexts.is_tab_ready(tab_id) {
                        if !self.refuse_history_nav_if_inherited(tab_id, t, 1) {
                            t.browser.go_forward();
                        }
                    } else if self.contexts.is_tab_suspended(tab_id) {
                        let _ = self
                            .out_tx
                            .send(EngineMsg::Refused { tab_id, reason: "browser.proxy.required".to_owned() });
                    }
                }
            }
            HostMsg::Reload { tab_id, ignore_cache } => {
                self.ensure_tab_unfrozen(tab_id);
                // A reload while waiting on the initial sign-in copy lets the held URL satisfy it (`navigation-turn.ts:51`).
                if self.cookies.is_tab_gated(tab_id) {
                    return true;
                }
                if let Some(t) = self.tabs.get(&tab_id) {
                    if self.contexts.is_tab_ready(tab_id) {
                        if ignore_cache {
                            t.browser.reload_ignore_cache();
                        } else {
                            t.browser.reload();
                        }
                    } else if self.contexts.is_tab_suspended(tab_id) {
                        let _ = self
                            .out_tx
                            .send(EngineMsg::Refused { tab_id, reason: "browser.proxy.required".to_owned() });
                    }
                }
            }
            HostMsg::Stop { tab_id } => {
                self.cancel_tab_sign_in_gate(tab_id, true);
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.browser.stop_load();
                    t.prompts.clear_auth_on_nav(tab_id, &self.out_tx);
                }
            }
            HostMsg::SetZoom { tab_id, factor } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    let level = factor.max(0.25).ln() / 1.2f64.ln();
                    t.host.set_zoom_level(level);
                    let mut s = t.snap.lock().unwrap();
                    s.zoom = factor;
                    let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
                }
            }
            // The pages' `prefers-color-scheme` follows the app's scheme, not the system's: the
            // context's Chrome colour scheme doesn't reach windowless pages, DevTools emulation does.
            HostMsg::SetColorScheme { dark } => {
                self.dark = Some(dark);
                for t in self.tabs.values() {
                    self.send_color_scheme(&t.host, dark);
                }
            }
            HostMsg::SetFrameRate { fps } => self.set_frame_rate(fps),
            HostMsg::Emulate { tab_id, device, scale } => {
                if let Some(t) = self.tabs.get(&tab_id)
                    && self.contexts.is_tab_ready(tab_id)
                {
                    let applied = if device.is_some() && scale.is_finite() { scale.clamp(0.25, 4.0) } else { 1.0 };
                    t.emulation_scale.store(applied.to_bits(), Ordering::Release);
                    emulation::apply(device.as_ref(), scale, |method, params| {
                        self.send_internal_cdp(&t.host, method, params)
                    });
                }
            }
            HostMsg::Resize { tab_id, width_pt, height_pt, scale } => {
                self.handle_resize_tab(tab_id, width_pt, height_pt, scale);
            }
            HostMsg::MouseMove { tab_id, x, y, mods, leave } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    let ev = MouseEvent {
                        x: x.round() as i32,
                        y: y.round() as i32,
                        modifiers: cef_mods(mods) | t.held_buttons,
                    };
                    t.host.send_mouse_move_event(Some(&ev), i32::from(leave));
                }
            }
            HostMsg::MouseButton { tab_id, x, y, button, up, clicks, mods } => {
                // The person's press takes the tab back before the click reaches the page, so a
                // file picker this click opens is theirs (official `policy.ts:121-125`).
                if !up {
                    self.focused_tab = Some(tab_id);
                    self.set_user_reclaimed(tab_id, true);
                }
                if let Some(t) = self.tabs.get_mut(&tab_id) {
                    let (btn, flag): (MouseButtonType, u32) = match button {
                        PointerBtn::Secondary => (
                            sys::cef_mouse_button_type_t::MBT_RIGHT.into(),
                            event_flag(sys::cef_event_flags_t::EVENTFLAG_RIGHT_MOUSE_BUTTON),
                        ),
                        PointerBtn::Middle => (
                            sys::cef_mouse_button_type_t::MBT_MIDDLE.into(),
                            event_flag(sys::cef_event_flags_t::EVENTFLAG_MIDDLE_MOUSE_BUTTON),
                        ),
                        PointerBtn::Primary => (
                            sys::cef_mouse_button_type_t::MBT_LEFT.into(),
                            event_flag(sys::cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON),
                        ),
                    };
                    if up {
                        t.held_buttons &= !flag;
                    } else {
                        t.held_buttons |= flag;
                        t.host.set_focus(1);
                        t.prompts.popup_credit.store(true, Ordering::Release);
                        t.prompts.menu_suppressed.store(false, Ordering::Release);
                    }
                    let ev = MouseEvent {
                        x: x.round() as i32,
                        y: y.round() as i32,
                        modifiers: cef_mods(mods) | t.held_buttons,
                    };
                    t.host.send_mouse_click_event(Some(&ev), btn, i32::from(up), clicks as i32);
                }
            }
            HostMsg::Wheel { tab_id, x, y, dx, dy, mods } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    let ev = MouseEvent {
                        x: x.round() as i32,
                        y: y.round() as i32,
                        modifiers: cef_mods(mods) | t.held_buttons,
                    };
                    let (dx, dy) = crate::handlers::wheel_delta(dx, dy);
                    t.host.send_mouse_wheel_event(Some(&ev), dx.round() as i32, dy.round() as i32);
                }
            }
            HostMsg::Key { tab_id, down, text, named, mods } => {
                if down {
                    self.set_user_reclaimed(tab_id, true);
                }
                if let Some(t) = self.tabs.get(&tab_id) {
                    if down {
                        t.prompts.popup_credit.store(true, Ordering::Release);
                        t.prompts.menu_suppressed.store(false, Ordering::Release);
                    }
                    send_key(&t.host, down, text.as_deref(), named.as_deref(), cef_mods(mods));
                }
            }
            HostMsg::EditCmd { tab_id, cmd } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    crate::menu_extras::run_edit_cmd(t, &cmd);
                }
            }
            HostMsg::CopySelection { tab_id, cut } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    crate::menu_extras::start_copy_selection(t, &self.next_cdp_id, cut);
                }
            }
            HostMsg::PasteText { tab_id, text } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    crate::menu_extras::paste_host_text(t, &text);
                }
            }
            HostMsg::Ime { tab_id, commit, preedit } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    if let Some(c) = commit {
                        t.host.ime_commit_text(
                            Some(&CefString::from(c.as_str())),
                            Some(&crate::menu_extras::INVALID_CEF_RANGE),
                            0,
                        );
                    } else if let Some(p) = preedit {
                        if p.is_empty() {
                            t.host.ime_cancel_composition();
                        } else {
                            let end = u32::try_from(p.encode_utf16().count()).unwrap_or(u32::MAX);
                            let sel = cef::Range { from: end, to: end };
                            t.host.ime_set_composition(
                                Some(&CefString::from(p.as_str())),
                                None,
                                Some(&crate::menu_extras::INVALID_CEF_RANGE),
                                Some(&sel),
                            );
                        }
                    }
                }
            }
            HostMsg::SetInspect { tab_id, enabled } => self.handle_set_inspect(tab_id, enabled),
            HostMsg::HighlightNode { tab_id, backend_node_id } => self.handle_highlight_node(tab_id, backend_node_id),
            HostMsg::CdpCall { tab_id, request_id, method, params, session_id } => {
                self.ensure_tab_unfrozen(tab_id);
                self.set_user_reclaimed(tab_id, false);
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.prompts.agent_command(method.starts_with("Input."));
                }
                self.handle_cdp_call(tab_id, request_id, method, params, session_id);
            }
            HostMsg::SiteCookies { tab_id, request_id } => {
                self.ensure_tab_unfrozen(tab_id);
                if let Some(t) = self.tabs.get(&tab_id) {
                    let not_ready =
                        (!self.contexts.is_tab_ready(tab_id)).then(|| self.contexts.not_ready_reason(tab_id));
                    crate::cdp_ledger::handle_site_cookies(
                        tab_id,
                        request_id,
                        not_ready,
                        t,
                        &self.next_cdp_id,
                        &self.out_tx,
                    );
                }
            }
            HostMsg::ClearSite { tab_id, request_id } => {
                self.ensure_tab_unfrozen(tab_id);
                self.handle_clear_site(tab_id, request_id);
            }
            #[cfg(target_os = "linux")]
            HostMsg::FrameRead { tab_id, pool, frame_id } => {
                if let Some(ring) = self.tabs.get(&tab_id).and_then(|t| t.frames.as_ref()) {
                    self.run_frames(
                        tab_id,
                        ring.lock().unwrap().step(crate::dmabuf_frames::Event::Read { pool, frame_id }),
                    );
                }
            }
            #[cfg(target_os = "linux")]
            HostMsg::DmabufFailed { reason } => {
                self.frames_failed(crate::dmabuf_frames::Failure::Share(format!("the app: {reason}")))
            }
            #[cfg(not(target_os = "linux"))]
            HostMsg::FrameRead { .. } | HostMsg::DmabufFailed { .. } => {}
            HostMsg::AnswerDialog { tab_id, id, accept, text } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.prompts.answer_dialog(id, accept, &text);
                }
            }
            HostMsg::AnswerPermission { tab_id, id, allow, dismiss, persist } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    let ctx_scope = crate::permissions::context_scope_id(&t.context, tab_id);
                    let ctx = t
                        .host
                        .request_context()
                        .or_else(|| t.context.is_default().then(cef::request_context_get_global_context).flatten());
                    t.prompts.answer_permission(
                        tab_id,
                        id,
                        allow,
                        dismiss,
                        persist,
                        ctx_scope.as_deref(),
                        ctx.as_ref(),
                        &self.permissions,
                    );
                    for raw in t.prompts.take_gate_answers() {
                        t.host.send_dev_tools_message(Some(raw.as_bytes()));
                    }
                    if allow && ctx_scope.is_none() {
                        self.flush_bfcache_for_default_tabs();
                    }
                }
            }
            HostMsg::ResetPermission { origin, kind } => {
                self.permissions.reset_profile_permission(&origin, kind);
                // No unused media-gate Allow outlives a change to the site's permissions.
                self.tabs.values().for_each(|t| t.prompts.clear_media_gate_allows());
            }
            HostMsg::SyncSitePermissions { entries } => {
                self.permissions.sync_profile_permissions(&entries);
                self.tabs.values().for_each(|t| t.prompts.clear_media_gate_allows());
                if entries.iter().any(|e| e.allow) {
                    self.flush_bfcache_for_default_tabs();
                }
            }
            HostMsg::AnswerAuth { tab_id, id, username, password } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.prompts.answer_auth(id, username.as_deref(), password.as_deref());
                }
            }
            HostMsg::AnswerDownloadSave { tab_id, id, path } => {
                let ready = self.tabs.contains_key(&tab_id) && self.contexts.is_tab_ready(tab_id);
                // A tab whose first navigation became this download has nothing to show once the
                // download has its place or was cancelled (official `chromium.ts:1076-1083`); the app
                // closes it if a page opened it (`closesUnshown`, `window-open.ts`).
                if self.downloads.answer_save(tab_id, id, path.as_deref(), ready)
                    && let Some(t) = self.tabs.get(&tab_id)
                    && !t.is_popup
                    && t.snap.lock().unwrap().document == 0
                    && t.browser.can_go_back() == 0
                    && !t.prompts.agent_owns_dialogs()
                {
                    let _ = self.out_tx.send(EngineMsg::DownloadOnlyTab { tab_id });
                }
            }
            HostMsg::SetAgentDriven { tab_id, agent_driven } => {
                self.handle_set_agent_driven(tab_id, agent_driven);
            }
            HostMsg::TypedCdpCall { tab_id, request_id, method, params, session_id, frame_id } => {
                self.ensure_tab_unfrozen(tab_id);
                self.set_user_reclaimed(tab_id, false);
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.prompts.agent_command(method.starts_with("Input."));
                    let not_ready =
                        (!self.contexts.is_tab_ready(tab_id)).then(|| self.contexts.not_ready_reason(tab_id));
                    crate::cdp_ledger::handle_typed_cdp_call(
                        tab_id,
                        request_id,
                        not_ready,
                        t,
                        &self.prompt_shared,
                        &self.permissions,
                        &self.next_cdp_id,
                        &self.out_tx,
                        self.extensions.is_some(),
                        method,
                        params,
                        session_id,
                        frame_id,
                    );
                }
            }
            HostMsg::UploadFiles { tab_id, request_id, backend_node_id, files, session_id, frame_id } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.prompts.agent_command(false);
                    let not_ready =
                        (!self.contexts.is_tab_ready(tab_id)).then(|| self.contexts.not_ready_reason(tab_id));
                    crate::agent::handle_upload_files(
                        t,
                        &self.permissions,
                        &self.profile_dir,
                        tab_id,
                        request_id,
                        not_ready,
                        backend_node_id,
                        &files,
                        session_id,
                        frame_id,
                        &self.next_cdp_id,
                        &self.out_tx,
                    );
                }
            }
            HostMsg::DropFiles { tab_id, request_id, x, y, files } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.prompts.agent_input();
                    let not_ready = (!self.contexts.is_tab_ready(tab_id))
                        .then(|| self.contexts.not_ready_reason(tab_id))
                        .or_else(|| self.whole_tab_granted(t));
                    crate::agent::handle_drop_files(
                        t,
                        &self.permissions,
                        &self.profile_dir,
                        tab_id,
                        request_id,
                        not_ready,
                        x,
                        y,
                        &files,
                        &self.next_cdp_id,
                        &self.out_tx,
                    );
                }
            }
            HostMsg::ClearSiteCache { tab_id, request_id } => {
                self.ensure_tab_unfrozen(tab_id);
                if let Some(t) = self.tabs.get(&tab_id) {
                    if !self.contexts.is_tab_ready(tab_id) {
                        let reason = self.contexts.not_ready_reason(tab_id);
                        let _ = self.out_tx.send(EngineMsg::CdpResponse {
                            tab_id,
                            request_id,
                            ok: false,
                            result: json!({ "message": reason }),
                        });
                        return true;
                    }
                    let url = t.snap.lock().unwrap().url.clone();
                    if let Some(origin) = browser_policy::destination_origin(&url) {
                        self.send_internal_cdp(
                            &t.host,
                            "Storage.clearDataForOrigin",
                            json!({
                                "origin": origin,
                                "storageTypes": "cache_storage,service_workers,shader_cache",
                            }),
                        );
                        self.send_internal_cdp(&t.host, "Network.clearBrowserCache", json!({}));
                        t.browser.reload_ignore_cache();
                    }
                    let _ = self.out_tx.send(EngineMsg::CdpResponse {
                        tab_id,
                        request_id,
                        ok: true,
                        result: json!({ "cleared": true }),
                    });
                }
            }
            HostMsg::Find { tab_id, query, forward, match_case, find_next, user_initiated } => {
                self.handle_find(tab_id, &query, forward, match_case, find_next, user_initiated);
            }
            HostMsg::StopFind { tab_id, clear_selection } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    t.host.stop_finding(i32::from(clear_selection));
                }
            }
            HostMsg::ContextMenuAction { tab_id, id, action } => {
                if let Some(t) = self.tabs.get(&tab_id) {
                    if !self.contexts.is_tab_ready(tab_id) {
                        t.menu.cancel_all();
                        return true;
                    }
                    let roots = t.file_roots.lock().unwrap().clone();
                    let block_downloads = t.preview.is_some()
                        || matches!(
                            t.context,
                            crate::wire::ContextKind::Preview { .. } | crate::wire::ContextKind::Artifact { .. }
                        );
                    let follow_up = t.menu.execute(
                        tab_id,
                        t.download_gen,
                        id,
                        action,
                        &t.browser,
                        &t.host,
                        &roots,
                        block_downloads,
                        &self.downloads,
                    );
                    match follow_up {
                        Some(crate::menu::MenuFollowUp::Extension { ext_id, item_id, target }) => {
                            if !t.isolated
                                && !t.is_popup
                                && t.preview.is_none()
                                && let Some(ext) = self.extensions.as_mut()
                            {
                                let effects = ext.on_context_menu_clicked(tab_id, &ext_id, &item_id, &target);
                                self.run_ext_effects(effects);
                            }
                        }
                        Some(crate::menu::MenuFollowUp::CopyImage { url, frame_id }) => {
                            crate::menu_extras::start_copy_image(
                                tab_id,
                                t,
                                &self.next_cdp_id,
                                &url,
                                frame_id,
                                &self.out_tx,
                            );
                        }
                        Some(crate::menu::MenuFollowUp::CopyText { text }) => {
                            let _ = self.out_tx.send(EngineMsg::CopiedText { tab_id, text });
                        }
                        Some(crate::menu::MenuFollowUp::CopySelection { cut }) => {
                            crate::menu_extras::start_copy_selection(t, &self.next_cdp_id, cut);
                        }
                        None => {}
                    }
                }
            }
            HostMsg::SetPartitionProxy { server_id, proxy } => {
                let sid = server_id.trim();
                match self.contexts.set_partition_proxy(sid, proxy) {
                    Ok(crate::context::ProxyUpdate::Applied { config, activate_ready }) => {
                        for t in self.tabs.values_mut() {
                            if let crate::wire::ContextKind::RemoteServer { server_id: id, proxy: cur } = &mut t.context
                                && id.trim() == sid
                            {
                                *cur = Some(config.clone());
                                *t.prompts.proxy.lock().unwrap() = Some(config.clone());
                            }
                        }
                        if let Some(ready) = activate_ready {
                            ready.store(true, Ordering::Release);
                        }
                    }
                    Ok(crate::context::ProxyUpdate::Suspended(tabs)) => {
                        // Transient proxy loss: keep live tabs & unsaved state intact while blocking
                        // every request/CDP/menu/navigation fail-closed until a new proxy arrives.
                        for tid in tabs {
                            self.cookies.cancel_tab_gate(tid);
                            self.downloads.cancel_pending_saves_for_tab(tid);
                            if let Some(t) = self.tabs.get_mut(&tid) {
                                if let crate::wire::ContextKind::RemoteServer { proxy: cur, .. } = &mut t.context {
                                    *cur = None;
                                }
                                *t.prompts.proxy.lock().unwrap() = None;
                                t.deferred_initial.store(false, Ordering::Release);
                                let mut s = t.snap.lock().unwrap();
                                if s.loading {
                                    s.loading = false;
                                    let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
                                }
                            }
                            let _ = self
                                .out_tx
                                .send(EngineMsg::Refused { tab_id: tid, reason: "browser.proxy.required".to_owned() });
                        }
                    }
                    Err(fatal) => {
                        for tid in fatal.close_tabs {
                            self.close_and_refuse_tab(tid, fatal.reason);
                        }
                    }
                }
            }
            HostMsg::DropContext { context } => {
                let live_tabs = self.contexts.tabs_for_context(&context);
                for tid in live_tabs {
                    self.close_managed_tab(tid);
                }
                if let crate::wire::ContextKind::RemoteServer { server_id, .. } = &context {
                    self.cookies.on_partition_dropped(server_id);
                }
                self.contexts.drop_context(&context);
            }
            msg @ (HostMsg::ProfileCookiesList { .. }
            | HostMsg::ProfileCookiesSet { .. }
            | HostMsg::ProfileCookieDelete { .. }
            | HostMsg::ProfileProbeCookies { .. }
            | HostMsg::ClearProfileData { .. }
            | HostMsg::SetShareSignIns { .. }
            | HostMsg::SyncRemoteCookies { .. }) => self.handle_profile_cookies(msg),
            HostMsg::PreviewResponseHead { req_id, ok, status, mime, content_length, content_range } => {
                self.previews.deliver_head(req_id, ok, status, &mime, content_length, content_range);
            }
            HostMsg::PreviewResponseChunk { req_id, data_b64 } => {
                self.previews.deliver_chunk(req_id, &data_b64);
            }
            HostMsg::PreviewResponseEnd { req_id, ok } => {
                self.previews.deliver_end(req_id, ok);
            }
            HostMsg::ExtensionNotificationEvent { ext_id, notif_id, clicked, by_user } => {
                self.notification_event(&ext_id, &notif_id, clicked, by_user)
            }
            HostMsg::SetNotificationsEnabled { enabled } => {
                if let Some(ext) = &mut self.extensions {
                    ext.set_notifications_enabled(enabled);
                }
            }
            HostMsg::Shutdown => {
                self.permissions.shutdown();
                let drained: Vec<_> = self.tabs.drain().collect();
                for (tab_id, t) in drained {
                    self.release_preview(tab_id, t.preview.as_ref());
                    t.menu.cancel_all();
                    t.prompts.dismiss_all();
                    t.download_alive.store(false, Ordering::Release);
                    t.host.close_browser(1);
                }
                self.downloads.close_all();
                self.previews.cancel_all_proxies();
                self.contexts.release_all();
                return false;
            }
        }
        true
    }
}
