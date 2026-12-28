use super::*;

impl ExtensionHost {
    pub(super) fn rpc_tabs_update(
        &mut self,
        _sid: &str,
        ext_id: &str,
        _req_id: i64,
        manifest: &ExtensionManifest,
        args: &[Value],
        effects: &mut Vec<ExtEffect>,
    ) -> Result<Value, String> {
        let (tid_opt, change) = if args.len() >= 2 {
            (args[0].as_i64().map(|n| n as i32), args[1].as_object())
        } else {
            (None, args.first().and_then(Value::as_object))
        };
        let target_idx = match tid_opt {
            Some(cid) => self.find_tab_pos_by_ext_cid(ext_id, cid),
            None => self.tabs.iter().position(|t| t.active),
        };
        let Some(idx) = target_idx else {
            return Err("No tab to update.".into());
        };
        if self.tabs[idx].agent_driven {
            return Err("Extensions cannot modify agent-driven tabs.".into());
        }
        if is_extension_scheme(&self.tabs[idx].url) && extension_id_from_url(&self.tabs[idx].url) != Some(ext_id) {
            return Err("Extensions cannot navigate another extension's page.".into());
        }
        let engine_tab_id = self.tabs[idx].engine_tab_id;
        if let Some(ch) = change {
            if let Some(raw_url) = ch.get("url").and_then(Value::as_str) {
                let url = resolve_extension_nav_url(ext_id, raw_url)?;
                // Never upgrade a detached web tab into a `chrome-extension://` document in-place
                // (prevents bypassing per-target `Fetch.enable` and shim attach; extensions open
                // their own pages via `chrome.tabs.create`; `review-rd274.md` Round-2 §1d).
                if is_extension_scheme(&url) && extension_id_from_url(&self.tabs[idx].url) != Some(ext_id) {
                    return Err("Cannot navigate a web tab to an extension page; use chrome.tabs.create.".into());
                }
                effects.push(ExtEffect::NavigateTab { engine_tab_id, url });
            }
            if ch.get("active").and_then(Value::as_bool) == Some(true)
                || ch.get("highlighted").and_then(Value::as_bool) == Some(true)
            {
                effects.push(ExtEffect::FocusTab { engine_tab_id });
            }
            if let Some(muted) = ch.get("muted").and_then(Value::as_bool) {
                self.tabs[idx].muted = muted;
            }
        }
        Ok(self.tab_json(ext_id, &self.tabs[idx], manifest, false))
    }

    pub(super) fn rpc_action(
        &mut self,
        ext_id: &str,
        dir: &Path,
        manifest: &ExtensionManifest,
        name: &str,
        args: &[Value],
        effects: &mut Vec<ExtEffect>,
    ) -> Result<Value, String> {
        match name {
            "action.setTitle" => {
                if !self.allow_action_update(ext_id) {
                    return Ok(Value::Null);
                }
                let title: String = args
                    .first()
                    .and_then(|v| v.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(256)
                    .collect();
                let tid = arg_tab_id(args.first());
                self.actions.entry(ext_id.to_owned()).or_default().apply(tid, |a| a.title = Some(title));
                if let Some(snap) = self.action_snapshot(ext_id) {
                    effects.push(ExtEffect::ActionUpdated(snap));
                }
                Ok(Value::Null)
            }
            "action.getTitle" => {
                let tid = arg_tab_id(args.first());
                let title = self
                    .actions
                    .get(ext_id)
                    .and_then(|s| s.for_tab(tid).title)
                    .or_else(|| manifest.action.as_ref().and_then(|a| a.default_title.clone()))
                    .unwrap_or_else(|| manifest.name.clone());
                Ok(Value::String(title))
            }
            "action.setIcon" => {
                if !self.allow_action_update(ext_id) {
                    return Ok(Value::Null);
                }
                let tid = arg_tab_id(args.first());
                if let Some(url) = args.first().and_then(|d| resolve_action_icon(dir, d)) {
                    self.actions.entry(ext_id.to_owned()).or_default().apply(tid, |a| a.icon = Some(url));
                    if let Some(snap) = self.action_snapshot(ext_id) {
                        effects.push(ExtEffect::ActionUpdated(snap));
                    }
                }
                Ok(Value::Null)
            }
            "action.setPopup" => {
                if !self.allow_action_update(ext_id) {
                    return Ok(Value::Null);
                }
                let popup: String = args
                    .first()
                    .and_then(|v| v.get("popup"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(1024)
                    .collect();
                if !popup.is_empty() && extension_page_url(ext_id, &popup).is_none() {
                    return Err("The popup must be a page of this extension.".into());
                }
                let tid = arg_tab_id(args.first());
                self.actions.entry(ext_id.to_owned()).or_default().apply(tid, |a| a.popup = Some(popup));
                if let Some(snap) = self.action_snapshot(ext_id) {
                    effects.push(ExtEffect::ActionUpdated(snap));
                }
                Ok(Value::Null)
            }
            "action.getPopup" => {
                let tid = arg_tab_id(args.first());
                let rel = self
                    .actions
                    .get(ext_id)
                    .and_then(|s| s.for_tab(tid).popup)
                    .or_else(|| manifest.action.as_ref().and_then(|a| a.default_popup.clone()))
                    .unwrap_or_default();
                Ok(Value::String(extension_page_url(ext_id, &rel).unwrap_or_default()))
            }
            "action.setBadgeText" => {
                if !self.allow_action_update(ext_id) {
                    return Ok(Value::Null);
                }
                let text: String = args
                    .first()
                    .and_then(|v| v.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(32)
                    .collect();
                let tid = arg_tab_id(args.first());
                self.actions.entry(ext_id.to_owned()).or_default().apply(tid, |a| a.badge_text = Some(text));
                if let Some(snap) = self.action_snapshot(ext_id) {
                    effects.push(ExtEffect::ActionUpdated(snap));
                }
                Ok(Value::Null)
            }
            "action.getBadgeText" => {
                let tid = arg_tab_id(args.first());
                Ok(Value::String(self.actions.get(ext_id).and_then(|s| s.for_tab(tid).badge_text).unwrap_or_default()))
            }
            "action.setBadgeBackgroundColor" => {
                if !self.allow_action_update(ext_id) {
                    return Ok(Value::Null);
                }
                if let Some(c) = args.first().and_then(|v| v.get("color")).and_then(parse_badge_color) {
                    let tid = arg_tab_id(args.first());
                    self.actions.entry(ext_id.to_owned()).or_default().apply(tid, |a| a.badge_color = Some(c));
                    if let Some(snap) = self.action_snapshot(ext_id) {
                        effects.push(ExtEffect::ActionUpdated(snap));
                    }
                }
                Ok(Value::Null)
            }
            "action.getBadgeBackgroundColor" => {
                let tid = arg_tab_id(args.first());
                let c = self
                    .actions
                    .get(ext_id)
                    .and_then(|s| s.for_tab(tid).badge_color)
                    .unwrap_or_else(|| "rgba(0, 0, 0, 0)".into());
                Ok(Value::String(c))
            }
            "action.setBadgeTextColor" => {
                if !self.allow_action_update(ext_id) {
                    return Ok(Value::Null);
                }
                if let Some(c) = args.first().and_then(|v| v.get("color")).and_then(parse_badge_color) {
                    let tid = arg_tab_id(args.first());
                    self.actions.entry(ext_id.to_owned()).or_default().apply(tid, |a| a.badge_text_color = Some(c));
                    if let Some(snap) = self.action_snapshot(ext_id) {
                        effects.push(ExtEffect::ActionUpdated(snap));
                    }
                }
                Ok(Value::Null)
            }
            "action.getBadgeTextColor" => {
                let tid = arg_tab_id(args.first());
                let c = self
                    .actions
                    .get(ext_id)
                    .and_then(|s| s.for_tab(tid).badge_text_color)
                    .unwrap_or_else(|| "#ffffff".into());
                Ok(Value::String(c))
            }
            "action.enable" => {
                if !self.allow_action_update(ext_id) {
                    return Ok(Value::Null);
                }
                let tid = args.first().and_then(Value::as_i64).map(|n| n as i32);
                self.actions.entry(ext_id.to_owned()).or_default().apply(tid, |a| a.enabled = Some(true));
                if let Some(snap) = self.action_snapshot(ext_id) {
                    effects.push(ExtEffect::ActionUpdated(snap));
                }
                Ok(Value::Null)
            }
            "action.disable" => {
                if !self.allow_action_update(ext_id) {
                    return Ok(Value::Null);
                }
                let tid = args.first().and_then(Value::as_i64).map(|n| n as i32);
                self.actions.entry(ext_id.to_owned()).or_default().apply(tid, |a| a.enabled = Some(false));
                if let Some(snap) = self.action_snapshot(ext_id) {
                    effects.push(ExtEffect::ActionUpdated(snap));
                }
                Ok(Value::Null)
            }
            "action.isEnabled" => {
                let tid = args.first().and_then(Value::as_i64).map(|n| n as i32);
                Ok(Value::Bool(self.actions.get(ext_id).and_then(|s| s.for_tab(tid).enabled).unwrap_or(true)))
            }
            "action.getUserSettings" => Ok(json!({ "isOnToolbar": true })),
            "action.openPopup" => Err("A popup opens only when the user clicks the extension.".into()),
            _ => Err(format!("chrome.{name} is not available in this browser.")),
        }
    }

    pub(in crate::extensions) fn answer_tabs_query(
        &self,
        ext_id: &str,
        manifest: &ExtensionManifest,
        query: Option<&serde_json::Map<String, Value>>,
    ) -> Vec<Value> {
        let active_q = query.and_then(|q| q.get("active")).and_then(Value::as_bool);
        let highlighted_q = query.and_then(|q| q.get("highlighted")).and_then(Value::as_bool);
        let cur_win_q = query.and_then(|q| q.get("currentWindow")).and_then(Value::as_bool);
        let last_win_q = query.and_then(|q| q.get("lastFocusedWindow")).and_then(Value::as_bool);
        let win_id_q = query.and_then(|q| q.get("windowId")).and_then(Value::as_i64).map(|n| n as i32);
        let index_q = query.and_then(|q| q.get("index")).and_then(Value::as_u64);
        let title_q = query.and_then(|q| q.get("title")).and_then(Value::as_str);
        let status_q = query.and_then(|q| q.get("status")).and_then(Value::as_str);
        let discarded_q = query.and_then(|q| q.get("discarded")).and_then(Value::as_bool);
        let frozen_q = query.and_then(|q| q.get("frozen")).and_then(Value::as_bool);
        let url_patterns: Vec<String> = match query.and_then(|q| q.get("url")) {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(arr)) => arr.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            _ => Vec::new(),
        };

        let mut out = Vec::new();
        for (idx, tab) in self.visible_tabs().enumerate() {
            let revealed = manifest.reveals_tab(&tab.url);
            if !revealed && (!url_patterns.is_empty() || title_q.is_some()) {
                continue;
            }
            if active_q.is_some_and(|a| a != tab.active) || highlighted_q.is_some_and(|h| h != tab.active) {
                continue;
            }
            if cur_win_q == Some(false) || last_win_q == Some(false) {
                continue;
            }
            if let Some(wid) = win_id_q
                && wid != WINDOW_ID
                && wid != WINDOW_ID_CURRENT
            {
                continue;
            }
            if index_q.is_some_and(|i| i as usize != idx) {
                continue;
            }
            if !url_patterns.is_empty() && !matches_host(&url_patterns, &tab.url) {
                continue;
            }
            if let Some(tp) = title_q
                && !glob_match(tp, &tab.title)
            {
                continue;
            }
            let status = if tab.loading { "loading" } else { "complete" };
            if status_q.is_some_and(|s| s != status) {
                continue;
            }
            if discarded_q.is_some_and(|d| d != tab.lifecycle.is_discarded())
                || frozen_q.is_some_and(|f| f != tab.lifecycle.is_frozen())
            {
                continue;
            }
            out.push(self.tab_json(ext_id, tab, manifest, false));
        }
        out
    }

    pub(in crate::extensions) fn tab_json(
        &self,
        ext_id: &str,
        tab: &ExtTab,
        manifest: &ExtensionManifest,
        force_reveal: bool,
    ) -> Value {
        let idx = self.visible_tabs().position(|t| t.engine_tab_id == tab.engine_tab_id).unwrap_or(0);
        let id = self.ext_chromium_tab_id(ext_id, tab.engine_tab_id).unwrap_or(tab.engine_tab_id as i32);
        let status = if tab.loading { "loading" } else { "complete" };
        let mut obj = json!({
            "id": id,
            "index": idx,
            "windowId": WINDOW_ID,
            "active": tab.active,
            "highlighted": tab.active,
            "selected": tab.active,
            "pinned": false,
            "incognito": false,
            "discarded": tab.lifecycle.is_discarded(),
            "autoDiscardable": true,
            "frozen": tab.lifecycle.is_frozen(),
            "groupId": -1,
            "status": status,
            "audible": tab.audible,
            "mutedInfo": { "muted": tab.muted },
            "width": tab.width,
            "height": tab.height,
        });
        let revealed = !is_private_url(&tab.url) && (force_reveal || manifest.reveals_tab(&tab.url));
        if revealed && let Some(m) = obj.as_object_mut() {
            m.insert("url".into(), Value::String(tab.url.clone()));
            m.insert("title".into(), Value::String(tab.title.clone()));
        }
        obj
    }

    pub(in crate::extensions) fn window_json(
        &self,
        ext_id: &str,
        manifest: &ExtensionManifest,
        populate: bool,
    ) -> Value {
        let mut obj = json!({
            "id": WINDOW_ID,
            "focused": self.window_focused,
            "top": 0,
            "left": 0,
            "width": self.window_width,
            "height": self.window_height,
            "incognito": false,
            "type": "normal",
            "state": "normal",
            "alwaysOnTop": false,
        });
        if populate && let Some(m) = obj.as_object_mut() {
            let tabs: Vec<Value> = self.visible_tabs().map(|t| self.tab_json(ext_id, t, manifest, false)).collect();
            m.insert("tabs".into(), Value::Array(tabs));
        }
        obj
    }
}
