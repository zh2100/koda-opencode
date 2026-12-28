use super::*;

impl ExtensionHost {
    pub fn is_loaded_extension(&self, ext_id: &str) -> bool {
        self.extensions.get(ext_id).is_some_and(|e| e.loaded) && !self.is_uninstalling(ext_id)
    }

    pub(super) fn emit_event(&mut self, event: &str, args: Vec<Value>, only_ext: Option<&str>) {
        let Some(by_ext) = self.subscribers.get(event) else {
            return;
        };
        let targets: Vec<String> = by_ext
            .iter()
            .filter(|(eid, _)| only_ext.is_none_or(|wanted| wanted == eid.as_str()))
            .flat_map(|(_, sids)| sids.iter().cloned())
            .collect();
        let msg = json!({ "kind": "event", "name": event, "args": args });
        for sid in targets {
            self.push_to_session(&sid, &msg);
        }
    }

    /// Delivers a user-initiated event to `ext_id` immediately when a live subscriber exists, or
    /// queues it (bounded to 16 entries / 64 KiB / 10 s TTL) ONLY if `ext_id` is currently loaded
    /// AND its service worker is known to listen for `event`, returning `WakeExtensionWorker`.
    pub(super) fn emit_or_wake_event(&mut self, event: &str, args: Vec<Value>, ext_id: &str) -> Option<ExtEffect> {
        if !self.is_loaded_extension(ext_id) {
            return None;
        }
        let has_live =
            self.subscribers.get(event).and_then(|by_ext| by_ext.get(ext_id)).is_some_and(|sids| !sids.is_empty());
        if has_live {
            self.emit_event(event, args, Some(ext_id));
            return None;
        }
        if self.sw_wake.enqueue_if_listening(ext_id, event, args) {
            self.metrics.sw_wakes += 1;
            Some(ExtEffect::WakeExtensionWorker { ext_id: ext_id.to_owned() })
        } else {
            None
        }
    }

    pub(crate) fn broadcast_active_tab_for(&mut self, ext_id: &str, cid: i32) {
        let sids: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| {
                s.ext_id == ext_id
                    && s.shimmed
                    && !matches!(s.kind, SessionKind::SeedProbe | SessionKind::FileGuardOnly)
            })
            .map(|(sid, _)| sid.clone())
            .collect();
        let msg = json!({ "kind": "active_tab", "tabId": cid });
        for sid in sids {
            self.push_to_session(&sid, &msg);
        }
    }

    pub(crate) fn reply_ok(&mut self, sid: &str, req_id: i64, value: Value) {
        self.push_to_session(sid, &json!({ "kind": "reply", "reqId": req_id, "ok": true, "value": value }));
    }

    pub(crate) fn reply_err(&mut self, sid: &str, req_id: i64, error: &str) {
        self.push_to_session(sid, &json!({ "kind": "reply", "reqId": req_id, "ok": false, "error": error }));
    }

    pub(crate) fn push_to_session(&mut self, sid: &str, msg: &Value) {
        let expr = format!("globalThis.__ocExtRecv?.({msg})");
        let id = self.alloc_id();
        self.pipe.send_rpc(&json!({
            "id": id,
            "sessionId": sid,
            "method": "Runtime.evaluate",
            "params": { "expression": expr }
        }));
    }

    pub(crate) fn visible_tabs(&self) -> impl Iterator<Item = &ExtTab> {
        self.tabs.iter().filter(|t| !t.agent_driven)
    }

    pub(crate) fn ext_chromium_tab_id(&self, ext_id: &str, engine_tab_id: u64) -> Option<i32> {
        self.ext_tab_ids.get(ext_id)?.get(&engine_tab_id).copied()
    }

    pub(crate) fn find_visible_tab_by_ext_cid(&self, ext_id: &str, cid: i32) -> Option<&ExtTab> {
        let map = self.ext_tab_ids.get(ext_id)?;
        let (&engine_tab_id, _) = map.iter().find(|&(_, &v)| v == cid)?;
        self.tabs.iter().find(|t| t.engine_tab_id == engine_tab_id && !t.agent_driven)
    }

    pub(crate) fn find_tab_pos_by_ext_cid(&self, ext_id: &str, cid: i32) -> Option<usize> {
        let map = self.ext_tab_ids.get(ext_id)?;
        let (&engine_tab_id, _) = map.iter().find(|&(_, &v)| v == cid)?;
        self.tabs.iter().position(|t| t.engine_tab_id == engine_tab_id)
    }

    pub(crate) fn active_chromium_tab_id_for(&self, ext_id: &str) -> Option<i32> {
        let tab = self.tabs.iter().find(|t| t.active && !t.agent_driven)?;
        self.ext_chromium_tab_id(ext_id, tab.engine_tab_id)
    }

    pub(crate) fn has_unbound_visible_tab_for(&self, ext_id: &str) -> bool {
        let map = self.ext_tab_ids.get(ext_id);
        self.visible_tabs()
            .filter(|t| !t.lifecycle.is_discarded())
            .any(|t| map.is_none_or(|m| !m.contains_key(&t.engine_tab_id)))
    }

    pub(crate) fn register_extension(
        &mut self,
        id: String,
        dir: PathBuf,
        staged_dir: Option<PathBuf>,
        sha256: String,
        manifest: ExtensionManifest,
        is_unpacked: bool,
        loaded: bool,
    ) {
        self.context_menus.lock().unwrap().configure_extension(
            &id,
            &manifest.name,
            &manifest.version,
            manifest.has_permission("contextMenus"),
        );
        self.sw_wake.configure_extension(&id, &manifest.version);
        if let Some(prev) = self
            .extensions
            .insert(id, LoadedExt { dir, staged_dir, sha256, manifest, is_unpacked, loaded, boot_count: 0 })
            && let Some(old_staged) = prev.staged_dir
        {
            integrity::cleanup_staged_dir(&old_staged);
        }
    }

    pub fn context_menu_catalog(&self) -> Arc<std::sync::Mutex<context_menus::ExtensionContextMenuCatalog>> {
        self.context_menus.clone()
    }

    /// Dispatches a user click on a page context-menu extension item (`context-menus.ts:206-233`).
    pub fn on_context_menu_clicked(
        &mut self,
        engine_tab_id: u64,
        ext_id: &str,
        item_id: &str,
        target: &context_menus::MenuTarget,
    ) -> Vec<ExtEffect> {
        if !self.is_loaded_extension(ext_id) {
            return Vec::new();
        }
        let Some(ext) = self.extensions.get(ext_id).cloned() else {
            return Vec::new();
        };
        if !ext.manifest.has_permission("contextMenus") {
            return Vec::new();
        }
        let Some(tab) = self.tabs.iter().find(|t| t.engine_tab_id == engine_tab_id && !t.agent_driven).cloned() else {
            return Vec::new();
        };
        if is_private_url(&tab.url) || is_extension_scheme(&tab.url) || target.has_private_url() {
            return Vec::new();
        }
        let Some(info) = self.context_menus.lock().unwrap().choose_and_build_click_info(ext_id, item_id, target) else {
            return Vec::new();
        };
        let reveal_via_active_tab =
            ext.manifest.has_permission("activeTab") && target.page_url == tab.url && !is_extension_scheme(&tab.url);
        let tab_info = self.tab_json(ext_id, &tab, &ext.manifest, reveal_via_active_tab);
        self.emit_or_wake_event("contextMenus.onClicked", vec![info, tab_info], ext_id).into_iter().collect()
    }

    pub(crate) fn allow_open_tab(&mut self, ext_id: &str) -> bool {
        self.open_tab_rates.entry(ext_id.to_owned()).or_default().allow(Instant::now(), Duration::from_secs(10), 8)
    }

    pub(crate) fn allow_action_update(&mut self, ext_id: &str) -> bool {
        self.action_rates.entry(ext_id.to_owned()).or_default().allow(Instant::now(), Duration::from_secs(1), 30)
    }

    pub(crate) fn allow_popup_resize(&mut self, ext_id: &str) -> bool {
        self.popup_resize_rates.entry(ext_id.to_owned()).or_default().allow(Instant::now(), Duration::from_secs(1), 30)
    }

    pub(crate) fn allow_notification(&mut self, ext_id: &str) -> bool {
        self.notification_rates.entry(ext_id.to_owned()).or_default().allow(Instant::now(), Duration::from_secs(10), 10)
    }

    pub fn set_notifications_enabled(&mut self, enabled: bool) {
        self.notifications_enabled = enabled;
    }

    /// Drops extension `ext_id`'s notifications, for the app to take its toasts down.
    pub(crate) fn forget_notifications(&mut self, ext_id: &str) -> Vec<ExtEffect> {
        self.notifications
            .remove(ext_id)
            .unwrap_or_default()
            .into_iter()
            .map(|notif_id| ExtEffect::NotificationClear { ext_id: ext_id.to_owned(), notif_id })
            .collect()
    }

    /// Delivers a desktop OS notification click or dismissal back to the owning extension
    /// (`extension-api/notifications.ts:43-48`).
    pub fn on_notification_event(
        &mut self,
        ext_id: &str,
        notif_id: &str,
        clicked: bool,
        by_user: bool,
    ) -> Vec<ExtEffect> {
        if !self.is_loaded_extension(ext_id) {
            return Vec::new();
        }
        let Some(ext) = self.extensions.get(ext_id) else {
            return Vec::new();
        };
        if !ext.manifest.has_permission("notifications") {
            return Vec::new();
        }
        let existed = self.notifications.get_mut(ext_id).is_some_and(|list| {
            let before = list.len();
            list.retain(|id| id != notif_id);
            list.len() != before
        });
        let mut wake = None;
        if clicked {
            wake = self.emit_or_wake_event("notifications.onClicked", vec![json!(notif_id)], ext_id);
        }
        if existed || clicked {
            let w2 = self.emit_or_wake_event("notifications.onClosed", vec![json!(notif_id), json!(by_user)], ext_id);
            if wake.is_none() {
                wake = w2;
            }
        }
        wake.into_iter().collect()
    }

    pub(crate) fn alloc_id(&mut self) -> i64 {
        let id = self.next_cdp_id;
        self.next_cdp_id += 1;
        id
    }

    pub(crate) fn send_cdp(&mut self, method: &str, params: Value, session_id: Option<&str>) -> i64 {
        let id = self.alloc_id();
        let mut payload = json!({ "id": id, "method": method, "params": params });
        if let Some(sid) = session_id {
            payload["sessionId"] = Value::String(sid.to_owned());
        }
        self.pipe.send(&payload);
        id
    }
}
