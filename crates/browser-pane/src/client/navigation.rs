use super::*;

impl BrowserHost {
    pub fn navigate(&mut self, tab_id: u64, raw_url: &str) {
        self.navigate_with_policy(tab_id, raw_url, true);
    }

    pub fn navigate_with_policy(&mut self, tab_id: u64, raw_url: &str, from_address: bool) {
        rune::marks::mark("browser.page.navigate");
        #[cfg(feature = "engine")]
        crate::transport::paint_event(crate::transport::PaintEvent::Navigate);
        let url = if from_address { resolve_address(raw_url) } else { crate::policy::with_scheme(raw_url) };
        let connected = self.is_connected();
        let ready = self.status() == EngineStatus::Ready;
        let engine_partitions = self.engine_partitions();
        let engine_remote_proxy = self.engine_remote_proxy();
        let loaded_ext = self.is_loaded_extension_url(&url) && (self.engine_extensions() || !connected);
        let had_engine_tabs = self.has_engine_tabs();
        let remote_proxies = &self.remote_proxies;
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        let allow_ext = t.allow_extension_pages && !t.context.is_isolated() && !t.prompts.agent_driven && loaded_ext;
        if !allow_ext && let Some(why) = crate::policy::refusal(&url, &[]) {
            t.loading = false;
            t.refusal = Some(why.code().to_owned());
            t.rejected += 1;
            return;
        }
        // If this tab never opened in the engine (e.g. `RemoteServer` opened before proxy was live),
        // either promote it now that a valid proxy exists or keep failing closed (never infinite spin).
        let mut promote_open: Option<((f32, f32), f32, Vec<String>, crate::protocol::ContextKind, bool, bool)> = None;
        if !t.has_engine_tab {
            if let crate::protocol::ContextKind::RemoteServer { server_id, proxy } = &mut t.context {
                if proxy.is_none() {
                    *proxy = remote_proxies.get(server_id.trim()).cloned();
                }
                let valid = proxy.as_ref().is_some_and(|cfg| {
                    crate::policy::validate_proxy_endpoint(
                        &cfg.host,
                        cfg.port,
                        cfg.username.as_deref(),
                        cfg.password.as_deref(),
                    )
                    .is_ok()
                });
                if !valid {
                    t.loading = false;
                    t.refusal = Some("browser.proxy.required".to_owned());
                    t.rejected += 1;
                    return;
                }
            }
            if ready && !t.context.is_supported(engine_partitions, engine_remote_proxy) {
                t.loading = false;
                t.refusal = Some("browser.partitions.unsupported".to_owned());
                t.rejected += 1;
                return;
            }
            t.has_engine_tab = true;
            crate::residency::step(&mut t.residency, crate::residency::ResidencyEvent::BeginWake);
            promote_open = Some((
                t.viewport_pt,
                t.scale,
                t.file_roots.clone(),
                t.context.clone(),
                t.prompts.agent_driven,
                t.allow_extension_pages,
            ));
        } else if matches!(t.context, crate::protocol::ContextKind::RemoteServer { proxy: None, .. }) {
            t.loading = false;
            t.refusal = Some("browser.proxy.required".to_owned());
            t.rejected += 1;
            return;
        }
        let tab_isolated = t.context.is_isolated() || t.preview.is_some();
        t.refusal = None;
        if from_address || !t.prompts.agent_driven {
            t.prompts.on_user_nav();
        }
        if !connected {
            t.url = url.clone();
        }
        t.loading = true;
        if let Some(((width_pt, height_pt), scale, _file_roots, context, agent_driven, allow_ext_pages)) = promote_open
        {
            if !had_engine_tabs {
                self.clear_stale_fault();
            }
            let connected = self.is_connected();
            let status = self.status();
            let ready = status == EngineStatus::Ready;
            self.sync_has_tabs();
            if connected && (context.is_default() || ready) {
                self.send_open_tab_with_ext(
                    tab_id,
                    url,
                    width_pt,
                    height_pt,
                    scale,
                    self.focused_tab == Some(tab_id),
                    Vec::new(),
                    context,
                    None,
                    agent_driven,
                    allow_ext_pages,
                    None,
                );
            } else if matches!(status, EngineStatus::Failed(_) | EngineStatus::Unsupported) {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    t.loading = false;
                }
            } else {
                self.pending_opens.push((tab_id, url));
                self.ensure_connected();
            }
            return;
        }
        if !connected && matches!(self.status(), EngineStatus::Failed(_) | EngineStatus::Unsupported) {
            self.pending_opens.retain(|(id, _)| *id != tab_id);
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                t.loading = false;
            }
            return;
        }
        // If `tab_id` is still queued in `pending_opens` (e.g. `connected && !ready` for isolated
        // tabs), update the queued URL instead of sending `Navigate` ahead of `OpenTab`.
        if let Some((_, pending_url)) = self.pending_opens.iter_mut().find(|(id, _)| *id == tab_id) {
            *pending_url = url;
        } else if connected {
            if !tab_isolated && self.extensions.filter_gate.maybe_hold(tab_id, &url) {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    t.url = url;
                }
                return;
            }
            self.extensions.filter_gate.cancel_tab(tab_id);
            self.send(HostMsg::Navigate { tab_id, url });
        } else {
            self.pending_opens.push((tab_id, url));
            self.ensure_connected();
        }
    }

    pub fn back(&mut self, tab_id: u64) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.prompts.on_user_nav();
        }
        self.send(HostMsg::Back { tab_id });
    }

    pub fn forward(&mut self, tab_id: u64) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.prompts.on_user_nav();
        }
        self.send(HostMsg::Forward { tab_id });
    }

    pub fn reload(&mut self, tab_id: u64) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.prompts.on_user_nav();
        }
        self.send(HostMsg::Reload { tab_id, ignore_cache: false });
    }

    pub fn stop(&mut self, tab_id: u64) {
        if self.extensions.filter_gate.is_holding(tab_id) {
            self.extensions.filter_gate.cancel_tab(tab_id);
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                t.loading = false;
            }
        }
        self.send(HostMsg::Stop { tab_id });
    }

    pub fn step_zoom(&mut self, tab_id: u64, dir: i32) {
        // Chromium's 17 zoom presets (`packages/gui-plugins/src/browser/chromium.ts:118, 144-150`).
        const STEPS: [f64; 17] =
            [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];
        let next = if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            let cur = t.zoom;
            let z = if dir == 0 {
                1.0
            } else if dir > 0 {
                STEPS.into_iter().find(|&s| s > cur + 0.001).unwrap_or(cur)
            } else {
                STEPS.into_iter().rev().find(|&s| s < cur - 0.001).unwrap_or(cur)
            };
            if (z - cur).abs() < 0.0005 {
                return;
            }
            t.zoom = z;
            if !t.context.is_isolated() {
                self.site_zoom.set(&t.url, t.zoom);
            }
            t.zoom
        } else {
            return;
        };
        self.send(HostMsg::SetZoom { tab_id, factor: next });
        if let Some(w) = &self.waker {
            w();
        }
    }

    pub fn toggle_inspect(&mut self, tab_id: u64) {
        let next = if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.inspecting = !t.inspecting;
            t.inspecting
        } else {
            return;
        };
        self.send(HostMsg::SetInspect { tab_id, enabled: next });
    }

    pub fn highlight_node(&self, tab_id: u64, backend_node_id: Option<i64>) {
        self.send(HostMsg::HighlightNode { tab_id, backend_node_id });
    }

    /// Counts cookies for tab `tab_id`'s HTTP(S) destination without exposing cookie values.
    pub fn site_cookies(&mut self, tab_id: u64) -> Result<u64, String> {
        let url = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.clone())
            .ok_or_else(|| format!("No browser tab with tabID {tab_id}"))?;
        let request_id = self.next_req_id;
        self.next_req_id += 1;
        if !self.engine_policy() || crate::policy::destination_origin(&url).is_none() {
            self.cdp_responses.insert(request_id, Ok(serde_json::json!({ "cookies": 0 })));
            return Ok(request_id);
        }
        self.send(HostMsg::SiteCookies { tab_id, request_id });
        Ok(request_id)
    }

    /// Deletes cookies and origin storage for tab `tab_id`'s HTTP(S) destination and reloads.
    pub fn clear_site(&mut self, tab_id: u64) -> Result<u64, String> {
        if !self.tabs.iter().any(|t| t.id == tab_id) {
            return Err(format!("No browser tab with tabID {tab_id}"));
        }
        if !self.engine_policy() {
            return Err("Clearing site data requires an updated browser engine.".into());
        }
        let request_id = self.next_req_id;
        self.next_req_id += 1;
        self.send(HostMsg::ClearSite { tab_id, request_id });
        Ok(request_id)
    }

    pub fn take_cdp_response(&mut self, request_id: u64) -> Option<Result<Value, Value>> {
        let out = self.cdp_responses.remove(&request_id);
        if out.is_some()
            && let Some(pos) = self.cdp_response_order.iter().position(|&id| id == request_id)
        {
            self.cdp_response_order.remove(pos);
        }
        out
    }

    /// Whether the page picked an element since the last drain.
    pub fn has_picked(&self) -> bool {
        !self.picked.is_empty()
    }

    pub fn drain_picked_elements(&mut self) -> impl Iterator<Item = PickedElement> + '_ {
        self.picked.drain(..)
    }

    pub fn retry_install(&mut self) {
        self.start_install();
    }

    /// The engine went away with pages open: they open again in the next one, where they were.
    #[cfg_attr(not(feature = "engine"), allow(dead_code))]
    pub(crate) fn requeue_tabs(&mut self) {
        for t in &self.tabs {
            if t.has_engine_tab && !self.pending_opens.iter().any(|(id, _)| *id == t.id) {
                self.pending_opens.push((t.id, t.url.clone()));
            }
        }
    }
}
