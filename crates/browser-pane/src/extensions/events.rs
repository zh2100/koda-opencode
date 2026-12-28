use super::*;

impl BrowserHost {
    pub(crate) fn handle_extension_msg(&mut self, msg: EngineMsg) -> bool {
        match msg {
            EngineMsg::ExtensionsState { extensions, .. } => {
                self.extensions.actions = extensions;
                true
            }
            EngineMsg::ExtensionAction { action } => {
                if let Some(existing) = self.extensions.actions.iter_mut().find(|a| a.ext_id == action.ext_id) {
                    *existing = action;
                } else {
                    self.extensions.actions.push(action);
                }
                true
            }
            EngineMsg::ExtensionPopupRequested { ext_id, url } => {
                let (placement, about_tab) = match std::mem::replace(&mut self.extensions.popup, PopupState::Closed) {
                    PopupState::AwaitingUrl { ext_id: wanted, placement, about_tab } if wanted == ext_id => {
                        (placement, about_tab)
                    }
                    PopupState::Open { tab_id, surface, .. } => {
                        surface.clear();
                        self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).remove(&tab_id);
                        self.send(HostMsg::CloseTab { tab_id });
                        (PopupPlacement::default(), self.focused_tab_id())
                    }
                    _ => (PopupPlacement::default(), self.focused_tab_id()),
                };
                // Only allow opening a page of `ext_id`'s own `chrome-extension://<ext_id>/` origin.
                let prefix = format!("chrome-extension://{ext_id}/");
                if !url.starts_with(&prefix) {
                    return true;
                }
                let tab_id = self.alloc_tab_id();
                let surface = TabSurface::new();
                if let Some(w) = &self.waker {
                    frame::wake_window(&surface, w);
                }
                self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).insert(tab_id, surface.clone());
                let scale = self.last_viewport.1.max(1.0);
                let init_size = (320u32, 420u32);
                self.extensions.popup = PopupState::Open {
                    ext_id,
                    tab_id,
                    url: url.clone(),
                    placement,
                    size: init_size,
                    about_tab,
                    surface,
                };
                self.extensions.popup_needs_focus = true;
                self.extensions.popup_focused = true;
                self.extensions.popup_refocus_page = false;
                self.send(HostMsg::OpenTab {
                    tab_id,
                    url,
                    width_pt: init_size.0 as f32,
                    height_pt: init_size.1 as f32,
                    scale,
                    focused: true,
                    file_roots: Vec::new(),
                    context: crate::protocol::ContextKind::Default,
                    preview: None,
                    agent_driven: false,
                    allow_extension_pages: true,
                    is_popup: true,
                    ext_open_request_id: None,
                });
                true
            }
            EngineMsg::ExtensionPopupResized { ext_id, width, height } => {
                let w = width.clamp(POPUP_MIN_W, POPUP_MAX_W);
                let h = height.clamp(POPUP_MIN_H, POPUP_MAX_H);
                let mut resized_tab = None;
                if let PopupState::Open { ext_id: open_id, tab_id, size, .. } = &mut self.extensions.popup
                    && open_id == &ext_id
                    && *size != (w, h)
                {
                    *size = (w, h);
                    resized_tab = Some(*tab_id);
                }
                if let Some(tab_id) = resized_tab {
                    let scale = self.last_viewport.1.max(1.0);
                    self.send(HostMsg::Resize { tab_id, width_pt: w as f32, height_pt: h as f32, scale });
                    return true;
                }
                false
            }
            EngineMsg::ExtensionOpenTab { request_id, ext_id, url, active } => {
                // Bound pending extension tab-open requests (`review-rd274.md` binding condition).
                if self.extensions.open_requests.len() >= 16 {
                    self.send(HostMsg::CancelExtensionOpenTab { request_id });
                    return false;
                }
                self.extensions.open_requests.push_back(ExtensionOpenRequest { request_id, ext_id, url, active });
                true
            }
            EngineMsg::ExtensionFocusTab { tab_id } => {
                self.extensions.focus_requests.push_back(tab_id);
                true
            }
            EngineMsg::ExtensionFiltersReady => {
                for (tab_id, url) in self.extensions.filter_gate.release() {
                    self.send(HostMsg::Navigate { tab_id, url });
                }
                true
            }
            EngineMsg::ExtensionUninstalled { ext_id, ok, error } => {
                if ok {
                    self.extensions.actions.retain(|a| a.ext_id != ext_id);
                }
                self.extensions.lifecycle_events.push_back(ExtensionLifecycleEvent::Uninstalled { ext_id, ok, error });
                true
            }
            EngineMsg::ExtensionReloaded { ext_id, ok, error } => {
                self.extensions.lifecycle_events.push_back(ExtensionLifecycleEvent::Reloaded { ext_id, ok, error });
                true
            }
            EngineMsg::ExtensionIntegrityFailed { ext_id } => {
                self.extensions.integrity_failures.push_back(ext_id);
                true
            }
            EngineMsg::ExtensionNotificationShow { ext_id, ext_name, notif_id, body } => {
                if self.extensions.notification_ops.len() >= 64 {
                    self.extensions.notification_ops.pop_front();
                }
                self.extensions.notification_ops.push_back(ExtensionNotificationOp::Show {
                    ext_id,
                    ext_name,
                    notif_id,
                    body,
                });
                true
            }
            EngineMsg::ExtensionNotificationClear { ext_id, notif_id } => {
                if self.extensions.notification_ops.len() >= 64 {
                    self.extensions.notification_ops.pop_front();
                }
                self.extensions.notification_ops.push_back(ExtensionNotificationOp::Clear { ext_id, notif_id });
                true
            }
            _ => false,
        }
    }

    pub(crate) fn on_extensions_ready(&mut self, extensions: bool) {
        if extensions && let Some(enabled) = self.extensions.notifications_enabled {
            self.send(HostMsg::SetNotificationsEnabled { enabled });
        }
        if !extensions || !self.extensions.startup_has_filters {
            for (tab_id, url) in self.extensions.filter_gate.release() {
                self.send(HostMsg::Navigate { tab_id, url });
            }
            return;
        }
        self.extensions.filter_gate.start_deadline(rune::time::Instant::now());
        self.send(HostMsg::ListExtensions { request_id: 0 });
    }

    pub(crate) fn on_tab_closed_extensions(&mut self, id: u64) {
        self.extensions.filter_gate.cancel_tab(id);
        if matches!(self.extensions.popup, PopupState::Open { about_tab: Some(tid), .. } | PopupState::AwaitingUrl { about_tab: Some(tid), .. } if tid == id)
        {
            self.close_extension_popup();
        }
    }
}
