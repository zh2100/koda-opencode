use super::*;

impl ContextPool {
    pub fn new(pump: Sender<crate::Event>) -> Self {
        Self {
            entries: HashMap::new(),
            tab_keys: HashMap::new(),
            tab_gens: HashMap::new(),
            default_tabs: HashSet::new(),
            remote_proxies: HashMap::new(),
            ready_loads: Arc::new(Mutex::new(Vec::new())),
            next_generation: 1,
            pump,
        }
    }

    /// Fail-closed readiness check for any tab (`#281` & `#292`):
    /// - `false` for any unknown, closed, uninitialized, failed-pref, or proxy-suspended tab;
    /// - `true` for live `ContextKind::Default` tabs;
    /// - `e.ready` (`initialized && prefs_ok && !suspended && on_initialized ran`) for isolated tabs.
    pub fn is_tab_ready(&self, tab_id: u64) -> bool {
        if self.default_tabs.contains(&tab_id) {
            return true;
        }
        let Some(key) = self.tab_keys.get(&tab_id) else {
            return false;
        };
        self.entries.get(key).is_some_and(|e| e.ready.load(Ordering::Acquire))
    }

    /// Explains why `!is_tab_ready(tab_id)` refused an operation.
    pub fn not_ready_reason(&self, tab_id: u64) -> &'static str {
        let Some(key) = self.tab_keys.get(&tab_id) else {
            return "browser.context.unavailable";
        };
        let Some(entry) = self.entries.get(key) else {
            return "browser.context.unavailable";
        };
        if entry.suspended.load(Ordering::Acquire) {
            "browser.proxy.required"
        } else if !entry.initialized.load(Ordering::Acquire) {
            if entry.require_proxy { "browser.proxy.required" } else { "browser.context.initializing" }
        } else if !entry.prefs_ok.load(Ordering::Acquire) {
            if entry.require_proxy { "browser.proxy.invalid" } else { "browser.context.unavailable" }
        } else {
            "browser.context.unavailable"
        }
    }

    /// Whether `tab_id` belongs to a remote context currently suspended by transient proxy loss.
    pub fn is_tab_suspended(&self, tab_id: u64) -> bool {
        self.tab_keys
            .get(&tab_id)
            .and_then(|k| self.entries.get(k))
            .is_some_and(|e| e.suspended.load(Ordering::Acquire))
    }

    /// Prunes any queued `ready_loads` entry for `tab_id` (prevents stale deferred load clobber
    /// if a ready tab receives a fresh `HostMsg::Navigate` before `poll_picks` drains).
    pub fn clear_pending_load(&self, tab_id: u64) {
        self.ready_loads.lock().unwrap().retain(|outcome| outcome.tab_id() != tab_id);
    }

    fn alloc_generation(&mut self) -> u64 {
        let g = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        g
    }

    /// Resolves (or creates) the partitioned `CefRequestContext` for `kind` with default hooks.
    pub fn resolve(
        &mut self,
        kind: &ContextKind,
        tab_id: u64,
        initial_url: &str,
    ) -> Result<ResolvedContext, ProxyFatal> {
        self.resolve_with_hooks(kind, tab_id, initial_url, ContextHooks::default())
    }

    /// Resolves (or creates) the partitioned `CefRequestContext` for `kind`, attaching optional
    /// PREVIEWS scheme/resource hooks. Always fails closed (never falls back to `Default` and
    /// never opens a `RemoteServer` tab without a valid authenticated loopback IP proxy).
    pub fn resolve_with_hooks(
        &mut self,
        kind: &ContextKind,
        tab_id: u64,
        initial_url: &str,
        hooks: ContextHooks,
    ) -> Result<ResolvedContext, ProxyFatal> {
        let fatal = |reason: &'static str| ProxyFatal { reason, close_tabs: Vec::new() };
        let generation = self.alloc_generation();
        let (key, explicit_proxy, require_proxy) = match kind {
            ContextKind::Default => {
                self.release_tab(tab_id);
                self.default_tabs.insert(tab_id);
                return Ok(ResolvedContext {
                    request_context: None,
                    proxy: None,
                    ready: Arc::new(AtomicBool::new(true)),
                    deferred_initial: Arc::new(AtomicBool::new(false)),
                    generation,
                    defer_initial_load: false,
                    proxy_updated: None,
                });
            }
            ContextKind::Preview { workspace, grant } => {
                let ws = workspace.trim();
                let gr = grant.trim();
                if ws.is_empty() || gr.is_empty() {
                    return Err(fatal("browser.context.invalid"));
                }
                (ContextKey::Preview { workspace: ws.to_owned(), grant: gr.to_owned() }, None, false)
            }
            ContextKind::Artifact { artifact_id } => {
                let aid = artifact_id.trim();
                if aid.is_empty() {
                    return Err(fatal("browser.context.invalid"));
                }
                (ContextKey::Artifact(aid.to_owned()), None, false)
            }
            ContextKind::Private => (ContextKey::Private(tab_id), None, false),
            ContextKind::RemoteServer { server_id, proxy } => {
                let sid = server_id.trim();
                if sid.is_empty() {
                    return Err(fatal("browser.context.invalid"));
                }
                if let Some(cfg) = proxy {
                    validate_proxy(cfg).map_err(fatal)?;
                }
                let effective = match proxy {
                    Some(cfg) => {
                        self.remote_proxies.insert(sid.to_owned(), cfg.clone());
                        cfg.clone()
                    }
                    None => match self.remote_proxies.get(sid).cloned() {
                        Some(cfg) => {
                            validate_proxy(&cfg).map_err(fatal)?;
                            cfg
                        }
                        None => return Err(fatal("browser.proxy.required")),
                    },
                };
                (ContextKey::RemoteServer(sid.to_owned()), Some(effective), true)
            }
        };

        let mut proxy_updated: Option<(String, RemoteProxyConfig, Option<Arc<AtomicBool>>)> = None;
        if !self.entries.contains_key(&key) {
            let entry = create_isolated_context(
                explicit_proxy.clone(),
                require_proxy,
                self.ready_loads.clone(),
                self.pump.clone(),
                hooks,
            )
            .map_err(fatal)?;
            self.entries.insert(key.clone(), entry);
        } else if let Some(cfg) = explicit_proxy {
            let sid = match &key {
                ContextKey::RemoteServer(s) => s.clone(),
                _ => String::new(),
            };
            let (needs_teardown, updated) = {
                let existing = self.entries.get_mut(&key).unwrap();
                let changed =
                    existing.proxy.lock().unwrap().as_ref() != Some(&cfg) || existing.suspended.load(Ordering::Acquire);
                if changed {
                    *existing.proxy.lock().unwrap() = Some(cfg.clone());
                    if existing.initialized.load(Ordering::Acquire) {
                        // Gate off BEFORE rotating prefs and closing old connections; caller flips
                        // `ready = true` LAST only after syncing `t.prompts.proxy` on all tabs.
                        existing.ready.store(false, Ordering::Release);
                        let ok = apply_context_prefs(&existing.ctx, Some(&cfg), true);
                        existing.prefs_ok.store(ok, Ordering::Release);
                        existing.suspended.store(!ok, Ordering::Release);
                        close_connections(&existing.ctx);
                        (!ok, ok.then(|| (sid, cfg, Some(existing.ready.clone()))))
                    } else {
                        existing.suspended.store(false, Ordering::Release);
                        (false, Some((sid, cfg, None)))
                    }
                } else {
                    (false, None)
                }
            };
            if needs_teardown {
                let close_tabs = self.teardown_key(&key);
                return Err(ProxyFatal { reason: "browser.proxy.invalid", close_tabs });
            }
            proxy_updated = updated;
        }

        let is_init = self.entries.get(&key).unwrap().initialized.load(Ordering::Acquire);
        let prefs_ok = self.entries.get(&key).unwrap().prefs_ok.load(Ordering::Acquire);
        if is_init && !prefs_ok {
            let close_tabs = self.teardown_key(&key);
            return Err(ProxyFatal {
                reason: if require_proxy { "browser.proxy.invalid" } else { "browser.context.unavailable" },
                close_tabs,
            });
        }

        // Only release any prior mapping for `tab_id` AFTER the new context validated cleanly.
        self.default_tabs.remove(&tab_id);
        if self.tab_keys.get(&tab_id).is_some_and(|prev| prev != &key) {
            self.release_tab(tab_id);
        }

        let entry = self.entries.get_mut(&key).unwrap();
        let effective_proxy = entry.proxy.lock().unwrap().clone();
        entry.tabs.insert(tab_id);
        self.tab_keys.insert(tab_id, key);
        self.tab_gens.insert(tab_id, generation);

        // Defer EVERY uninitialized isolated context onto `about:blank` until
        // `on_request_context_initialized` verifies prefs and sets `ready = true`.
        let need_defer = !is_init;
        let defer_non_blank = need_defer && !initial_url.eq_ignore_ascii_case("about:blank");
        if need_defer {
            let mut loads = entry.deferred_loads.lock().unwrap();
            loads.retain(|(id, _, _)| *id != tab_id);
            loads.push((tab_id, generation, initial_url.to_owned()));
        }

        Ok(ResolvedContext {
            request_context: Some(entry.ctx.clone()),
            proxy: effective_proxy,
            ready: entry.ready.clone(),
            deferred_initial: Arc::new(AtomicBool::new(defer_non_blank)),
            generation,
            defer_initial_load: need_defer,
            proxy_updated,
        })
    }

    /// Gates `HostMsg::Navigate` for `tab_id` using the unified fail-closed readiness state:
    /// - `Default` tabs: returns `Ok(true)` immediately.
    /// - Unknown / torn-down tabs: fails closed with `Err("browser.context.unavailable")`.
    /// - Proxy-suspended remote tabs: fails closed with `Err("browser.proxy.required")`.
    /// - Uninitialized isolated tabs: queues the latest URL with the tab's generation (`Ok(false)`).
    /// - Ready isolated tabs: prunes any stale `ready_loads` and returns `Ok(true)`.
    pub fn gate_navigation(&mut self, tab_id: u64, url: &str) -> Result<bool, &'static str> {
        if self.default_tabs.contains(&tab_id) {
            return Ok(true);
        }
        self.clear_pending_load(tab_id);
        let Some(key) = self.tab_keys.get(&tab_id) else {
            return Err("browser.context.unavailable");
        };
        let Some(entry) = self.entries.get(key) else {
            return Err("browser.context.unavailable");
        };
        if entry.suspended.load(Ordering::Acquire) {
            return Err("browser.proxy.required");
        }
        if !entry.initialized.load(Ordering::Acquire) {
            let generation = self.tab_gens.get(&tab_id).copied().unwrap_or(0);
            let mut loads = entry.deferred_loads.lock().unwrap();
            loads.retain(|(id, _, _)| *id != tab_id);
            loads.push((tab_id, generation, url.to_owned()));
            return Ok(false);
        }
        if !entry.ready.load(Ordering::Acquire) {
            return Err(if entry.require_proxy { "browser.proxy.invalid" } else { "browser.context.unavailable" });
        }
        Ok(true)
    }

    /// Releases `tab_id` from its pooled context and prunes any queued `ready_loads` for `tab_id`.
    /// When the context's last tab closes, removes the entry immediately, clears scheme factories,
    /// closes connections, wipes in-memory cookies, and drops the `CefRequestContext` handle.
    /// Returns the torn-down `ContextKey` if the last tab closed (for the remote cookie mirror).
    pub fn release_tab(&mut self, tab_id: u64) -> Option<ContextKey> {
        self.default_tabs.remove(&tab_id);
        self.clear_pending_load(tab_id);
        self.tab_gens.remove(&tab_id);
        let key = self.tab_keys.remove(&tab_id)?;
        let empty = if let Some(entry) = self.entries.get_mut(&key) {
            entry.tabs.remove(&tab_id);
            entry.deferred_loads.lock().unwrap().retain(|(id, _, _)| *id != tab_id);
            entry.tabs.is_empty()
        } else {
            false
        };
        if empty && let Some(entry) = self.entries.remove(&key) {
            entry.teardown();
            return Some(key);
        }
        None
    }

    /// Tears down every pooled isolated context on engine shutdown.
    pub fn release_all(&mut self) {
        self.default_tabs.clear();
        self.tab_keys.clear();
        self.tab_gens.clear();
        self.remote_proxies.clear();
        self.ready_loads.lock().unwrap().clear();
        for (_, entry) in self.entries.drain() {
            entry.teardown();
        }
    }

    /// Updates or suspends the local loopback proxy on a remote server partition:
    /// - `proxy: None` (transient tunnel loss): suspends the live context (`ready = false`) without
    ///   destroying open user tabs or unsaved JS state (blocking all requests/CDP/menu/nav fail-closed).
    /// - `proxy: Some(cfg)`: validates strictly, applies & verifies read-back, and sets `ready = true`;
    ///   on fatal verification failure tears down the broken context and returns `close_tabs`.
    pub fn set_partition_proxy(
        &mut self,
        server_id: &str,
        proxy: Option<RemoteProxyConfig>,
    ) -> Result<ProxyUpdate, ProxyFatal> {
        let sid = server_id.trim();
        if sid.is_empty() {
            return Err(ProxyFatal { reason: "browser.context.invalid", close_tabs: Vec::new() });
        }
        let key = ContextKey::RemoteServer(sid.to_owned());
        let Some(cfg) = proxy else {
            self.remote_proxies.remove(sid);
            let mut suspended_tabs = Vec::new();
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.suspended.store(true, Ordering::Release);
                entry.ready.store(false, Ordering::Release);
                *entry.proxy.lock().unwrap() = None;
                entry.deferred_loads.lock().unwrap().clear();
                close_connections(&entry.ctx);
                suspended_tabs.extend(entry.tabs.iter().copied());
            }
            for &tid in &suspended_tabs {
                self.clear_pending_load(tid);
            }
            return Ok(ProxyUpdate::Suspended(suspended_tabs));
        };
        validate_proxy(&cfg).map_err(|reason| ProxyFatal { reason, close_tabs: Vec::new() })?;
        self.remote_proxies.insert(sid.to_owned(), cfg.clone());
        let (failed, activate_ready) = if let Some(entry) = self.entries.get_mut(&key) {
            *entry.proxy.lock().unwrap() = Some(cfg.clone());
            if entry.initialized.load(Ordering::Acquire) {
                // Gate off BEFORE applying new proxy & closing old sockets; caller flips
                // `ready = true` LAST only after syncing `t.prompts.proxy` on every live tab.
                entry.ready.store(false, Ordering::Release);
                let ok = apply_context_prefs(&entry.ctx, Some(&cfg), true);
                entry.prefs_ok.store(ok, Ordering::Release);
                entry.suspended.store(!ok, Ordering::Release);
                close_connections(&entry.ctx);
                (!ok, ok.then(|| entry.ready.clone()))
            } else {
                entry.suspended.store(false, Ordering::Release);
                (false, None)
            }
        } else {
            (false, None)
        };
        if failed {
            let close_tabs = self.teardown_key(&key);
            return Err(ProxyFatal { reason: "browser.proxy.invalid", close_tabs });
        }
        Ok(ProxyUpdate::Applied { config: cfg, activate_ready })
    }

    /// Lists all live `tab_id`s currently attached to `kind`'s pooled context.
    pub fn tabs_for_context(&self, kind: &ContextKind) -> Vec<u64> {
        let Some(key) = Self::key_for_drop(kind) else {
            return Vec::new();
        };
        self.entries.get(&key).map(|e| e.tabs.iter().copied().collect()).unwrap_or_default()
    }

    fn key_for_drop(kind: &ContextKind) -> Option<ContextKey> {
        match kind {
            ContextKind::Default | ContextKind::Private => None,
            ContextKind::Preview { workspace, grant } => {
                Some(ContextKey::Preview { workspace: workspace.trim().to_owned(), grant: grant.trim().to_owned() })
            }
            ContextKind::Artifact { artifact_id } => Some(ContextKey::Artifact(artifact_id.trim().to_owned())),
            ContextKind::RemoteServer { server_id, .. } => Some(ContextKey::RemoteServer(server_id.trim().to_owned())),
        }
    }

    fn teardown_key(&mut self, key: &ContextKey) -> Vec<u64> {
        let Some(entry) = self.entries.remove(key) else {
            return Vec::new();
        };
        let tabs: Vec<u64> = entry.tabs.iter().copied().collect();
        for &tid in &tabs {
            self.tab_keys.remove(&tid);
            self.tab_gens.remove(&tid);
            self.clear_pending_load(tid);
        }
        entry.teardown();
        tabs
    }

    /// Returns the live `RequestContext` for a canonical `ContextKey`.
    #[allow(dead_code)]
    pub fn context_for_key(&self, key: &ContextKey) -> Option<RequestContext> {
        self.entries.get(key).map(|e| e.ctx.clone())
    }

    /// Returns the live `RequestContext` for a remote server identity (for Phase 3b cookie mirror).
    pub fn remote_context(&self, server_id: &str) -> Option<RequestContext> {
        self.entries.get(&ContextKey::RemoteServer(server_id.trim().to_owned())).map(|e| e.ctx.clone())
    }

    /// Returns all active remote server partitions and their `RequestContext`s.
    pub fn remote_partitions(&self) -> Vec<(String, RequestContext)> {
        self.entries
            .iter()
            .filter_map(|(k, e)| match k {
                ContextKey::RemoteServer(id) => Some((id.clone(), e.ctx.clone())),
                _ => None,
            })
            .collect()
    }

    /// Explicitly drops a pooled context (for revocation / sign-out / server removal).
    /// Callers MUST close `tabs_for_context(kind)` first so Chromium drops the `BrowserContext`.
    pub fn drop_context(&mut self, kind: &ContextKind) {
        if let ContextKind::RemoteServer { server_id, .. } = kind {
            self.remote_proxies.remove(server_id.trim());
        }
        if let Some(k) = Self::key_for_drop(kind) {
            let _ = self.teardown_key(&k);
        }
    }

    /// Drains any initial tab URLs (or fail-closed refusals) whose `RequestContext` finished init.
    pub fn drain_ready_loads(&self) -> Vec<DeferredOutcome> {
        std::mem::take(&mut *self.ready_loads.lock().unwrap())
    }
}
