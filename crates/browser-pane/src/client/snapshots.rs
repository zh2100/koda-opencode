use super::*;

impl BrowserHost {
    pub(crate) fn upsert_tab(&mut self, snap: TabSnapshot) -> bool {
        if !snap.loading && (snap.url.starts_with("http") || snap.url.starts_with("file:")) {
            rune::marks::mark("browser.page.loaded");
        }
        self.next_tab_id = self.next_tab_id.max(snap.tab_id + 1);
        let want_zoom = self.site_zoom.get(&snap.url);
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == snap.tab_id) {
            // Ignore late in-flight engine snapshots after a tab has been hibernated so it never
            // resurrects into a zombie with `has_engine_tab == true`.
            if t.residency.is_hibernated() && !t.has_engine_tab {
                return false;
            }
            // While an `http(s)` navigation is held behind startup DNR filter readiness, the
            // engine paints an initial `about:blank` shell; keep the tab showing its target URL
            // and spinner so the address bar never flickers.
            if self.extensions.filter_gate.is_holding(snap.tab_id) && snap.url == "about:blank" {
                return false;
            }
            let blank_after_inherited = snap.url.eq_ignore_ascii_case("about:blank")
                && matches!(
                    t.prompts.blocked_guard_notice,
                    Some(crate::prompts::BlockedGuardReason::InheritedPermission { .. })
                );
            let url_changed = t.url != snap.url;
            let new_site = site_of(&snap.url).is_some() && site_of(&t.url) != site_of(&snap.url);
            let clear_refusal =
                !blank_after_inherited && (url_changed || snap.load_error.is_some()) && t.refusal.is_some();
            t.prompts.on_snapshot_document(snap.document);
            let preserved_notice =
                blank_after_inherited.then(|| (t.prompts.blocked_guard_notice.clone(), t.prompts.blocked_guard_input));
            let (cancel_perms, cancel_auth) = if url_changed {
                t.prompts.on_document_committed(&t.url, &snap.url, snap.document == 0)
            } else {
                (Vec::new(), Vec::new())
            };
            if let Some((Some(notice), guard)) = preserved_notice {
                t.prompts.blocked_guard_notice = Some(notice);
                t.prompts.blocked_guard_input = guard;
            }
            let (last_eng_fav, url_favs) = self.tab_favicons.entry(snap.tab_id).or_default();
            let engine_fav_changed = *last_eng_fav != snap.favicon;
            *last_eng_fav = snap.favicon.clone();
            let resolved_favicon = if engine_fav_changed {
                snap.favicon
            } else if url_changed {
                url_favs.get(&snap.url).cloned().or(snap.favicon)
            } else {
                t.favicon.clone()
            };
            // A page that shares its icon with the one before it never reports a changed favicon,
            // so each settled page's icon is kept too, not only the ones that changed.
            if (engine_fav_changed || (!url_changed && !snap.loading))
                && let Some(fav) = &resolved_favicon
                && !snap.url.is_empty()
                && snap.url != "about:blank"
            {
                if url_favs.len() >= 32 && !url_favs.contains_key(&snap.url) {
                    url_favs.clear();
                }
                url_favs.insert(snap.url.clone(), fav.clone());
            }
            let non_cursor_changed = url_changed
                || t.title != snap.title
                || t.loading != snap.loading
                || t.audible != snap.audible
                || t.can_go_back != snap.can_go_back
                || t.can_go_forward != snap.can_go_forward
                || (t.zoom - snap.zoom).abs() > 0.001
                || t.load_error != snap.load_error
                || t.favicon != resolved_favicon
                || clear_refusal
                || !cancel_perms.is_empty()
                || !cancel_auth.is_empty();
            let cursor_changed = if non_cursor_changed {
                t.scroll_cursor.step(crate::scroll_cursor::ScrollCursorEvent::CoalescedCommit);
                let diff = t.cursor != snap.cursor;
                t.cursor = snap.cursor;
                diff
            } else if t.scroll_cursor == crate::scroll_cursor::ScrollCursor::Idle {
                let diff = t.cursor != snap.cursor;
                t.cursor = snap.cursor;
                diff
            } else {
                let now = rune::time::Instant::now();
                match t
                    .scroll_cursor
                    .step(crate::scroll_cursor::ScrollCursorEvent::CursorChanged { cursor: snap.cursor, now })
                {
                    crate::scroll_cursor::ScrollCursorEffect::Apply(c) => {
                        let diff = t.cursor != c;
                        t.cursor = c;
                        diff
                    }
                    crate::scroll_cursor::ScrollCursorEffect::None => false,
                }
            };
            let changed = non_cursor_changed || cursor_changed;
            if clear_refusal {
                t.refusal = None;
            }
            if url_changed {
                t.find.step(crate::find::FindEvent::DocumentChanged);
            }
            t.url = snap.url;
            t.title = snap.title;
            t.loading = snap.loading;
            t.audible = snap.audible;
            t.can_go_back = snap.can_go_back;
            t.can_go_forward = snap.can_go_forward;
            t.zoom = snap.zoom;
            let keep_artifact_missing = t.load_error.as_deref() == Some("browser.artifact.missing")
                && (t.preview == Some(crate::protocol::PreviewKindTag::Artifact)
                    || snap.preview == Some(crate::protocol::PreviewKindTag::Artifact));
            t.load_error =
                if keep_artifact_missing { Some("browser.artifact.missing".into()) } else { snap.load_error };
            t.favicon = resolved_favicon;
            if snap.preview.is_some() {
                t.preview = snap.preview;
            }
            t.prompts.agent_driven |= snap.agent_driven;
            if t.prompts.agent_driven && t.prompts.driver.is_none() {
                t.prompts.driver = Some(crate::prompts::TabDriver::Agent);
            }
            t.has_engine_tab = true;
            t.engine_confirmed = true;
            let awake = self.visible_tabs.contains(&snap.tab_id) || self.unthrottled_tabs.contains(&snap.tab_id);
            crate::residency::step(
                &mut t.residency,
                crate::residency::ResidencyEvent::EngineConfirmed { awake, now: rune::time::Instant::now() },
            );
            let mut changed = changed;
            if new_site && !t.context.is_isolated() {
                changed |= (t.zoom - want_zoom).abs() > 0.001;
                t.zoom = want_zoom;
                self.send(HostMsg::SetZoom { tab_id: snap.tab_id, factor: want_zoom });
            }
            for id in cancel_perms {
                self.send(HostMsg::AnswerPermission {
                    tab_id: snap.tab_id,
                    id,
                    allow: false,
                    dismiss: true,
                    persist: false,
                });
            }
            for id in cancel_auth {
                self.send(HostMsg::AnswerAuth { tab_id: snap.tab_id, id, username: None, password: None });
            }
            self.sync_has_tabs();
            self.note_tab_confirmed();
            return changed;
        }
        let surface =
            self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).entry(snap.tab_id).or_default().clone();
        if let Some(w) = &self.waker {
            frame::wake_window(&surface, w);
        }
        // Restore context from engine snapshot (re-attaching cached proxy for `RemoteServer`).
        let mut restored_ctx = snap.context;
        if let crate::protocol::ContextKind::RemoteServer { server_id, proxy } = &mut restored_ctx {
            let sid = server_id.trim().to_owned();
            *server_id = sid.clone();
            if proxy.is_none() {
                *proxy = self.remote_proxies.get(&sid).cloned();
            }
        }
        let is_site = !restored_ctx.is_isolated() && site_of(&snap.url).is_some();
        if is_site && (snap.zoom - want_zoom).abs() > 0.001 {
            self.send(HostMsg::SetZoom { tab_id: snap.tab_id, factor: want_zoom });
        }
        let mut prompts = crate::prompts::TabPromptState::default();
        prompts.document = snap.document;
        prompts.agent_driven = snap.agent_driven;
        if snap.agent_driven {
            prompts.driver = Some(crate::prompts::TabDriver::Agent);
        }
        if let Some(fav) = &snap.favicon
            && !snap.url.is_empty()
            && snap.url != "about:blank"
        {
            let (last, map) = self.tab_favicons.entry(snap.tab_id).or_default();
            *last = Some(fav.clone());
            map.insert(snap.url.clone(), fav.clone());
        }
        let residency = self.initial_residency(snap.tab_id);
        self.tabs.push(BrowserTab {
            id: snap.tab_id,
            url: snap.url,
            title: snap.title,
            loading: snap.loading,
            audible: snap.audible,
            can_go_back: snap.can_go_back,
            can_go_forward: snap.can_go_forward,
            zoom: if is_site { want_zoom } else { snap.zoom },
            cursor: snap.cursor,
            scroll_cursor: Default::default(),
            load_error: snap.load_error,
            favicon: snap.favicon,
            preview: snap.preview,
            preview_spec: None,
            refusal: None,
            rejected: 0,
            inspecting: false,
            files: Vec::new(),
            prompts,
            find: Default::default(),
            surface,
            surface_origin: (0.0, 0.0),
            view_zoom: 1.0,
            context: restored_ctx,
            allow_extension_pages: false,
            file_roots: Vec::new(),
            viewport_pt: (800.0, 600.0),
            device: None,
            scale: 2.0,
            sent_resize: None,
            has_engine_tab: true,
            engine_confirmed: true,
            residency,
        });
        self.sync_has_tabs();
        self.note_tab_confirmed();
        true
    }
}
