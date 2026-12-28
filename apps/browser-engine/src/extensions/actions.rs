use super::*;

impl ExtensionHost {
    pub fn list_actions(&self) -> Vec<ExtensionActionSnapshot> {
        self.extensions.keys().filter_map(|id| self.action_snapshot(id)).collect()
    }

    pub fn has_clipboard_write(&self, ext_id: &str) -> bool {
        self.extensions.get(ext_id).is_some_and(|e| e.manifest.has_permission("clipboardWrite"))
    }

    pub fn clipboard_write_ext_ids(&self) -> std::collections::HashSet<String> {
        self.extensions
            .iter()
            .filter(|(_, e)| e.manifest.has_permission("clipboardWrite"))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn registered_ext_ids(&self) -> std::collections::HashSet<String> {
        self.extensions.keys().cloned().collect()
    }

    pub fn action_snapshot(&self, ext_id: &str) -> Option<ExtensionActionSnapshot> {
        let ext = self.extensions.get(ext_id)?;
        let active_tid = self.active_chromium_tab_id_for(ext_id);
        let vals = self.actions.get(ext_id).map(|s| s.for_tab(active_tid)).unwrap_or_default();
        let def_title = ext
            .manifest
            .action
            .as_ref()
            .and_then(|a| a.default_title.clone())
            .unwrap_or_else(|| ext.manifest.name.clone());
        let def_popup = ext.manifest.action.as_ref().and_then(|a| a.default_popup.clone());
        let popup = vals.popup.or(def_popup).as_deref().and_then(|f| extension_page_url(ext_id, f));
        let options = ext.manifest.options_page.as_deref().and_then(|f| extension_page_url(ext_id, f));
        Some(ExtensionActionSnapshot {
            ext_id: ext_id.to_owned(),
            name: ext.manifest.name.clone(),
            version: ext.manifest.version.clone(),
            title: extension_label(vals.title.as_deref().unwrap_or(&def_title)),
            popup,
            options,
            icon: vals.icon.or_else(|| ext.manifest.icon_data_url.clone()),
            badge_text: extension_label(vals.badge_text.as_deref().unwrap_or("")),
            badge_color: vals.badge_color,
            badge_text_color: vals.badge_text_color,
            enabled: vals.enabled.unwrap_or(true),
        })
    }

    pub fn click_extension(&mut self, ext_id: &str) -> Vec<ExtEffect> {
        if self.is_uninstalling(ext_id) {
            return Vec::new();
        }
        let Some(ext_entry) = self.extensions.get(ext_id) else {
            return Vec::new();
        };
        if !ext_entry.loaded {
            if !self.queued_clicks.iter().any(|id| id == ext_id) {
                self.queued_clicks.push(ext_id.to_owned());
            }
            return Vec::new();
        }
        // As official's `click`: the tab the click is about counts as activated before the popup
        // opens or the extension hears the click.
        self.announce_active_tab_for(ext_id);
        let Some(snap) = self.action_snapshot(ext_id) else {
            return Vec::new();
        };
        if !snap.enabled {
            return Vec::new();
        }
        if let Some(popup_url) = snap.popup {
            return vec![ExtEffect::OpenPopup { ext_id: ext_id.to_owned(), url: popup_url }];
        }
        let active_tab =
            self.tabs.iter().find(|t| t.active).or_else(|| self.tabs.iter().rev().find(|t| !t.agent_driven));
        if let Some(tab) = active_tab.filter(|t| !t.agent_driven).cloned()
            && !is_private_url(&tab.url)
            && let Some(ext) = self.extensions.get(ext_id).cloned()
        {
            // Reveal active tab URL/title on toolbar click ONLY if the extension has `activeTab`
            // (and never reveal another extension's `chrome-extension://` page; `review-rd274.md` §6).
            let reveal_via_active_tab = ext.manifest.has_permission("activeTab") && !is_extension_scheme(&tab.url);
            let info = self.tab_json(ext_id, &tab, &ext.manifest, reveal_via_active_tab);
            if let Some(wake) = self.emit_or_wake_event("action.onClicked", vec![info], ext_id) {
                return vec![wake];
            }
        }
        Vec::new()
    }
}
