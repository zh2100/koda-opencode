use super::*;

impl ExtensionHost {
    pub fn expect_web_tab(&mut self) {
        self.expected_targets.push_back(ExpectedTarget::WebTab);
    }

    pub fn expect_isolated_tab(&mut self) {
        self.expected_targets.push_back(ExpectedTarget::IsolatedTab);
    }

    pub fn expect_popup(&mut self, ext_id: &str) {
        self.expected_targets.push_back(ExpectedTarget::Popup { ext_id: ext_id.to_owned() });
    }

    pub fn expect_extension_page(&mut self, ext_id: &str) {
        self.expected_targets.push_back(ExpectedTarget::ExtensionPage { ext_id: ext_id.to_owned() });
    }

    /// Pops the last pushed expected target if `cef::browser_host_create_browser_sync` returned
    /// `None` or `browser.host()` failed, keeping the target queue synchronized.
    pub fn cancel_expected_target(&mut self) {
        let _ = self.expected_targets.pop_back();
    }

    pub fn set_tab_agent_driven(&mut self, engine_tab_id: u64, agent_driven: bool) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.engine_tab_id == engine_tab_id) else {
            return;
        };
        let was = tab.agent_driven;
        tab.agent_driven = agent_driven;
        if !was && agent_driven {
            let removed: Vec<(String, i32)> = self
                .ext_tab_ids
                .iter_mut()
                .filter_map(|(ext_id, map)| map.remove(&engine_tab_id).map(|cid| (ext_id.clone(), cid)))
                .collect();
            let closing = self.visible_tabs().next().is_none();
            for (ext_id, cid) in removed {
                self.emit_event(
                    "tabs.onRemoved",
                    vec![json!(cid), json!({ "windowId": WINDOW_ID, "isWindowClosing": closing })],
                    Some(&ext_id),
                );
            }
            self.maybe_emit_window_removed();
        }
    }

    pub fn on_tab_opened(
        &mut self,
        engine_tab_id: u64,
        url: &str,
        width: i32,
        height: i32,
        active: bool,
        agent_driven: bool,
    ) -> Vec<ExtEffect> {
        let visible_active = active && !agent_driven;
        if visible_active {
            for t in &mut self.tabs {
                t.active = false;
            }
        }
        let woke_tab = if let Some(existing) = self.tabs.iter_mut().find(|t| t.engine_tab_id == engine_tab_id) {
            let was_discarded = existing.lifecycle.is_discarded();
            existing.url = url.to_owned();
            existing.loading = true;
            existing.active = visible_active;
            existing.agent_driven = agent_driven;
            existing.width = width;
            existing.height = height;
            existing.audible = false;
            existing.lifecycle = ExtTabLifecycle::Live;
            was_discarded.then(|| existing.clone())
        } else {
            self.tabs.push(ExtTab {
                engine_tab_id,
                url: url.to_owned(),
                title: String::new(),
                loading: true,
                active: visible_active,
                agent_driven,
                width,
                height,
                muted: false,
                audible: false,
                lifecycle: ExtTabLifecycle::Live,
            });
            None
        };
        if let Some(tab) = woke_tab {
            if !tab.agent_driven {
                self.emit_tab_updated(&tab, json!({ "discarded": false }), false);
            }
            // Clear stale Chromium tab ID now that a new browser was spawned so probing binds the fresh ID.
            for map in self.ext_tab_ids.values_mut() {
                map.remove(&engine_tab_id);
            }
        }
        if !agent_driven {
            if !self.window_created {
                if width > 0 && height > 0 {
                    self.window_width = width;
                    self.window_height = height;
                }
                self.window_created = true;
                if active {
                    self.window_focused = true;
                }
                self.emit_window_event("windows.onCreated");
                if active {
                    self.emit_event("windows.onFocusChanged", vec![json!(WINDOW_ID)], None);
                }
            } else if active {
                self.emit_window_focus(true);
            }
        }
        let effects = self.maybe_start_seed_probe();
        self.trigger_tab_id_probes_all();
        effects
    }

    pub fn on_tab_closed(&mut self, engine_tab_id: u64) {
        self.web_nav.remove_tab(engine_tab_id);
        if let Some(pos) = self.tabs.iter().position(|t| t.engine_tab_id == engine_tab_id) {
            let tab = self.tabs.remove(pos);
            let removed: Vec<(String, i32)> = self
                .ext_tab_ids
                .iter_mut()
                .filter_map(|(ext_id, map)| map.remove(&engine_tab_id).map(|cid| (ext_id.clone(), cid)))
                .collect();
            if !tab.agent_driven {
                let closing = self.visible_tabs().next().is_none();
                for (ext_id, cid) in removed {
                    self.emit_event(
                        "tabs.onRemoved",
                        vec![json!(cid), json!({ "windowId": WINDOW_ID, "isWindowClosing": closing })],
                        Some(&ext_id),
                    );
                }
                self.maybe_emit_window_removed();
            }
        }
    }

    pub fn on_tab_focused(&mut self, engine_tab_id: u64) {
        let mut newly_active_visible = false;
        let mut has_visible = false;
        for t in &mut self.tabs {
            let is_this = t.engine_tab_id == engine_tab_id;
            if is_this && !t.active && !t.agent_driven {
                newly_active_visible = true;
            }
            if is_this && !t.agent_driven {
                has_visible = true;
            }
            t.active = is_this;
        }
        if has_visible && self.window_created {
            self.emit_window_focus(true);
        }
        if newly_active_visible {
            let pairs: Vec<(String, i32)> = self
                .ext_tab_ids
                .iter()
                .filter_map(|(ext_id, map)| map.get(&engine_tab_id).copied().map(|cid| (ext_id.clone(), cid)))
                .collect();
            for (ext_id, cid) in pairs {
                self.broadcast_active_tab_for(&ext_id, cid);
            }
        }
        if has_visible {
            self.announce_active_tab_all();
        }
    }

    /// Tells `ext_id` which visible tab is the active one, once per activation, through
    /// `tabs.onActivated`: official does when a pane tab takes focus and when the user picks the
    /// extension in the toolbar menu (`extension-api/tabs.ts` `activate`), the first tab included.
    /// A tab's Chromium id is known here only after a probe bound it, and the extension may start
    /// listening after that, so the announcement waits for both instead of being dropped: an
    /// extension that tracks the selected tab from this event (PayPal Honey) otherwise never learns
    /// it and its popup stays blank.
    pub(crate) fn announce_active_tab_for(&mut self, ext_id: &str) {
        let Some(cid) = self.active_chromium_tab_id_for(ext_id) else {
            return;
        };
        if self.announced_active.get(ext_id) == Some(&cid) {
            return;
        }
        let listening = self
            .subscribers
            .get("tabs.onActivated")
            .and_then(|by_ext| by_ext.get(ext_id))
            .is_some_and(|sids| !sids.is_empty());
        if !listening {
            return;
        }
        self.announced_active.insert(ext_id.to_owned(), cid);
        self.emit_event("tabs.onActivated", vec![json!({ "tabId": cid, "windowId": WINDOW_ID })], Some(ext_id));
    }

    pub(super) fn announce_active_tab_all(&mut self) {
        let ext_ids: Vec<String> = self.ext_tab_ids.keys().cloned().collect();
        for ext_id in ext_ids {
            self.announce_active_tab_for(&ext_id);
        }
    }

    pub fn on_window_blurred(&mut self) {
        if self.window_created {
            self.emit_window_focus(false);
        }
    }

    pub fn on_tab_resized(&mut self, engine_tab_id: u64, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.engine_tab_id == engine_tab_id) else {
            return;
        };
        tab.width = width;
        tab.height = height;
        if tab.active && !tab.agent_driven && (self.window_width != width || self.window_height != height) {
            self.window_width = width;
            self.window_height = height;
            if self.window_created {
                self.emit_window_event("windows.onBoundsChanged");
            }
        }
    }

    fn maybe_emit_window_removed(&mut self) {
        if self.window_created && self.visible_tabs().next().is_none() {
            self.emit_window_focus(false);
            self.window_created = false;
            self.emit_event("windows.onRemoved", vec![json!(WINDOW_ID)], None);
        }
    }

    fn emit_window_focus(&mut self, focused: bool) {
        if self.window_focused == focused {
            return;
        }
        self.window_focused = focused;
        let id = if focused { WINDOW_ID } else { WINDOW_ID_NONE };
        self.emit_event("windows.onFocusChanged", vec![json!(id)], None);
    }

    fn emit_window_event(&mut self, event: &str) {
        let subscribed: Vec<(String, ExtensionManifest)> = self
            .subscribers
            .get(event)
            .map(|by_ext| {
                by_ext
                    .keys()
                    .filter_map(|eid| self.extensions.get(eid).map(|e| (eid.clone(), e.manifest.clone())))
                    .collect()
            })
            .unwrap_or_default();
        for (ext_id, manifest) in subscribed {
            let win = self.window_json(&ext_id, &manifest, false);
            self.emit_event(event, vec![win], Some(&ext_id));
        }
    }

    pub fn on_tab_url_changed(&mut self, engine_tab_id: u64, url: &str) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.engine_tab_id == engine_tab_id) else {
            return;
        };
        if tab.url == url {
            return;
        }
        tab.url = url.to_owned();
        if tab.agent_driven {
            return;
        }
        let tab_clone = tab.clone();
        if !is_private_url(url) {
            self.emit_tab_updated(&tab_clone, json!({ "url": url }), true);
        }
    }

    pub fn on_tab_title_changed(&mut self, engine_tab_id: u64, title: &str) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.engine_tab_id == engine_tab_id) else {
            return;
        };
        if tab.title == title {
            return;
        }
        tab.title = title.to_owned();
        if tab.agent_driven {
            return;
        }
        let tab_clone = tab.clone();
        if !is_private_url(&tab_clone.url) {
            self.emit_tab_updated(&tab_clone, json!({ "title": title }), true);
        }
    }

    pub fn on_tab_loading_changed(&mut self, engine_tab_id: u64, loading: bool) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.engine_tab_id == engine_tab_id) else {
            return;
        };
        if tab.loading == loading {
            return;
        }
        tab.loading = loading;
        if tab.agent_driven {
            return;
        }
        let tab_clone = tab.clone();
        let status = if loading { "loading" } else { "complete" };
        self.emit_tab_updated(&tab_clone, json!({ "status": status }), false);
    }

    /// Processes a CEF frame navigation signal and emits full `chrome.webNavigation` events
    /// (main frame + subframes) to subscribed extensions (`web-navigation.ts:28-126`).
    pub fn on_web_navigation(&mut self, sig: web_nav::WebNavSignal) {
        let tab_id = sig.tab_id;
        let Some(tab) = self.tabs.iter().find(|t| t.engine_tab_id == tab_id && !t.agent_driven) else {
            return;
        };
        let tab_url = tab.url.clone();
        let events = self.web_nav.ingest(&tab_url, sig, now_ms());
        if events.is_empty() {
            return;
        }
        let pairs: Vec<(String, i32)> = self
            .ext_tab_ids
            .iter()
            .filter_map(|(ext_id, map)| map.get(&tab_id).copied().map(|cid| (ext_id.clone(), cid)))
            .collect();
        for (ev_name, base_details) in events {
            for (ext_id, cid) in &pairs {
                let mut details = base_details.clone();
                if let Some(obj) = details.as_object_mut() {
                    obj.insert("tabId".into(), json!(cid));
                }
                self.emit_event(ev_name, vec![details], Some(ext_id));
            }
        }
    }

    pub fn finish_tab_create(&mut self, sid: &str, req_id: i64, ext_id: &str, engine_tab_id: u64) {
        if let (Some(ext), Some(tab)) = (
            self.extensions.get(ext_id),
            self.tabs.iter().find(|t| t.engine_tab_id == engine_tab_id && !t.agent_driven),
        ) {
            let val = self.tab_json(ext_id, tab, &ext.manifest, false);
            self.reply_ok(sid, req_id, val);
        } else {
            self.reply_ok(sid, req_id, Value::Null);
        }
    }

    pub fn fail_tab_create(&mut self, sid: &str, req_id: i64, error: &str) {
        self.reply_err(sid, req_id, error);
    }

    pub(crate) fn emit_tab_updated(&mut self, tab: &ExtTab, change: Value, needs_access: bool) {
        if tab.agent_driven {
            return;
        }
        let exts: Vec<(String, ExtensionManifest, i32)> = self
            .extensions
            .iter()
            .filter_map(|(id, e)| {
                let cid = self.ext_chromium_tab_id(id, tab.engine_tab_id)?;
                Some((id.clone(), e.manifest.clone(), cid))
            })
            .collect();
        for (ext_id, manifest, cid) in exts {
            if needs_access && !manifest.reveals_tab(&tab.url) {
                continue;
            }
            let info = self.tab_json(&ext_id, tab, &manifest, false);
            self.emit_event("tabs.onUpdated", vec![json!(cid), change.clone(), info], Some(&ext_id));
        }
    }

    pub(crate) fn is_uninstalling(&self, ext_id: &str) -> bool {
        self.pending_uninstall_upgrade.values().any(|id| id == ext_id)
            || self.pending_uninstall_cmd.values().any(|id| id == ext_id)
    }
}
