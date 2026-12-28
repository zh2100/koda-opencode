//! Explicit per-tab in-page search state machine (`packages/gui-plugins/src/browser/find-machine.ts`).

mod tabs;

use std::hash::{Hash, Hasher};

/// Explicit state of a tab's in-page find session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindState {
    Closed { query: String },
    Editing { query: String },
    Searching { query: String },
    Found { query: String, active: u32, total: u32 },
}

impl Default for FindState {
    fn default() -> Self {
        Self::Closed { query: String::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindEvent {
    Open,
    Close,
    Query(String),
    Issued,
    Result { active: u32, total: u32, final_update: bool },
    DocumentChanged,
}

impl FindState {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::Closed { .. })
    }

    pub fn query(&self) -> &str {
        match self {
            Self::Closed { query }
            | Self::Editing { query }
            | Self::Searching { query }
            | Self::Found { query, .. } => query,
        }
    }

    pub fn matches(&self) -> Option<(u32, u32)> {
        match self {
            Self::Found { active, total, .. } => Some((*active, *total)),
            _ => None,
        }
    }

    pub fn step(&mut self, event: FindEvent) -> bool {
        let next = match (&*self, event) {
            (Self::Closed { query }, FindEvent::Open) => Self::Editing { query: query.clone() },
            (Self::Closed { .. }, _) => return false,
            (_, FindEvent::Close) => Self::Closed { query: self.query().to_owned() },
            (_, FindEvent::Query(query)) => Self::Editing { query },
            (_, FindEvent::Issued) => Self::Searching { query: self.query().to_owned() },
            (
                Self::Searching { query } | Self::Found { query, .. },
                FindEvent::Result { active, total, final_update },
            ) => {
                if !final_update {
                    return false;
                }
                // Match official `find-bar.tsx`: when matches exist, highlight ordinal 1 instead of 0.
                let active = if total > 0 && active == 0 { 1 } else { active };
                Self::Found { query: query.clone(), active, total }
            }
            (_, FindEvent::DocumentChanged) => Self::Editing { query: self.query().to_owned() },
            _ => return false,
        };
        let changed = *self != next;
        *self = next;
        changed
    }

    pub fn hash_state(&self, h: &mut impl Hasher) {
        match self {
            Self::Closed { .. } => 0u8.hash(h),
            Self::Editing { query } => (1u8, query).hash(h),
            Self::Searching { query } => (2u8, query).hash(h),
            Self::Found { query, active, total } => (3u8, query, *active, *total).hash(h),
        }
    }
}

/// A privacy-safe structured diagnostic event emitted by the engine (`UP-110` `#65096`).
#[derive(Clone, Debug, PartialEq)]
pub struct PageDiagnostic {
    pub tab_id: u64,
    pub level: String,
    pub event: String,
    pub fields: serde_json::Value,
}

impl crate::BrowserHost {
    pub fn engine_find(&self) -> bool {
        self.caps.find()
    }

    pub fn engine_context_menu(&self) -> bool {
        self.caps.context_menu()
    }

    pub fn engine_menu_extras(&self) -> bool {
        self.caps.menu_extras()
    }

    pub fn engine_partitions(&self) -> bool {
        self.caps.partitions()
    }

    pub fn engine_remote_proxy(&self) -> bool {
        self.caps.remote_proxy()
    }

    pub fn engine_agent_tools(&self) -> bool {
        self.caps.agent_tools()
    }

    pub fn engine_frame_authority(&self) -> bool {
        self.caps.frame_authority()
    }

    /// Whether `tab_id` has been sent to a connected engine (`OpenTab` already flushed).
    pub fn tab_open_in_engine(&self, tab_id: u64) -> bool {
        self.is_connected()
            && self.tabs.iter().any(|t| t.id == tab_id && t.has_engine_tab)
            && !self.pending_opens.iter().any(|(id, _)| *id == tab_id)
    }

    /// Discards any buffered or future CDP response for `request_id` so cancelled commands never
    /// leak orphaned entries in `cdp_responses`.
    pub fn cancel_cdp(&mut self, request_id: u64) {
        self.cdp_responses.remove(&request_id);
        if let Some(pos) = self.cdp_response_order.iter().position(|&id| id == request_id) {
            self.cdp_response_order.remove(pos);
        }
        if self.cancelled_cdp.len() >= 1_024 {
            self.cancelled_cdp.pop_front();
        }
        self.cancelled_cdp.push_back(request_id);
    }

    pub fn has_cdp_events(&self) -> bool {
        !self.cdp_events.is_empty()
    }

    pub fn drain_cdp_events(&mut self) -> impl Iterator<Item = crate::client::CdpEvent> + '_ {
        self.cdp_events.drain(..)
    }

    /// Sends a typed CDP call allowed by [`crate::policy::check_typed_cdp`] exclusively for native
    /// Rust `experimental.browser` executors (never exposed to untrusted plugins). Falls back
    /// to `HostMsg::CdpCall` for methods already permitted by `check_cdp`.
    pub fn send_typed_cdp(
        &mut self,
        tab_id: u64,
        method: impl Into<String>,
        params: serde_json::Value,
        session_id: Option<String>,
    ) -> Result<u64, String> {
        self.send_typed_cdp_in_frame(tab_id, method, params, session_id, None)
    }

    /// Plain-language reason why no live engine can serve requests right now, if any.
    pub fn engine_unavailable_error(&self) -> Option<String> {
        match self.status() {
            crate::installer::EngineStatus::Ready => None,
            crate::installer::EngineStatus::Unsupported => {
                Some("The browser isn't available on this platform yet in OpenCode (Rune)".to_owned())
            }
            crate::installer::EngineStatus::Failed(err) => Some(format!("Browser engine unavailable: {err}")),
            crate::installer::EngineStatus::NotInstalled
            | crate::installer::EngineStatus::Downloading { .. }
            | crate::installer::EngineStatus::Verifying
            | crate::installer::EngineStatus::Paused(_) => {
                Some("Browser engine isn't installed yet in OpenCode (Rune)".to_owned())
            }
            crate::installer::EngineStatus::Unchecked
            | crate::installer::EngineStatus::Installed
            | crate::installer::EngineStatus::Connecting => {
                Some("Browser engine is still starting; try again in a moment".to_owned())
            }
        }
    }

    /// As [`Self::send_typed_cdp`], naming the frame an element ref came from (`frame_id`), which
    /// the engine checks before the call and again on its reply.
    pub fn send_typed_cdp_in_frame(
        &mut self,
        tab_id: u64,
        method: impl Into<String>,
        params: serde_json::Value,
        session_id: Option<String>,
        frame_id: Option<String>,
    ) -> Result<u64, String> {
        if !self.is_connected() {
            return Err(self
                .engine_unavailable_error()
                .unwrap_or_else(|| "Browser engine is not connected.".to_owned()));
        }
        let method = method.into();
        crate::policy::check_typed_cdp(&method, &params, self.engine_policy())?;
        let request_id = self.next_req_id;
        self.next_req_id += 1;
        if self.engine_agent_tools() {
            self.send(crate::protocol::HostMsg::TypedCdpCall {
                tab_id,
                request_id,
                method,
                params,
                session_id,
                frame_id,
            });
            return Ok(request_id);
        }
        crate::policy::check_cdp(&method, &params, self.engine_policy())?;
        self.send(crate::protocol::HostMsg::CdpCall { tab_id, request_id, method, params, session_id });
        Ok(request_id)
    }

    /// The engine stages agent files for confined `UploadFiles` and `DropFiles` (`Ready.agent_files`).
    pub fn engine_agent_files(&self) -> bool {
        self.caps.agent_files()
    }

    /// The engine isolates traces to the committed main-frame renderer OS PID and holds one engine-wide trace lock (`Ready.trace_isolation`).
    pub fn engine_trace_isolation(&self) -> bool {
        self.caps.trace_isolation()
    }

    /// Sends confined `UploadFiles` for files staged in `<profile>/opencode-page-uploads/<tab_id>/`.
    pub fn upload_files(
        &mut self,
        tab_id: u64,
        backend_node_id: i64,
        files: Vec<String>,
        session_id: Option<String>,
        frame_id: Option<String>,
    ) -> Result<u64, String> {
        if !self.engine_agent_files() {
            return Err("File uploads require an updated browser engine.".into());
        }
        let request_id = self.next_req_id;
        self.next_req_id += 1;
        self.send(crate::protocol::HostMsg::UploadFiles {
            tab_id,
            request_id,
            backend_node_id,
            files,
            session_id,
            frame_id,
        });
        Ok(request_id)
    }

    /// Sends confined `DropFiles` at page point `(x, y)` for files staged like [`Self::upload_files`].
    pub fn drop_files(&mut self, tab_id: u64, x: f64, y: f64, files: Vec<String>) -> Result<u64, String> {
        if !self.engine_agent_files() {
            return Err("File drops require an updated browser engine.".into());
        }
        let request_id = self.next_req_id;
        self.next_req_id += 1;
        self.send(crate::protocol::HostMsg::DropFiles { tab_id, request_id, x, y, files });
        Ok(request_id)
    }

    /// The engine's profile folder holding `opencode-page-uploads/` (`OPENCODE_BROWSER_PROFILE`,
    /// else the configured profile, else the shared one).
    pub fn uploads_profile_dir(&self) -> Option<std::path::PathBuf> {
        #[cfg(feature = "engine")]
        {
            if let Some(p) = std::env::var_os(crate::profile::PROFILE_ENV).filter(|v| !v.is_empty()) {
                return Some(std::path::PathBuf::from(p));
            }
            Some(self.profile_dir.clone().unwrap_or_else(crate::profile::shared_profile_dir))
        }
        #[cfg(not(feature = "engine"))]
        {
            self.profile_dir.clone()
        }
    }

    /// Returns the currently registered loopback tunnel proxy for `server_id`, if any.
    pub fn remote_proxy(&self, server_id: &str) -> Option<&crate::protocol::RemoteProxyConfig> {
        self.remote_proxies.get(server_id.trim())
    }

    /// Drains `(tab_id, fatal_close)` for tabs closed by the engine (`EngineMsg::TabClosed`) so the
    /// desktop shell can prune `session_tabs`/strip and show a notice only on fatal proxy/context loss.
    pub fn drain_closed_tabs(&mut self) -> impl Iterator<Item = (u64, bool)> + '_ {
        self.closed_tabs.drain(..)
    }

    /// Hard reload bypassing cached files (`menu.hardReload` / `Ctrl+F5` / `Mod+Shift+R`).
    pub fn reload_ignore_cache(&mut self, tab_id: u64) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.prompts.on_user_nav();
        }
        self.send(crate::protocol::HostMsg::Reload { tab_id, ignore_cache: true });
    }

    /// Clears origin-scoped cache storage, service workers, and HTTP cache while keeping cookies
    /// (`site.clearCache`, "You stay signed in.").
    pub fn clear_site_cache(&mut self, tab_id: u64) -> Result<u64, String> {
        if !self.tabs.iter().any(|t| t.id == tab_id) {
            return Err(format!("No browser tab with tabID {tab_id}"));
        }
        if !self.engine_policy() {
            return Err("Clearing saved files requires an updated browser engine.".into());
        }
        let request_id = self.next_req_id;
        self.next_req_id += 1;
        self.send(crate::protocol::HostMsg::ClearSiteCache { tab_id, request_id });
        Ok(request_id)
    }

    pub fn send_cdp(
        &mut self,
        tab_id: u64,
        method: impl Into<String>,
        params: serde_json::Value,
        session_id: Option<String>,
    ) -> Result<u64, String> {
        if !self.is_connected() {
            return Err(self
                .engine_unavailable_error()
                .unwrap_or_else(|| "Browser engine is not connected.".to_owned()));
        }
        if session_id.is_some() {
            return Err("DevTools CdpCall does not permit targeting a child sessionId.".into());
        }
        if self.tabs.iter().find(|t| t.id == tab_id).is_some_and(|t| crate::policy::extension_origin(&t.url)) {
            return Err("DevTools calls are not permitted on extension pages.".into());
        }
        let method = method.into();
        crate::policy::check_cdp(&method, &params, self.engine_policy())?;
        let request_id = self.next_req_id;
        self.next_req_id += 1;
        self.send(crate::protocol::HostMsg::CdpCall { tab_id, request_id, method, params, session_id: None });
        Ok(request_id)
    }

    /// Starts or advances an in-page text search (`FindHandler`).
    /// `user_initiated` MUST be `true` ONLY when triggered directly by the user via the bundled
    /// built-in browser find bar (`Half::is_builtin("browser") && tool_sid.is_none()`).
    pub fn find(
        &mut self,
        tab_id: u64,
        query: &str,
        forward: bool,
        match_case: bool,
        find_next: bool,
        user_initiated: bool,
    ) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.find.step(FindEvent::Open);
            if t.find.query() != query {
                t.find.step(FindEvent::Query(query.to_owned()));
            }
            if !query.is_empty() {
                t.find.step(FindEvent::Issued);
            }
        }
        self.send(crate::protocol::HostMsg::Find {
            tab_id,
            query: query.to_owned(),
            forward,
            match_case,
            find_next,
            user_initiated,
        });
    }

    /// Ends in-page text search and clears match highlights.
    pub fn stop_find(&mut self, tab_id: u64, clear_selection: bool) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.find.step(FindEvent::Close);
        }
        self.send(crate::protocol::HostMsg::StopFind { tab_id, clear_selection });
    }

    pub fn has_context_menus(&self) -> bool {
        !self.context_menus.is_empty()
    }

    pub fn drain_context_menus(&mut self) -> impl Iterator<Item = (u64, crate::protocol::PageContextMenu)> + '_ {
        self.context_menus.drain(..)
    }

    pub fn run_context_menu_action(
        &mut self,
        tab_id: u64,
        id: u64,
        action: Option<crate::protocol::ContextMenuCommand>,
    ) {
        if matches!(
            action,
            Some(
                crate::protocol::ContextMenuCommand::Back
                    | crate::protocol::ContextMenuCommand::Forward
                    | crate::protocol::ContextMenuCommand::Reload
                    | crate::protocol::ContextMenuCommand::HardReload
            )
        ) && let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id)
        {
            t.prompts.on_user_nav();
        }
        self.send(crate::protocol::HostMsg::ContextMenuAction { tab_id, id, action });
    }

    pub fn has_diagnostics(&self) -> bool {
        !self.diagnostics.is_empty()
    }

    pub fn drain_diagnostics(&mut self) -> impl Iterator<Item = PageDiagnostic> + '_ {
        self.diagnostics.drain(..)
    }

    pub fn has_download_save_requests(&self) -> bool {
        !self.download_save_requests.is_empty()
    }

    pub fn pop_download_save_request(&mut self) -> Option<crate::protocol::DownloadSaveRequest> {
        self.download_save_requests.pop_front()
    }

    pub fn answer_download_save(&mut self, tab_id: u64, id: u64, path: Option<String>) {
        self.send(crate::protocol::HostMsg::AnswerDownloadSave { tab_id, id, path });
    }

    /// Cancels and removes all queued human Save dialogs belonging to `tab_id`.
    pub(crate) fn cancel_download_save_requests(&mut self, tab_id: u64) {
        let mut cancel_ids = Vec::new();
        self.download_save_requests.retain(|r| {
            if r.tab_id == tab_id {
                cancel_ids.push(r.id);
                false
            } else {
                true
            }
        });
        for req_id in cancel_ids {
            self.send(crate::protocol::HostMsg::AnswerDownloadSave { tab_id, id: req_id, path: None });
        }
    }

    /// Confines agent-readable downloads to the exact per-context staging root owned by this app:
    /// - `Default` tabs: `<profile>/opencode-page-downloads/<tab_id>/<file_id>/<file>` (or throwaway
    ///   `<profile>-throwaway/pid-*/opencode-page-downloads/<tab_id>/<file_id>/<file>`).
    /// - Isolated (`RemoteServer` / `Private`) tabs:
    ///   `<profile>-isolated-downloads/pid-<digits>/<tab_id>/<file_id>/<file>` (strictly off `<profile>`).
    /// Rejects non-`agent_driven` tabs, `Preview`/`Artifact` tabs, symlinks/reparse points, and
    /// any path outside the tab's own context staging directory.
    pub fn download_path(&self, tab_id: u64, file: &crate::protocol::DownloadFile) -> Option<std::path::PathBuf> {
        #[cfg(feature = "engine")]
        {
            const DOWNLOADS_DIR: &str = "opencode-page-downloads";
            let tab = self.tabs.iter().find(|t| t.id == tab_id)?;
            if !tab.prompts.agent_driven
                || tab.preview.is_some()
                || matches!(
                    tab.context,
                    crate::protocol::ContextKind::Preview { .. } | crate::protocol::ContextKind::Artifact { .. }
                )
            {
                return None;
            }
            let lmeta = std::fs::symlink_metadata(&file.path).ok()?;
            if !lmeta.is_file() || is_reparse_or_symlink(&lmeta) {
                return None;
            }
            let profile = std::fs::canonicalize(crate::profile::for_spawn(self.profile_dir.as_deref())?).ok()?;
            let path = std::fs::canonicalize(&file.path).ok()?;
            let folder = path.parent()?;
            let tab_dir = folder.parent()?;
            let dir = tab_dir.parent()?;
            let root = dir.parent()?;
            if folder.file_name()? != file.id.as_str()
                || tab_dir.file_name()? != tab_id.to_string().as_str()
                || !path.is_file()
            {
                return None;
            }
            let profile_name = profile.file_name()?.to_string_lossy();
            let ours = if tab.context.is_isolated() {
                let iso_name = format!("{profile_name}-isolated-downloads");
                let is_pid = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_prefix("pid-"))
                    .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
                is_pid
                    && root.file_name().map(|n| n.to_string_lossy()) == Some(iso_name.into())
                    && root.parent() == profile.parent()
            } else {
                let throwaway = format!("{profile_name}-throwaway");
                dir.file_name()? == DOWNLOADS_DIR
                    && (root == profile
                        || (root.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy())
                            == Some(throwaway.into())
                            && root.parent()?.parent() == profile.parent()))
            };
            ours.then_some(path)
        }
        #[cfg(not(feature = "engine"))]
        {
            let _ = (tab_id, file);
            None
        }
    }
}

#[cfg(feature = "engine")]
fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if (meta.file_attributes() & 0x0400) != 0 {
            return true;
        }
    }
    false
}
