//! Multi-tab CEF OSR manager inside the sidecar process.

mod dispatch;
mod open;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cef::{
    Browser, BrowserHost, CefString, ImplBrowser, ImplBrowserHost, ImplFrame, MouseButtonType, MouseEvent,
    PaintElementType, Registration, RequestContext, WindowInfo, sys,
};
use serde_json::{Value, json};

pub use crate::cef_runtime::CefRuntime;
use crate::handlers::{
    CdpPending, FrameRing, PendingClear, TabCdpObserver, TabDisplayHandler, TabExtPolicy, TabLoadHandler,
    TabRenderHandler, TabRequestHandler, ViewRectState, cef_mods, event_flag,
};
use crate::keys::send_key;
use crate::preview::{PreviewGrant, PreviewRegistry};
use crate::tab_client::SidecarTabClient;
use crate::wire::{CursorKind, EngineMsg, HostMsg, PointerBtn, PreviewSpec, TabSnapshot};

/// Opaque page background (ARGB) for pages that specify none. macOS uses Rune's dark base.
const BASE_COLOR: u32 = if cfg!(target_os = "macos") { 0xFF11_1318 } else { 0xFFFF_FFFF };

pub(crate) struct ManagedTab {
    pub(crate) browser: Browser,
    pub(crate) host: BrowserHost,
    file_roots: Arc<Mutex<Vec<String>>>,
    allowed_ext_ids: Arc<Mutex<Vec<String>>>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    allow_extension_pages: bool,
    pub(crate) isolated: bool,
    pub(crate) is_popup: bool,
    pub(crate) preview: Option<Arc<PreviewGrant>>,
    #[cfg(target_os = "linux")]
    preview_spec: Option<PreviewSpec>,
    pub(super) view_state: Arc<Mutex<ViewRectState>>,
    pub(crate) snap: Arc<Mutex<TabSnapshot>>,
    pub(crate) cdp_id_map: Arc<Mutex<HashMap<i32, CdpPending>>>,
    pub(crate) cdp_ledger: Arc<Mutex<crate::cdp_ledger::EngineCdpLedger>>,
    pub(crate) passkeys: Arc<crate::passkeys::TabPasskeyGate>,
    pub(crate) media_gate: Arc<crate::media_gate::TabMediaGate>,
    pub(crate) notification_gate: Arc<crate::notification_gate::TabNotificationGate>,
    pub(crate) clipboard_gate: Arc<crate::clipboard_gate::TabClipboardGate>,
    pub(crate) input_guard: Arc<Mutex<crate::input_guard::InputGuard>>,
    pub(crate) emulation_scale: Arc<std::sync::atomic::AtomicU32>,
    internal_picked: Arc<Mutex<Vec<i64>>>,
    pending_clears: Arc<Mutex<Vec<PendingClear>>>,
    pub(crate) prompts: Arc<crate::prompts::TabPrompts>,
    menu: Arc<crate::menu::TabMenuState>,
    download_gen: u64,
    /// Download generations carried over from prior hibernation cycles so real `CloseTab` cleans them up.
    prior_download_gens: Vec<u64>,
    download_alive: Arc<AtomicBool>,
    context: crate::wire::ContextKind,
    /// Last seen `loading`, so a finished load marks its side of the cookie mirror dirty.
    last_loading: bool,
    generation: u64,
    deferred_initial: Arc<AtomicBool>,
    _cdp_reg: Option<Registration>,
    held_buttons: u32,
    pub(crate) render_mode: lifecycle::TabRenderMode,
    pub(crate) awake: Arc<AtomicBool>,
    /// Linux: whether it's currently visible in a desktop pane, to reopen it so on transport reset.
    #[cfg(target_os = "linux")]
    shown: bool,
    frames: FrameRing,
    pub(crate) screen_info_sync: crate::frame_crop::ScreenInfoSync,
}

pub struct EngineManager {
    tabs: HashMap<u64, ManagedTab>,
    /// Preserved download generations for hibernated tabs until woken or permanently closed.
    hibernated_downloads: HashMap<u64, Vec<u64>>,
    visible_tabs: HashSet<u64>,
    unthrottled_tabs: HashSet<u64>,
    focused_tab: Option<u64>,
    lifecycle_mode: lifecycle::LifecycleMode,
    mach_port: Arc<AtomicU32>,
    out_tx: crate::output::Output,
    events: std::sync::mpsc::Sender<crate::Event>,
    extensions: Option<crate::extensions::ExtensionHost>,
    rejected_exts: Vec<String>,
    app_handles_ext_tabs: bool,
    next_ext_open_req: u64,
    pending_ext_opens: HashMap<u64, (String, i64, String)>,
    unmanaged_ext_tabs: usize,
    seed_probe: Option<BrowserHost>,
    next_ext_tab_id: u64,
    pub(super) next_cdp_id: Arc<AtomicI32>,
    next_eref: u64,
    /// Agent commands waiting, in arrival order, for their tab's `WebAuthn.enable` reply.
    passkey_held: Vec<HostMsg>,
    default_locked: bool, // `context::lock_chrome_services` held on `Default`
    pub(super) ext_clipboard_write_ids: Arc<Mutex<std::collections::HashSet<String>>>,
    pub(super) registered_ext_ids: Arc<Mutex<std::collections::HashSet<String>>>,
    /// The app's scheme, once it said (`HostMsg::SetColorScheme`).
    dark: Option<bool>,
    /// The user's home directory, for filtering overly broad workspace `file_roots`.
    home: Option<String>,
    /// The pages' downloads, in the profile's `opencode-page-downloads` folder.
    downloads: Arc<crate::downloads::Downloads>,
    /// Engine profile directory holding `opencode-page-downloads` and `opencode-page-uploads`.
    profile_dir: std::path::PathBuf,
    /// Shared prompt-handling toggle (`Hello.prompts`) and monotonic ID counter.
    prompt_shared: crate::prompts::PromptShared,
    /// Tracks persistent `"Always"` and per-tab `"Allow this time"` site permissions.
    permissions: Arc<crate::permissions::PermissionTracker>,
    /// Isolated `oc-preview://` grant & async remote/artifact proxy registry.
    previews: Arc<PreviewRegistry>,
    /// Shared pool of isolated `CefRequestContext`s for previews and remote servers.
    contexts: crate::context::ContextPool,
    /// `CefCookieManager` list/import/delete/probe/clear and the two-way remote cookie mirror.
    cookies: crate::cookies::CookieController,
    /// The `Default` profile's cache path, where the startup probe cookie is verified on disk.
    profile_cache: String,
    /// Windows: the D3D11 device frames are copied on; None renders on the CPU instead.
    #[cfg(windows)]
    gpu: Option<Arc<crate::d3d_frames::Gpu>>,
    /// Linux: dmabufs, read-back or CPU paints once they can't work, and where tabs report a
    /// failed frame (`crate::Event::FramesFailed`).
    #[cfg(target_os = "linux")]
    transport: crate::dmabuf_frames::Transport,
}

impl EngineManager {
    /// Windows: `gpu` is the D3D11 device frames are copied on (None renders on the CPU).
    pub fn new(
        out_tx: crate::output::Output,
        downloads: crate::downloads::DownloadRoots,
        events: std::sync::mpsc::Sender<crate::Event>,
        previews: Arc<PreviewRegistry>,
        #[cfg(windows)] gpu: Option<Arc<crate::d3d_frames::Gpu>>,
        #[cfg(target_os = "linux")] transport: crate::dmabuf_frames::Transport,
        extensions: Option<crate::extensions::ExtensionHost>,
        rejected_exts: Vec<String>,
    ) -> Self {
        if let Some(global) = cef::request_context_get_global_context() {
            crate::permissions::block_device_permission_guards(&global);
            crate::permissions::scrub_legacy_content_settings(&global);
            crate::context::disable_non_proxied_udp(&global);
        }
        // Chrome services official lacks, off on `Default` too; else `Default` tabs are refused (N9).
        let default_locked =
            cef::request_context_get_global_context().is_some_and(|g| crate::context::lock_chrome_services(&g));
        let ext_clipboard_write_ids =
            Arc::new(Mutex::new(extensions.as_ref().map(|e| e.clipboard_write_ext_ids()).unwrap_or_default()));
        let registered_ext_ids =
            Arc::new(Mutex::new(extensions.as_ref().map(|e| e.registered_ext_ids()).unwrap_or_default()));
        Self {
            tabs: HashMap::new(),
            hibernated_downloads: HashMap::new(),
            visible_tabs: HashSet::new(),
            unthrottled_tabs: HashSet::new(),
            focused_tab: None,
            lifecycle_mode: lifecycle::LifecycleMode::Legacy,
            mach_port: Arc::new(AtomicU32::new(0)),
            out_tx,
            events: events.clone(),
            extensions,
            rejected_exts,
            app_handles_ext_tabs: false,
            next_ext_open_req: 1,
            pending_ext_opens: HashMap::new(),
            unmanaged_ext_tabs: 0,
            seed_probe: None,
            next_ext_tab_id: 1_000_000,
            next_cdp_id: Arc::new(AtomicI32::new(100)),
            next_eref: 1,
            passkey_held: Vec::new(),
            default_locked,
            ext_clipboard_write_ids,
            registered_ext_ids,
            dark: None,
            home: crate::profile::home_dir(),
            downloads: crate::downloads::Downloads::open(&downloads),
            profile_dir: downloads.profile.clone(),
            prompt_shared: crate::prompts::PromptShared::default(),
            permissions: Arc::new(crate::permissions::PermissionTracker::default()),
            previews,
            contexts: crate::context::ContextPool::new(events.clone()),
            cookies: crate::cookies::CookieController::new(events),
            profile_cache: downloads.profile.join("Default").to_string_lossy().into_owned(),
            #[cfg(windows)]
            gpu,
            #[cfg(target_os = "linux")]
            transport,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty() && self.hibernated_downloads.is_empty()
    }

    pub fn on_host_disconnected(&mut self) {
        self.previews.cancel_all_proxies();
        self.downloads.cancel_all_pending_saves();
        self.on_disconnect_lifecycle();
    }

    pub fn handle(&mut self, msg: HostMsg) -> bool {
        if self.refuse_if_controlled_tab_blocked(&msg) {
            return true;
        }
        let Some(msg) = self.wait_for_passkey_refusal(msg) else {
            return true;
        };
        self.handle_msg(msg)
    }

    pub(super) fn send_internal_cdp_with(next_cdp_id: &AtomicI32, host: &BrowserHost, method: &str, params: Value) {
        let id = next_cdp_id.fetch_add(1, Ordering::Relaxed);
        let raw = json!({ "id": id, "method": method, "params": params }).to_string();
        let _ = host.send_dev_tools_message(Some(raw.as_bytes()));
    }

    pub(super) fn send_internal_cdp(&self, host: &BrowserHost, method: &str, params: Value) {
        Self::send_internal_cdp_with(&self.next_cdp_id, host, method, params);
    }
}

impl Drop for EngineManager {
    fn drop(&mut self) {
        self.permissions.shutdown();
        self.downloads.close_all();
    }
}

pub(crate) use extensions::{Surface, classify_surface};
mod emulation;
mod extensions;
mod frames;
mod lifecycle;
mod picks;
mod profile_cookies;
pub(crate) mod sign_in_gate;
