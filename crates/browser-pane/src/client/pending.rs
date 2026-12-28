use super::*;

impl BrowserHost {
    /// Sends the tabs that waited for the engine, as soon as it's connected: the engine opens
    /// them right after it says it's ready, without a turn of the app in between.
    pub(super) fn flush_pending_opens(&mut self) {
        let (ready, early) = {
            let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if !shared.is_connected() {
                return;
            }
            let ready = shared.status() == EngineStatus::Ready;
            let early = shared.take_early();
            (ready, early)
        };
        // Those the connect sent already (`transport::Link::opens`): one closed meanwhile closes;
        // one given another address or laid out at another size meanwhile gets them.
        for (&tab_id, (sent_url, sent_size)) in &early {
            let pending_url = self.pending_opens.iter().find(|(id, _)| *id == tab_id).map(|(_, u)| u.clone());
            let (size, zoom, nav_url, agent_driven, isolated) = {
                let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
                    self.send(HostMsg::CloseTab { tab_id });
                    continue;
                };
                let size = (t.viewport_pt.0, t.viewport_pt.1, t.scale);
                t.sent_resize = Some(size);
                let held_same = self.extensions.filter_gate.held_url(tab_id) == pending_url.as_deref();
                let nav = match pending_url {
                    Some(url) if &url != sent_url && !held_same => {
                        if crate::policy::is_file_scheme(&url) {
                            t.loading = false;
                            t.refusal = Some(crate::policy::Refusal::Workspace.code().to_owned());
                            t.rejected += 1;
                            None
                        } else {
                            Some(url)
                        }
                    }
                    _ => None,
                };
                (size, t.zoom, nav, t.prompts.agent_driven, t.context.is_isolated() || t.preview.is_some())
            };
            if agent_driven {
                self.send(HostMsg::SetAgentDriven { tab_id, agent_driven: true });
            }
            if size != *sent_size {
                self.send(HostMsg::Resize { tab_id, width_pt: size.0, height_pt: size.1, scale: size.2 });
            }
            if (zoom - 1.0).abs() > 0.001 {
                self.send(HostMsg::SetZoom { tab_id, factor: zoom });
            }
            if let Some(url) = nav_url {
                if !isolated && self.extensions.filter_gate.maybe_hold(tab_id, &url) {
                    continue;
                }
                self.send(HostMsg::Navigate { tab_id, url });
            }
        }
        let engine_partitions = self.engine_partitions();
        let engine_remote_proxy = self.engine_remote_proxy();
        let engine_preview = self.engine_preview();
        let mut deferred = Vec::new();
        let engine_extensions = self.engine_extensions();
        for (tab_id, url) in
            std::mem::take(&mut self.pending_opens).into_iter().filter(|(id, _)| !early.contains_key(id))
        {
            let is_ext_url = crate::policy::extension_origin(&url);
            let needs_ready = crate::policy::is_file_scheme(&url)
                || is_ext_url
                || self.tabs.iter().any(|t| t.id == tab_id && (!t.context.is_default() || t.preview_spec.is_some()));
            if needs_ready && !ready {
                deferred.push((tab_id, url));
                continue;
            }
            let mut skip_open = false;
            let (
                open_url,
                ((width_pt, height_pt), scale),
                context,
                preview,
                zoom,
                emulate,
                agent_driven,
                allow_ext_pages,
            ) = if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                t.sent_resize = Some((t.viewport_pt.0, t.viewport_pt.1, t.scale));
                let (open_url, preview) = if let Some(spec) = t.preview_spec.clone() {
                    if engine_preview {
                        ("about:blank".into(), Some(spec))
                    } else {
                        if let crate::protocol::PreviewSpec::Local { document, .. } = spec {
                            self.unsupported_local_previews.push((tab_id, document));
                        }
                        t.url = "about:blank".into();
                        t.loading = false;
                        t.has_engine_tab = false;
                        t.refusal = Some("browser.preview.unsupported".into());
                        t.rejected += 1;
                        skip_open = true;
                        ("about:blank".into(), None)
                    }
                } else {
                    if let crate::protocol::ContextKind::RemoteServer { server_id, proxy } = &mut t.context {
                        if proxy.is_none() {
                            *proxy = self.remote_proxies.get(server_id.trim()).cloned();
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
                            t.url = "about:blank".into();
                            t.loading = false;
                            t.has_engine_tab = false;
                            t.refusal = Some("browser.proxy.required".into());
                            t.rejected += 1;
                            skip_open = true;
                        }
                    }
                    if !skip_open && !t.context.is_supported(engine_partitions, engine_remote_proxy) {
                        t.url = "about:blank".into();
                        t.loading = false;
                        t.has_engine_tab = false;
                        t.refusal = Some("browser.partitions.unsupported".into());
                        t.rejected += 1;
                        skip_open = true;
                        ("about:blank".into(), None)
                    } else if !skip_open && crate::policy::is_file_scheme(&url) {
                        t.url = "about:blank".into();
                        t.loading = false;
                        t.has_engine_tab = false;
                        t.refusal = Some(crate::policy::Refusal::Workspace.code().to_owned());
                        t.rejected += 1;
                        skip_open = true;
                        ("about:blank".into(), None)
                    } else if !skip_open && is_ext_url && !engine_extensions {
                        t.url = "about:blank".into();
                        t.loading = false;
                        t.refusal = Some(crate::policy::Refusal::Web.code().to_owned());
                        t.rejected += 1;
                        ("about:blank".into(), None)
                    } else if skip_open {
                        ("about:blank".into(), None)
                    } else {
                        (url, None)
                    }
                };
                let emulate = t.device.as_ref().map(|d| (d.clone(), d.fit([t.viewport_pt.0, t.viewport_pt.1])));
                if !skip_open {
                    t.has_engine_tab = true;
                } else if t.residency.is_waking() {
                    crate::residency::step(
                        &mut t.residency,
                        crate::residency::ResidencyEvent::WakeFailed { now: rune::time::Instant::now() },
                    );
                }
                (
                    open_url,
                    (t.viewport_pt, t.scale),
                    t.context.clone(),
                    preview,
                    t.zoom,
                    emulate,
                    t.prompts.agent_driven,
                    t.allow_extension_pages,
                )
            } else {
                // Tab was closed before flush: never synthesize a `ContextKind::Default` open!
                continue;
            };
            if skip_open {
                continue;
            }
            self.send_open_tab_with_ext(
                tab_id,
                open_url,
                width_pt,
                height_pt,
                scale,
                self.focused_tab == Some(tab_id),
                Vec::new(),
                context,
                preview,
                agent_driven,
                allow_ext_pages,
                None,
            );
            if (zoom - 1.0).abs() > 0.001 {
                self.send(HostMsg::SetZoom { tab_id, factor: zoom });
            }
            if let Some((device, emu_scale)) = emulate {
                self.send(HostMsg::Emulate { tab_id, device: Some(device), scale: emu_scale });
            }
            self.replay_tab_lifecycle(tab_id);
        }
        self.pending_opens = deferred;
        self.sync_has_tabs();
    }
}
