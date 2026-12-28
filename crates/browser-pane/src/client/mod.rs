//! Sidecar connection and multi-tab state, including the Rune frame handle for each tab.

mod input;

mod navigation;
mod pending;
mod snapshots;

mod poll;
mod residency;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use rune::{Ime, Key, KeyEvent, Waker};
use serde_json::Value;

use crate::address::resolve_address;
use crate::frame::{self, TabSurface};
use crate::installer::EngineStatus;
use crate::keys::{is_shell_shortcut, named_key_str, page_zoom_dir};
#[cfg(all(feature = "engine", target_os = "macos"))]
use crate::mach_pipe::MachReceiver;
#[cfg(feature = "engine")]
use crate::machine::UpdateCheck;
use crate::machine::{EngineCaps, EngineEffect, EngineEvent, SharedEngine};
use crate::protocol::{CursorKind, DownloadFile, EngineMsg, HostMsg, PickedElement, TabSnapshot, pack_mods};
use crate::site_zoom::{SiteZoom, site_of};

#[derive(Clone, Debug)]
pub struct BrowserTab {
    pub device: Option<crate::device::Device>,
    pub id: u64,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub audible: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    pub cursor: CursorKind,
    /// Wheel-scroll cursor deferral state machine (avoids full-window UI rebuilds on scroll).
    pub(crate) scroll_cursor: crate::scroll_cursor::ScrollCursor,
    /// Why the page shows no document (`TabSnapshot::load_error`).
    pub load_error: Option<String>,
    /// Site favicon as a bounded `data:image/png;base64,...` data URL (`UP-109` `#65094`).
    pub favicon: Option<String>,
    /// Set on isolated `oc-preview://` tabs so chrome renders them as previews.
    pub preview: Option<crate::protocol::PreviewKindTag>,
    /// Live preview grant specification (reused across reconnects & remote/artifact proxy validation).
    pub preview_spec: Option<crate::protocol::PreviewSpec>,
    /// Why the last navigation on this page was refused while keeping the document (`policy::Refusal`).
    pub refusal: Option<String>,
    /// Count of refused navigations on this page, so repeated refusals end the address field's hold.
    pub rejected: u64,
    pub inspecting: bool,
    /// What the page downloaded, oldest first (`DownloadFile`), for the agent's tools.
    pub files: Vec<DownloadFile>,
    /// Page dialogs, permissions, HTTP auth, and blocked pop-up state (`prompts`).
    pub prompts: crate::prompts::TabPromptState,
    /// Per-tab in-page search state (`find.rs`).
    pub find: crate::find::FindState,
    pub surface: TabSurface,
    /// Surface layout origin in zoomed window points (for anchoring page context menus).
    pub surface_origin: (f32, f32),
    pub view_zoom: f32,
    /// Storage/cookie/extension isolation context (`Default`, `Preview`, `Artifact`, `Private`, or `RemoteServer`).
    pub context: crate::protocol::ContextKind,
    /// User-opened tab allowed to host loaded `chrome-extension://` pages (never agent/isolated).
    pub allow_extension_pages: bool,
    pub(crate) file_roots: Vec<String>,
    pub(crate) viewport_pt: (f32, f32),
    pub(crate) scale: f32,
    pub(crate) sent_resize: Option<(f32, f32, f32)>,
    /// Whether this tab has an open (or queued) backing tab in the engine (`false` for fail-closed
    /// unproxied/unsupported/refused-open tabs so subsequent `navigate` promotes cleanly).
    pub(crate) has_engine_tab: bool,
    /// True once the engine has emitted at least one `TabUpdate`/`TabList` snapshot for this tab.
    pub(crate) engine_confirmed: bool,
    /// Explicit residency phase (`Active`, `Hidden`, `Frozen`, `Hibernated`, `Waking`).
    pub(crate) residency: crate::residency::TabResidency,
}

impl BrowserTab {
    /// Whether this tab currently has a live (or queued) backing tab in the engine.
    pub fn has_engine_tab(&self) -> bool {
        self.has_engine_tab
    }

    /// Whether the engine has emitted at least one `TabUpdate`/`TabList` snapshot for this tab.
    pub fn engine_confirmed(&self) -> bool {
        self.engine_confirmed
    }

    /// Current explicit residency phase (mutated exclusively via `residency::step`).
    pub fn residency(&self) -> crate::residency::TabResidency {
        self.residency
    }

    /// The pixel size the engine renders this tab's frames at: its viewport in whole points (the
    /// engine's view rect) times its scale.
    pub fn frame_px(&self) -> (u32, u32) {
        let px = |pt: f32| (pt.round().max(1.0) * self.scale).ceil() as u32;
        (px(self.viewport_pt.0), px(self.viewport_pt.1))
    }

    /// Active `(emulation_scale, is_mobile)` for pointer resolution (`chromium.ts:2486-2499`).
    pub fn emulation_info(&self) -> (f64, bool) {
        self.device.as_ref().map_or((1.0, false), |d| {
            (
                f64::from(d.fit([self.viewport_pt.0, self.viewport_pt.1])).clamp(0.25, 4.0),
                d.profile != crate::device::Profile::Desktop,
            )
        })
    }
}

/// A tab's downloads at most (the engine's `downloads::MAX_TAB_FILES`).
pub const MAX_TAB_FILES: usize = 64;

/// One DevTools Protocol event forwarded from the browser engine (`EngineMsg::CdpEvent`).
#[derive(Clone, Debug)]
pub struct CdpEvent {
    pub tab_id: u64,
    pub method: String,
    pub params: Value,
    pub session_id: Option<String>,
}

/// Bounded queue capacity for unconsumed CDP events so diagnostics never grow unboundedly.
const MAX_QUEUED_CDP_EVENTS: usize = 2_048;

#[cfg(target_os = "linux")]
fn host_is_wayland() -> bool {
    if std::env::var_os("WINIT_UNIX_BACKEND").is_some_and(|v| v.eq_ignore_ascii_case("x11")) {
        return false;
    }
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WAYLAND_SOCKET").is_some_and(|v| !v.is_empty())
}

/// Result of forwarding a keyboard event to a browser tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyForward {
    /// Not handled by the browser surface (e.g. a shell shortcut or blocked by a modal).
    Ignored,
    /// Sent directly to the browser engine; no Rune view state changed (`tx.live_only()`).
    Forwarded,
    /// Mutated browser-pane UI state (zoom, inspect, reload); requires a Rune view commit.
    StateChanged,
    /// Paste should read Rune's host clipboard and send `HostMsg::PasteText` (#1308).
    PasteHost,
}

pub struct BrowserHost {
    pub(crate) tabs: Vec<BrowserTab>,
    pub(crate) focused_tab: Option<u64>,
    pub(crate) visible_tabs: Vec<u64>,
    pub(crate) unthrottled_tabs: HashSet<u64>,
    pub(crate) retained_hidden: VecDeque<u64>,
    pub(crate) surfaces: Arc<Mutex<HashMap<u64, TabSurface>>>,
    #[cfg(all(feature = "engine", target_os = "linux"))]
    pub(crate) dmabuf_pools: Arc<Mutex<Option<Arc<Mutex<crate::dmabuf::Pools>>>>>,
    /// Shared sidecar connection state (`generation`, `status`, `outbox`, child PID, and early opens).
    pub(crate) shared: Arc<Mutex<SharedEngine>>,
    /// Status last observed by `poll()`, for change detection in `quiet()` and `poll()`.
    pub(crate) last_polled_status: EngineStatus,
    #[cfg_attr(not(feature = "engine"), allow(dead_code))]
    pub(crate) inbox_tx: Sender<EngineMsg>,
    inbox_rx: Receiver<EngineMsg>,
    /// Messages quiet read off the inbox, which poll handles first.
    held: std::cell::RefCell<std::collections::VecDeque<EngineMsg>>,
    pub(crate) waker: Option<Waker>,
    /// What the engine's messages wake, when the app gave one (set_message_waker).
    pub(crate) message_waker: Option<Waker>,
    shell_shortcut: Option<fn(&KeyEvent) -> bool>,
    pub(crate) socket_override: Option<PathBuf>,
    #[cfg_attr(not(feature = "engine"), allow(dead_code))]
    pub(crate) profile_dir: Option<PathBuf>,
    /// Capabilities advertised by the running (or last run) engine's `Ready`.
    pub(crate) caps: EngineCaps,
    next_tab_id: u64,
    pub(crate) next_req_id: u64,
    pub(crate) pending_opens: Vec<(u64, String)>,
    pub(crate) preview_fetches: Vec<crate::preview::PreviewFetchRequest>,
    /// Shared outbox back-pressure budget for streaming `HostMsg::PreviewResponseChunk` frames.
    pub(crate) preview_chunk_budget: Arc<crate::preview::PreviewChunkBudget>,
    /// Local preview tabs that waited for `Ready` on an older engine (`!Ready.preview`): the host
    /// closes the pending browser tab and opens the file in the Files source viewer ("show source").
    pub(crate) unsupported_local_previews: Vec<(u64, String)>,
    /// Expected `TabClosed` acks from `reopen_tab_as_{web,preview}` so reopening a tab in a
    /// different isolation context does not delete its `BrowserTab` entry or `TabSurface`.
    pub(crate) reopening_tabs: HashMap<u64, u32>,
    pub(crate) cdp_responses: HashMap<u64, Result<Value, Value>>,
    pub(crate) cdp_response_order: VecDeque<u64>,
    pub(crate) cancelled_cdp: VecDeque<u64>,
    pub(crate) cdp_events: VecDeque<CdpEvent>,
    picked: VecDeque<PickedElement>,
    pub(crate) popup_opens: VecDeque<crate::prompts::PopupRequest>,
    /// The person's Copy image results (`Ok(png_b64)` or `Err(reason)`), drained by the app.
    pub(crate) copied_images: VecDeque<Result<String, String>>,
    /// Host-bridged text copy/cut results, drained by the app for its clipboard (#1308).
    pub(crate) copied_texts: VecDeque<String>,
    /// Tabs whose first navigation became the person's download, now placed: drained by the app.
    pub(crate) download_only_tabs: VecDeque<u64>,
    pub(crate) app_links: VecDeque<(u64, String)>,
    pub(crate) context_menus: VecDeque<(u64, crate::protocol::PageContextMenu)>,
    pub(crate) download_save_requests: VecDeque<crate::protocol::DownloadSaveRequest>,
    pub(crate) diagnostics: VecDeque<crate::find::PageDiagnostic>,
    pub(crate) profile_events: VecDeque<crate::cookies::ProfileEvent>,
    pub(crate) share_sign_ins: bool,
    /// Tab IDs closed by the engine (`EngineMsg::TabClosed`) paired with `fatal_close` (`true` only
    /// on unrecoverable proxy/context failure, never explicit `DropContext` of a suspended tab).
    pub(crate) closed_tabs: VecDeque<(u64, bool)>,
    /// Live loopback tunnel proxy configs registered per remote server identity (`ServerKey::as_str()`).
    pub(crate) remote_proxies: HashMap<String, crate::protocol::RemoteProxyConfig>,
    pub(crate) site_permissions: crate::prompts::SitePermissions,
    pub(crate) site_zoom: SiteZoom,
    pub(crate) keep_engine: bool,
    /// The scheme pages draw in: 0 not given yet, 1 light, 2 dark.
    color_scheme: std::sync::atomic::AtomicU8,
    /// Target OSR frame rate matching the window's display refresh rate in Hz (0 = not given yet).
    display_fps: std::sync::atomic::AtomicU32,
    /// The last laid-out page size, so a new tab opens at it instead of 800 × 600 and a resize.
    pub(crate) last_viewport: ((f32, f32), f32),
    #[cfg(all(feature = "engine", target_os = "macos"))]
    pub(crate) mach: Option<MachReceiver>,
    /// The engine download job, background or asked for: the process's one, which every
    /// window's host shares.
    #[cfg(feature = "engine")]
    pub(crate) prefetch: Arc<crate::prefetch::Prefetch>,
    /// Whether this run looked for a newer engine yet (`check_for_update_once`).
    #[cfg(feature = "engine")]
    pub(crate) update_check: UpdateCheck,
    /// Tabs opened so far, and `prepare` calls: an engine started for a page that didn't come
    /// stops once its hold ends with neither changed.
    pub(crate) opened: Arc<std::sync::atomic::AtomicU64>,
    #[cfg(feature = "engine")]
    pub(crate) prepared: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) extensions: crate::extensions::BrowserExtensionsState,
    /// Per-tab `(last_engine_favicon, url -> favicon)` cache (bounded to 32 URLs/tab) so same-origin
    /// bfcache Back/Forward restores each page's icon when CEF omits `on_favicon_urlchange`.
    pub(crate) tab_favicons: HashMap<u64, (Option<String>, HashMap<String, String>)>,
    /// Extension wake requests (`EngineMsg::ExtensionWakeTab`) drained by desktop's `poll_browser`.
    pub(crate) pending_ext_wakes: VecDeque<crate::residency::ExtensionWakeRequest>,
}

impl Default for BrowserHost {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserHost {
    pub fn new() -> Self {
        let (inbox_tx, inbox_rx) = mpsc::channel();
        let initial_status = Self::initial_status();
        Self {
            tabs: Vec::new(),
            focused_tab: None,
            visible_tabs: Vec::new(),
            unthrottled_tabs: HashSet::new(),
            retained_hidden: VecDeque::new(),
            surfaces: Arc::new(Mutex::new(HashMap::new())),
            #[cfg(all(feature = "engine", target_os = "linux"))]
            dmabuf_pools: Arc::new(Mutex::new(None)),
            last_polled_status: initial_status.clone(),
            shared: Arc::new(Mutex::new(SharedEngine::new(initial_status))),
            inbox_tx,
            inbox_rx,
            held: Default::default(),
            waker: None,
            message_waker: None,
            shell_shortcut: None,
            socket_override: None,
            profile_dir: None,
            caps: EngineCaps::Unknown,
            next_tab_id: 1,
            next_req_id: 1,
            pending_opens: Vec::new(),
            preview_fetches: Vec::new(),
            preview_chunk_budget: Arc::default(),
            unsupported_local_previews: Vec::new(),
            reopening_tabs: HashMap::new(),
            cdp_responses: HashMap::new(),
            cdp_response_order: VecDeque::new(),
            cancelled_cdp: VecDeque::new(),
            cdp_events: VecDeque::new(),
            picked: VecDeque::new(),
            popup_opens: VecDeque::new(),
            copied_images: VecDeque::new(),
            copied_texts: VecDeque::new(),
            download_only_tabs: VecDeque::new(),
            app_links: VecDeque::new(),
            context_menus: VecDeque::new(),
            download_save_requests: VecDeque::new(),
            diagnostics: VecDeque::new(),
            profile_events: VecDeque::new(),
            share_sign_ins: false,
            closed_tabs: VecDeque::new(),
            remote_proxies: HashMap::new(),
            site_permissions: crate::prompts::SitePermissions::default(),
            site_zoom: SiteZoom::default(),
            keep_engine: false,
            color_scheme: std::sync::atomic::AtomicU8::new(0),
            display_fps: std::sync::atomic::AtomicU32::new(0),
            last_viewport: ((800.0, 600.0), 2.0),
            #[cfg(all(feature = "engine", target_os = "macos"))]
            mach: None,
            #[cfg(feature = "engine")]
            prefetch: crate::prefetch::Prefetch::global(),
            #[cfg(feature = "engine")]
            update_check: UpdateCheck::Pending,
            opened: Arc::default(),
            #[cfg(feature = "engine")]
            prepared: Arc::default(),
            extensions: Default::default(),
            tab_favicons: HashMap::new(),
            pending_ext_wakes: VecDeque::new(),
        }
    }

    /// Remembers each site's page zoom in `store` (the app's, as JSON text) and opens its pages at it again.
    pub fn remember_site_zoom(&mut self, store: crate::ZoomStore) {
        self.site_zoom = SiteZoom::remember(store);
    }

    /// Pages draw in the app's scheme (light or dark); the engine hears of it once it's up and at
    /// each change. Cheap to call every frame.
    pub fn set_color_scheme(&self, dark: bool) {
        let want = if dark { 2 } else { 1 };
        if self.color_scheme.swap(want, std::sync::atomic::Ordering::Relaxed) != want {
            self.send(HostMsg::SetColorScheme { dark });
        }
    }

    /// Matches off-screen browser rendering to the window's display refresh rate (60..=240 Hz).
    pub fn set_display_hz(&self, hz: f64) {
        if !hz.is_finite() || hz < 30.0 {
            return;
        }
        let fps = (hz.round() as u32).clamp(60, 240);
        if self.display_fps.swap(fps, std::sync::atomic::Ordering::Relaxed) != fps {
            self.send(HostMsg::SetFrameRate { fps });
        }
    }

    /// Notes active wheel scrolling on `tab_id` so cursor-only `TabUpdate`s defer until settle.
    pub(crate) fn note_wheel_scroll(&mut self, tab_id: u64) {
        let now = rune::time::Instant::now();
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.scroll_cursor.step(crate::scroll_cursor::ScrollCursorEvent::Wheel { now });
        }
    }

    /// Earliest deadline at which a deferred scroll-time cursor must settle (used by `browser_waker`
    /// to arm `tx.wake_after` when `poll()` returns `false`).
    pub fn scroll_cursor_wake_at(&self) -> Option<rune::time::Instant> {
        self.tabs.iter().filter_map(|t| t.scroll_cursor.wake_at()).min()
    }

    /// Leaves the engine running when the last tab closes, so the next page skips its start and
    /// reuses its warm connections; the engine still quits on its own after a minute with no tabs.
    pub fn set_keep_engine(&mut self, keep: bool) {
        self.keep_engine = keep;
    }

    /// Keeps the engine's cookies and sign-ins in `dir` instead of this app's own profile
    /// (`OPENCODE_BROWSER_PROFILE` in the environment still wins). Takes effect at the next spawn.
    /// The engine that runs (or last ran) keeps a page's downloads, for the agent's tools.
    pub fn engine_downloads(&self) -> bool {
        self.caps.downloads()
    }

    pub fn engine_policy(&self) -> bool {
        self.caps.policy()
    }

    /// Whether the connected engine has completed `EngineMsg::Ready` capability handshake.
    /// Returns `false` while disconnected OR still in `Connecting` before `Ready` arrives.
    pub fn engine_caps_known(&self) -> bool {
        !matches!(self.caps, EngineCaps::Unknown)
    }

    /// Whether the connected engine serves isolated `oc-preview://` tabs.
    pub fn engine_preview(&self) -> bool {
        self.caps.preview()
    }

    pub fn set_profile_dir(&mut self, dir: PathBuf) {
        self.profile_dir = Some(dir);
    }

    /// Marks a mock tab loading or done (stories and tests).
    pub fn set_mock_loading(&mut self, id: u64, loading: bool) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            t.loading = loading;
        }
    }

    pub fn set_shell_shortcut(&mut self, check: fn(&KeyEvent) -> bool) {
        self.shell_shortcut = Some(check);
    }

    /// Whether browser text Copy/Cut/Paste should route through Rune's host clipboard instead of
    /// CEF's native clipboard. Active on Linux when Rune runs on Wayland while CEF runs under X11
    /// Ozone (XWayland), where CEF touching the X11 clipboard breaks the Wayland host clipboard
    /// until a window focus cycle (#1308).
    pub fn uses_host_clipboard(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            host_is_wayland() && self.caps.host_clipboard() && self.caps.x11_clipboard()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    /// Sends plain text read from Rune's host clipboard to `tab_id` without reading CEF's clipboard.
    pub fn paste_host_clipboard(&mut self, tab_id: u64, text: &str) {
        let known = self.tabs.iter().any(|t| t.id == tab_id) || self.popup_tab_id() == Some(tab_id);
        if text.is_empty() || !known {
            return;
        }
        self.send(HostMsg::PasteText { tab_id, text: text.to_owned() });
    }

    /// Whether this build has any way to run an engine: a download source, a trust rule for an
    /// installed version, or an explicit engine/socket override in the environment.
    pub fn engine_configured() -> bool {
        #[cfg(feature = "engine")]
        {
            let set = |k| crate::installer::dev_override(k).is_some();
            crate::source::configured()
                || crate::source::has_trust()
                || set("OPENCODE_BROWSER_ENGINE_BIN")
                || set("OPENCODE_BROWSER_ENGINE_APP")
                || set("OPENCODE_BROWSER_SOCKET")
        }
        #[cfg(not(feature = "engine"))]
        {
            false
        }
    }

    /// Without the engine there is nothing to fetch (`EngineStatus::Unsupported` already).
    #[cfg(not(feature = "engine"))]
    pub fn fetch_in_background(&self) {}

    #[cfg(not(feature = "engine"))]
    pub fn network_changed(&self) {}

    pub fn with_socket(socket: PathBuf) -> Self {
        let mut h = Self::new();
        h.socket_override = Some(socket);
        #[cfg(feature = "engine")]
        {
            h.last_polled_status = EngineStatus::Unchecked;
            h.shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .step(EngineEvent::MockStatus(EngineStatus::Unchecked));
        }
        h
    }

    pub fn has_socket_override(&self) -> bool {
        self.socket_override.is_some()
    }

    pub fn has_live_sidecar(&self) -> bool {
        self.is_connected()
    }

    pub fn set_waker(&mut self, waker: Waker) {
        for tab in &self.tabs {
            frame::wake_window(&tab.surface, &waker);
        }
        if let crate::extensions::PopupState::Open { surface, .. } = &self.extensions.popup {
            frame::wake_window(surface, &waker);
        }
        self.waker = Some(waker);
    }

    /// What an engine started from now on wakes when a message arrives, instead of the window's
    /// waker: the app reads it and steps what waits on it at once, with no frame unless the pane
    /// changed. Pages' frames still wake the window (set_waker).
    pub fn set_message_waker(&mut self, waker: Waker) {
        self.message_waker = Some(waker);
    }

    /// The engine messages' waker (set_message_waker), else the window's.
    pub fn message_waker(&self) -> Option<Waker> {
        self.message_waker.clone().or_else(|| self.waker.clone())
    }

    pub fn status(&self) -> EngineStatus {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).status()
    }

    pub fn tabs(&self) -> &[BrowserTab] {
        &self.tabs
    }

    pub fn focused_tab(&self) -> Option<&BrowserTab> {
        let id = self.focused_tab?;
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn focused_tab_id(&self) -> Option<u64> {
        self.focused_tab
    }

    pub fn tab(&self, id: u64) -> Option<&BrowserTab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn open_tab(&mut self, raw_url: &str) -> u64 {
        self.open_tab_with_context(raw_url, Vec::new(), crate::protocol::ContextKind::Default, true, false)
    }

    pub fn open_tab_with_roots(&mut self, raw_url: &str, file_roots: Vec<String>, from_address: bool) -> u64 {
        self.open_tab_with_context(raw_url, file_roots, crate::protocol::ContextKind::Default, from_address, false)
    }

    pub fn open_tab_with_context(
        &mut self,
        raw_url: &str,
        file_roots: Vec<String>,
        context: crate::protocol::ContextKind,
        from_address: bool,
        agent_driven: bool,
    ) -> u64 {
        self.open_tab_full(raw_url, file_roots, context, from_address, agent_driven, false, None)
    }

    pub fn set_tab_policy(&mut self, tab_id: u64, _file_roots: Vec<String>) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id)
            && !t.file_roots.is_empty()
        {
            t.file_roots.clear();
            if self.is_connected() && self.engine_policy() {
                self.send(HostMsg::SetTabPolicy { tab_id, file_roots: Vec::new() });
            }
        }
    }

    pub fn focus_tab(&mut self, id: u64) {
        if self.tabs.iter().any(|t| t.id == id) {
            if self.focused_tab != Some(id) {
                self.close_extension_popup();
                self.rearm_tab_prompts(id);
            }
            self.focused_tab = Some(id);
            self.send(HostMsg::FocusTab { tab_id: id });
        }
    }

    pub fn close_tab(&mut self, id: u64) {
        self.preview_chunk_budget.cancel_tab(id);
        self.tab_favicons.remove(&id);
        self.visible_tabs.retain(|&x| x != id);
        self.unthrottled_tabs.remove(&id);
        self.retained_hidden.retain(|&x| x != id);
        self.close_dmabuf_pool(id);
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            let removed = self.tabs.remove(pos);
            removed.surface.clear();
            self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
            self.pending_opens.retain(|(tid, _)| *tid != id);
            self.on_tab_closed_extensions(id);
            self.cancel_download_save_requests(id);
            self.send(HostMsg::CloseTab { tab_id: id });
            if self.focused_tab == Some(id) {
                self.focused_tab =
                    if self.tabs.is_empty() { None } else { Some(self.tabs[pos.min(self.tabs.len() - 1)].id) };
                if let Some(next_id) = self.focused_tab
                    && self.tabs.iter().any(|t| t.id == next_id && t.has_engine_tab)
                {
                    self.send(HostMsg::FocusTab { tab_id: next_id });
                }
            }
            self.sync_has_tabs();
            if self.tabs.is_empty() && !self.keep_engine {
                self.shutdown_sidecar();
            }
        }
    }

    pub(crate) fn has_engine_tabs(&self) -> bool {
        self.tabs.iter().any(|t| t.has_engine_tab)
    }

    pub(crate) fn sync_has_tabs(&self) {
        #[cfg(feature = "engine")]
        self.shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .step(EngineEvent::SetHasTabs(self.has_engine_tabs()));
    }

    pub(crate) fn clear_stale_fault_if_empty(&self) {
        #[cfg(feature = "engine")]
        if !self.has_engine_tabs() {
            self.clear_stale_fault();
        }
    }

    pub(crate) fn clear_stale_fault(&self) {
        #[cfg(feature = "engine")]
        {
            let effect = self.shared.lock().unwrap_or_else(PoisonError::into_inner).step(EngineEvent::ClearStaleFault);
            if let EngineEffect::EndHung { kill_pid, sock, outbox } = effect {
                if let Some(pid) = kill_pid {
                    crate::transport::kill_pid(pid);
                }
                if let Some(tx) = outbox {
                    tx.send(HostMsg::Shutdown).ok();
                }
                if let Some(sock) = sock.or_else(|| self.engine_socket().ok()) {
                    std::fs::remove_file(sock).ok();
                }
            }
        }
    }

    pub(crate) fn note_tab_confirmed(&self) {
        #[cfg(feature = "engine")]
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).step(EngineEvent::TabConfirmed);
    }

    /// Builds a focusable Rune `El` displaying `tab_id`'s zero-copy `NativeSurface` and forwarding
    /// layout resizes, pointer clicks/drags/wheel, cursor shapes, and non-shell keys.
    pub fn shutdown_sidecar(&mut self) {
        self.close_extension_popup();
        let effect = self.shared.lock().unwrap_or_else(PoisonError::into_inner).step(EngineEvent::Shutdown);
        #[cfg(feature = "engine")]
        {
            let active_sock = match &effect {
                EngineEffect::Shutdown { sock, .. } => sock.clone(),
                _ => None,
            };
            if let Some(sock) = active_sock.or_else(|| self.engine_socket().ok()) {
                std::fs::remove_file(sock).ok();
            }
        }
        if let EngineEffect::Shutdown { outbox: Some(tx), .. } = effect {
            tx.send(HostMsg::Shutdown).ok();
        }
    }

    pub(crate) fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).is_connected()
    }

    pub(crate) fn send(&self, msg: HostMsg) {
        if let Some(tx) = self.shared.lock().unwrap_or_else(PoisonError::into_inner).outbox() {
            tx.send(msg).ok();
        }
    }
}

#[cfg(not(feature = "engine"))]
impl BrowserHost {
    pub(crate) fn initial_status() -> EngineStatus {
        EngineStatus::Unsupported
    }

    /// No engine runs on this platform yet: tabs stay mock-only and the status stays as it is.
    pub fn start_install(&mut self) {}

    pub(crate) fn ensure_connected(&mut self) {}

    pub fn prepare(&mut self, _hold: std::time::Duration) {}
}
