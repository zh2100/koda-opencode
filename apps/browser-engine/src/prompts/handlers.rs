use super::*;

/// Maximum URL byte length emitted in `EngineMsg::PopupBlocked` (prevents multi-MiB query
/// exfiltration behind a truncated `short_host` popup notice).
pub const MAX_POPUP_URL_BYTES: usize = 16_384;

wrap_life_span_handler! {
    pub struct TabLifeSpanHandler {
        tab_id: u64,
        is_preview: bool,
        context_ready: Arc<AtomicBool>,
        prompts: Arc<TabPrompts>,
        out_tx: Output,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: ::std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: ::std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            if !self.context_ready.load(Ordering::Acquire) {
                return 1;
            }
            let raw = target_url.map(CefString::to_string).unwrap_or_default();
            let url = if raw.len() > MAX_POPUP_URL_BYTES {
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: browser_policy::Refusal::Web.code().to_owned(),
                });
                return 1;
            } else if raw.trim().is_empty() {
                "about:blank".to_owned()
            } else {
                raw
            };
            // Pop-ups are never permitted to open `file://` or non-HTTP(S) schemes (`chromium.ts:448-468`).
            if let Some(why) = browser_policy::frame_guard(&url, true, &[]) {
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: why.code().to_owned(),
                });
                return 1;
            }
            // Preview tabs never auto-spawn pop-ups (even with user gesture); user-gesture http(s)
            // links within the URL size cap surface as a blocked-popup notice, while non-gesture
            // or oversized attempts emit `Refused`.
            if self.is_preview {
                if user_gesture != 0
                    && url.len() <= MAX_POPUP_URL_BYTES
                    && browser_policy::destination_origin(&url).is_some()
                {
                    let _ = self.out_tx.send(EngineMsg::PopupBlocked { tab_id: self.tab_id, url });
                } else {
                    let _ = self.out_tx.send(EngineMsg::Refused {
                        tab_id: self.tab_id,
                        reason: browser_policy::Refusal::Web.code().to_owned(),
                    });
                }
                return 1;
            }
            // A gesture opens one pop-up; a page that opens more from the same click gets the
            // "Pop-up blocked" notice for the rest.
            if user_gesture != 0 && self.prompts.popup_credit.swap(false, Ordering::AcqRel) {
                let background = *target_disposition.as_ref()
                    == sys::cef_window_open_disposition_t::CEF_WOD_NEW_BACKGROUND_TAB;
                let _ = self.out_tx.send(EngineMsg::PopupOpen {
                    tab_id: self.tab_id,
                    url,
                    background,
                });
            } else {
                let _ = self.out_tx.send(EngineMsg::PopupBlocked {
                    tab_id: self.tab_id,
                    url,
                });
            }
            // Always cancel CEF's native popup window; the app opens a managed tab instead.
            1
        }

        fn on_before_dev_tools_popup(
            &self,
            _browser: Option<&mut Browser>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            use_default_window: Option<&mut ::std::os::raw::c_int>,
        ) {
            if let Some(flag) = use_default_window {
                *flag = 0;
            }
        }
    }
}

wrap_jsdialog_handler! {
    pub struct TabDialogHandler {
        tab_id: u64,
        shared: PromptShared,
        prompts: Arc<TabPrompts>,
        preview: Option<Arc<crate::preview::PreviewGrant>>,
        out_tx: Output,
    }

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress_message: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            use sys::cef_jsdialog_type_t as T;
            let kind = match *dialog_type.as_ref() {
                T::JSDIALOGTYPE_CONFIRM => DialogKind::Confirm,
                T::JSDIALOGTYPE_PROMPT => DialogKind::Prompt,
                _ => DialogKind::Alert,
            };
            let s = |v: Option<&CefString>| v.map(CefString::to_string).unwrap_or_default();
            self.hold(kind, s(origin_url), s(message_text), s(default_prompt_text), callback)
        }

        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            _is_reload: ::std::os::raw::c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0 };
            // Agent-driven tabs skip "Leave site?" on navigation (`#63002`).
            if self.prompts.agent_driven.load(Ordering::Relaxed) {
                callback.cont(1, None);
                return 1;
            }
            self.hold(DialogKind::Leave, String::new(), String::new(), String::new(), Some(callback))
        }

        fn on_reset_dialog_state(&self, _browser: Option<&mut Browser>) {
            self.forget();
        }

        fn on_dialog_closed(&self, _browser: Option<&mut Browser>) {
            self.forget();
        }
    }
}

impl TabDialogHandler {
    fn forget(&self) {
        let had = !std::mem::take(&mut *self.prompts.dialogs.lock().unwrap()).is_empty();
        if had {
            let _ = self.out_tx.send(EngineMsg::DialogsReset { tab_id: self.tab_id });
        }
    }

    fn hold(
        &self,
        kind: DialogKind,
        origin: String,
        message: String,
        default_text: String,
        callback: Option<&mut JsdialogCallback>,
    ) -> ::std::os::raw::c_int {
        let Some(callback) = callback else { return 0 };
        if !self.shared.enabled.load(Ordering::Relaxed) {
            // Suppress scripted dialogs and let `beforeunload` proceed when connected to an older
            // app so CEF never pops an unmanaged native OS dialog box.
            callback.cont(i32::from(kind == DialogKind::Leave), None);
            return 1;
        }
        let origin = sanitize_wire_line(
            &self.preview.as_ref().map_or(origin.clone(), |g| g.sanitize_reported_url(&origin)),
            512,
        );
        let id = self.shared.next_id();
        let dialog = PageDialog {
            id,
            kind,
            origin,
            message: cap_wire_chars(&message, 4096),
            default_text: cap_wire_chars(&default_text, 4096),
        };
        self.prompts.dialogs.lock().unwrap().push((dialog.clone(), callback.clone()));
        let _ = self.out_tx.send(EngineMsg::Dialog { tab_id: self.tab_id, dialog });
        1
    }
}

wrap_permission_handler! {
    pub struct TabPermissionHandler {
        tab_id: u64,
        is_preview: bool,
        context_ready: Arc<AtomicBool>,
        shared: PromptShared,
        prompts: Arc<TabPrompts>,
        out_tx: Output,
    }

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 1 };
            if self.is_preview || !self.context_ready.load(Ordering::Acquire) {
                callback.cancel();
                return 1;
            }
            let audio = sys::cef_media_access_permission_types_t::CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE as u32;
            let video = sys::cef_media_access_permission_types_t::CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE as u32;
            let allowed_mask = audio | video;
            if requested_permissions == 0 || (requested_permissions & !allowed_mask) != 0 {
                callback.cancel();
                return 1;
            }
            let raw_origin = requesting_origin.map(CefString::to_string).unwrap_or_default();
            let top_url = browser
                .as_ref()
                .and_then(|b| b.main_frame())
                .map(|f| CefString::from(&f.url()).to_string())
                .unwrap_or_default();
            let frame_ok = frame
                .as_ref()
                .is_some_and(|f| origin_of(&CefString::from(&f.url()).to_string()) == origin_of(&raw_origin));
            let (Some(req_orig), Some(top_orig)) = (origin_of(&raw_origin), origin_of(&top_url)) else {
                callback.cancel();
                return 1;
            };
            if !frame_ok
                || !self.shared.enabled.load(Ordering::Relaxed)
                || !is_secure_origin(&req_orig)
                || req_orig != top_orig
            {
                callback.cancel();
                return 1;
            }
            // The page's call already passed the media gate's bar: no second bar for the same request.
            if self.prompts.take_media_gate_allow(&req_orig, requested_permissions) {
                callback.cont(requested_permissions);
                return 1;
            }
            let mut kinds = Vec::new();
            if requested_permissions & video != 0 {
                kinds.push(PermissionKind::Camera);
            }
            if requested_permissions & audio != 0 {
                kinds.push(PermissionKind::Microphone);
            }
            let id = self.shared.next_id();
            let prompt = PermissionPrompt {
                id,
                origin: req_orig,
                top_origin: top_orig,
                kinds,
                is_media: true,
            };
            self.prompts.permissions.lock().unwrap().push(HeldPermission::Media {
                prompt: prompt.clone(),
                requested_bits: requested_permissions,
                callback: callback.clone(),
            });
            let _ = self.out_tx.send(EngineMsg::PermissionRequest { tab_id: self.tab_id, request: prompt });
            1
        }

        fn on_show_permission_prompt(
            &self,
            browser: Option<&mut Browser>,
            prompt_id: u64,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 1 };
            let deny = || {
                // `DISMISS` rejects the JS request cleanly without writing a permanent `setting: 2`
                // entry into `Default/Preferences`.
                callback.cont(sys::cef_permission_request_result_t::CEF_PERMISSION_RESULT_DISMISS.into());
                1
            };
            if self.is_preview || !self.context_ready.load(Ordering::Acquire) {
                return deny();
            }
            use sys::cef_permission_request_types_t as P;
            let cam = P::CEF_PERMISSION_TYPE_CAMERA_STREAM as u32;
            let mic = P::CEF_PERMISSION_TYPE_MIC_STREAM as u32;
            let geo = P::CEF_PERMISSION_TYPE_GEOLOCATION as u32;
            let notif = P::CEF_PERMISSION_TYPE_NOTIFICATIONS as u32;
            let clip = P::CEF_PERMISSION_TYPE_CLIPBOARD as u32;
            let known_mask = cam | mic | geo | notif | clip;
            if requested_permissions == 0 || (requested_permissions & !known_mask) != 0 {
                return deny();
            }
            let raw_origin = requesting_origin.map(CefString::to_string).unwrap_or_default();
            let top_url = browser
                .as_ref()
                .and_then(|b| b.main_frame())
                .map(|f| CefString::from(&f.url()).to_string())
                .unwrap_or_default();
            let (Some(req_orig), Some(top_orig)) = (origin_of(&raw_origin), origin_of(&top_url)) else {
                return deny();
            };
            if !self.shared.enabled.load(Ordering::Relaxed)
                || !is_secure_origin(&req_orig)
                || req_orig != top_orig
            {
                return deny();
            }
            let mut kinds = Vec::new();
            if requested_permissions & cam != 0 {
                kinds.push(PermissionKind::Camera);
            }
            if requested_permissions & mic != 0 {
                kinds.push(PermissionKind::Microphone);
            }
            if requested_permissions & geo != 0 {
                kinds.push(PermissionKind::Location);
            }
            if requested_permissions & notif != 0 {
                kinds.push(PermissionKind::Notifications);
            }
            if requested_permissions & clip != 0 {
                kinds.push(PermissionKind::ClipboardRead);
            }
            let id = self.shared.next_id();
            let prompt = PermissionPrompt {
                id,
                origin: req_orig,
                top_origin: top_orig,
                kinds,
                is_media: false,
            };
            self.prompts.permissions.lock().unwrap().push(HeldPermission::Prompt {
                prompt: prompt.clone(),
                cef_prompt_id: prompt_id,
                callback: callback.clone(),
            });
            let _ = self.out_tx.send(EngineMsg::PermissionRequest { tab_id: self.tab_id, request: prompt });
            1
        }

        fn on_dismiss_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            _result: PermissionRequestResult,
        ) {
            let removed_id = {
                let mut list = self.prompts.permissions.lock().unwrap();
                list.iter()
                    .position(|p| matches!(p, HeldPermission::Prompt { cef_prompt_id, .. } if *cef_prompt_id == prompt_id))
                    .map(|idx| list.remove(idx).prompt().id)
            };
            if let Some(id) = removed_id {
                let _ = self.out_tx.send(EngineMsg::PermissionDismissed { tab_id: self.tab_id, id });
            }
        }
    }
}

wrap_dialog_handler! {
    pub struct TabFileDialogHandler {
        tab_id: u64,
        is_preview: bool,
        prompts: Arc<TabPrompts>,
        out_tx: Output,
    }

    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _mode: FileDialogMode,
            _title: Option<&CefString>,
            _default_file_path: Option<&CefString>,
            _accept_filters: Option<&mut CefStringList>,
            _accept_extensions: Option<&mut CefStringList>,
            _accept_descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> ::std::os::raw::c_int {
            if self.is_preview || self.prompts.agent_owns_dialogs() {
                if let Some(cb) = callback {
                    cb.cancel();
                }
                let _ = self.out_tx.send(EngineMsg::FileChooserBlocked { tab_id: self.tab_id });
                return 1;
            }
            0
        }
    }
}
