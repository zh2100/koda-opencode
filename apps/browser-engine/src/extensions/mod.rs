//! Chrome MV3 extension host over a private, in-process anonymous CDP pipe.
//!
//! Architecture & trust boundaries:
//! - Starts Chromium with `--disable-extensions` (0 extensions) or
//!   `--disable-extensions-except=<inert 100-byte stub manifests>` (>=1 extension), permanently
//!   blocking Windows Registry and macOS/Linux external JSON loaders while keeping
//!   `cef::initialize()` at ~170 ms.
//! - Full parallel hardware-accelerated SHA-256 tree verification runs concurrently with
//!   `cef::initialize()`; verified extensions parse `ExtensionManifest` from the exact hashed
//!   bytes (zero re-read TOCTOU) and upgrade via `Extensions.loadUnpacked` (DNR filters first).
//! - Private anonymous OS pipe (`pipe.rs`: `bInheritHandle = FALSE` on Windows, verified vacant
//!   `FD_CLOEXEC` FDs 3/4 on Unix) with bounded inbound/outbound queues and non-blocking writes.
//! - Every `Runtime.bindingCalled` requires verified default world (`isDefault == true`,
//!   `type == "default"`, `origin == chrome-extension://<ext_id>`, and main frame on pages),
//!   and `Page.frameNavigated` immediately detaches any page that navigates off-origin.
//! - Every shimmed RPC method and event subscription enforces an exact allow-list, MV3
//!   permission gates, agent-tab protection, and per-extension rate limits on the Rust side.

#![deny(unsafe_code)]

mod actions;

mod events;
mod tabs;

mod cdp;
pub mod context_menus;
pub mod integrity;
pub mod manifest;
pub mod pipe;
mod png;
mod rpc;
pub mod sw_wake;
mod tab_lifecycle;
pub mod web_nav;
use tab_lifecycle::ExtTabLifecycle;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use self::integrity::{StartupExtensions, VerifiedExtension, verify_extension_dir_and_stage};
use self::manifest::{ExtensionManifest, extension_label, extension_page_url, is_extension_scheme, is_private_url};
use self::pipe::{CdpPipe, PipeInbound};

pub(super) const WINDOW_ID: i32 = 1;
pub(super) const WINDOW_ID_NONE: i32 = -1;
pub(super) const WINDOW_ID_CURRENT: i32 = -2;
const SHIM_TEMPLATE: &str = include_str!("shim.js");

/// Sliding-window per-extension rate limiter (blocks tab bombs and icon/resize floods).
#[derive(Clone, Debug, Default)]
pub(super) struct RateWindow {
    stamps: VecDeque<Instant>,
}

impl RateWindow {
    pub(super) fn allow(&mut self, now: Instant, window: Duration, max: usize) -> bool {
        while self.stamps.front().is_some_and(|t| now.saturating_duration_since(*t) >= window) {
            self.stamps.pop_front();
        }
        if self.stamps.len() >= max {
            return false;
        }
        self.stamps.push_back(now);
        true
    }
}

/// Effects the extension host asks `EngineManager` to perform on CEF browsers or the wire.
#[derive(Debug)]
pub enum ExtEffect {
    OpenTab {
        ext_id: String,
        url: String,
        active: bool,
        reply_to: Option<(String, i64, String)>,
    },
    NavigateTab {
        engine_tab_id: u64,
        url: String,
    },
    FocusTab {
        engine_tab_id: u64,
    },
    CloseTab {
        engine_tab_id: u64,
    },
    ReloadTab {
        engine_tab_id: u64,
        ignore_cache: bool,
    },
    OpenSeedProbe {
        url: String,
    },
    CloseSeedProbe,
    ActionUpdated(ExtensionActionSnapshot),
    ExtensionsSynced(Vec<ExtensionActionSnapshot>),
    FiltersReady,
    IntegrityFailed {
        ext_id: String,
    },
    PopupResized {
        ext_id: String,
        width: u32,
        height: u32,
    },
    OpenPopup {
        ext_id: String,
        url: String,
    },
    ExtensionUninstalled {
        ext_id: String,
        ok: bool,
        error: Option<String>,
    },
    ExtensionReloaded {
        ext_id: String,
        ok: bool,
        error: Option<String>,
    },
    NotificationShow {
        ext_id: String,
        ext_name: String,
        notif_id: String,
        body: String,
    },
    NotificationClear {
        ext_id: String,
        notif_id: String,
    },
    /// Wakes a Chromium-suspended MV3 service worker via `ServiceWorker.startWorker` so queued
    /// user-initiated events (`action.onClicked`, `contextMenus.onClicked`, `notifications.*`)
    /// deliver reliably after >30 s idle (`worker-events.ts:48`).
    WakeExtensionWorker {
        ext_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtensionActionSnapshot {
    pub ext_id: String,
    pub name: String,
    pub version: String,
    pub title: String,
    pub popup: Option<String>,
    pub options: Option<String>,
    pub icon: Option<String>,
    pub badge_text: String,
    pub badge_color: Option<String>,
    pub badge_text_color: Option<String>,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ShimMetrics {
    pub sw_boots: u64,
    pub sw_attach_to_resume_us: Vec<u64>,
    pub sw_shim_eval_us: Vec<u64>,
    pub page_boots: u64,
    pub page_attach_to_resume_us: Vec<u64>,
    pub page_shim_eval_us: Vec<u64>,
    pub rpc_calls: u64,
    pub sw_restarts: u64,
    #[serde(default)]
    pub sw_uncaught_exceptions: u64,
    #[serde(default)]
    pub sw_exception_samples: Vec<String>,
    #[serde(default)]
    pub sw_wakes: u64,
}

#[derive(Clone, Debug)]
pub(super) struct ExtTab {
    pub engine_tab_id: u64,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub active: bool,
    pub agent_driven: bool,
    pub width: i32,
    pub height: i32,
    pub muted: bool,
    pub audible: bool,
    pub lifecycle: ExtTabLifecycle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SessionKind {
    ServiceWorker,
    ExtensionPage,
    PopupPage,
    SeedProbe,
    /// Extension dedicated/shared worker or extension iframe: receives ONLY `Fetch.enable`
    /// (`file://*` blocker) and NEVER `__ocExtCall` or `shim.js`.
    FileGuardOnly,
}

#[derive(Clone, Debug)]
pub(super) struct ExecutionContextMeta {
    pub origin: String,
    pub is_default: bool,
    pub ctx_type: String,
    pub frame_id: Option<String>,
}

#[derive(Debug)]
pub(super) struct AttachedSession {
    pub ext_id: String,
    pub target_id: String,
    pub kind: SessionKind,
    pub url: String,
    pub chromium_tab_id: Option<i32>,
    pub main_frame_id: Option<String>,
    pub last_popup_size: Option<(u32, u32)>,
    pub attach_started: Instant,
    pub pause_started: Option<Instant>,
    pub pending_shim_eval_id: Option<i64>,
    pub was_paused: bool,
    /// True when this `FileGuardOnly` session is an extension `iframe` (so crash-reload re-applies
    /// `Page.enable` + `IFRAME_LOCKDOWN_JS`, READER-7 #592 R2).
    pub is_iframe: bool,
    /// Set to `true` if ANY pre-resume setup command replies with an error; forces fail-closed
    /// hold even if `Fetch.enable` succeeds (READER-7 #592 R1).
    pub setup_failed: bool,
    /// Number of pre-resume setup commands still awaiting Chromium's reply for this session.
    pub setup_pending: u8,
    /// Set to `Some(send_resume)` once `Fetch.enable` replies cleanly; consumed when
    /// `setup_pending == 0 && !setup_failed`.
    pub resume_when_ready: Option<bool>,
    /// Becomes `true` strictly when `Fetch.enable` AND every pre-resume setup command reply with
    /// no error. Stays `false` forever if any setup command or `Fetch.enable` errors or never
    /// replies, so duplicate SW attaches can never bypass a fail-closed hold.
    pub fetch_confirmed: bool,
    pub shimmed: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ActionValues {
    pub title: Option<String>,
    pub popup: Option<String>,
    pub badge_text: Option<String>,
    pub badge_color: Option<String>,
    pub badge_text_color: Option<String>,
    pub icon: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ActionState {
    pub all: ActionValues,
    pub tabs: HashMap<i32, ActionValues>,
}

impl ActionState {
    pub(super) fn for_tab(&self, tab_id: Option<i32>) -> ActionValues {
        let mut out = self.all.clone();
        if let Some(tid) = tab_id
            && let Some(ov) = self.tabs.get(&tid)
        {
            if ov.title.is_some() {
                out.title = ov.title.clone();
            }
            if ov.popup.is_some() {
                out.popup = ov.popup.clone();
            }
            if ov.badge_text.is_some() {
                out.badge_text = ov.badge_text.clone();
            }
            if ov.badge_color.is_some() {
                out.badge_color = ov.badge_color.clone();
            }
            if ov.badge_text_color.is_some() {
                out.badge_text_color = ov.badge_text_color.clone();
            }
            if ov.icon.is_some() {
                out.icon = ov.icon.clone();
            }
            if ov.enabled.is_some() {
                out.enabled = ov.enabled;
            }
        }
        out
    }

    pub(super) fn apply(&mut self, tab_id: Option<i32>, f: impl FnOnce(&mut ActionValues)) {
        match tab_id {
            None => f(&mut self.all),
            Some(tid) => {
                if self.tabs.contains_key(&tid) || self.tabs.len() < 256 {
                    f(self.tabs.entry(tid).or_default());
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct LoadedExt {
    pub dir: PathBuf,
    /// When the extension was staged into a per-stage `_rt/<ext_id>-<seq>` mirror (because its
    /// manifest declared permissions stripped from Chromium C++), holds that mirror path so
    /// uninstall, failed post-load verify, or reload replacement cleans it up promptly (F1).
    pub staged_dir: Option<PathBuf>,
    pub sha256: String,
    pub manifest: ExtensionManifest,
    pub is_unpacked: bool,
    pub loaded: bool,
    pub boot_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ExpectedTarget {
    WebTab,
    Popup { ext_id: String },
    ExtensionPage { ext_id: String },
    SeedProbe { ext_id: String },
    IsolatedTab,
}

pub(super) struct PendingRpc {
    pub session_id: String,
    pub ext_id: String,
    pub req_id: i64,
    pub name: String,
    pub args: Vec<Value>,
}

pub(super) struct ProbeInFlight {
    pub probe_id: i64,
    pub sid: String,
    pub sent_at: Instant,
    pub candidates: Vec<i32>,
}

pub struct ExtensionHost {
    pub(super) pipe: CdpPipe,
    inbound_rx: Receiver<PipeInbound>,
    wake_pending: Arc<AtomicBool>,
    next_cdp_id: i64,
    pub(super) extensions: HashMap<String, LoadedExt>,
    pub(super) verified_startup: HashMap<String, VerifiedExtension>,
    pub(super) stub_dirs_by_id: HashMap<String, PathBuf>,
    pub(super) stub_root: Option<PathBuf>,
    pub(super) sessions: HashMap<String, AttachedSession>,
    /// Tracks `(session_id, executionContextId) -> ExecutionContextMeta` (origin, isDefault,
    /// type, frameId) so `Runtime.bindingCalled` only accepts verified default-world calls.
    pub(super) execution_contexts: HashMap<(String, i64), ExecutionContextMeta>,
    pub(super) subscribers: HashMap<String, HashMap<String, HashSet<String>>>,
    pub(super) tabs: Vec<ExtTab>,
    pub(super) actions: HashMap<String, ActionState>,
    pub(super) context_menus: Arc<std::sync::Mutex<context_menus::ExtensionContextMenuCatalog>>,
    pub(super) web_nav: web_nav::WebNavTracker,
    pub(super) expected_targets: VecDeque<ExpectedTarget>,
    pub(super) seed_session_id: Option<i32>,
    pub(super) seed_probe_started: bool,
    pub(super) seed_eval_id: Option<i64>,
    /// Per-extension `engine_tab_id -> chromium_tab_id` map so one low-privilege extension can
    /// never poison another extension's Chromium tab ID mappings (READER-12 #6).
    pub(super) ext_tab_ids: HashMap<String, HashMap<u64, i32>>,
    pub(super) ext_last_known_session_id: HashMap<String, i32>,
    /// Per extension, the Chromium id of the tab last announced through `tabs.onActivated`.
    pub(super) announced_active: HashMap<String, i32>,
    pub(super) next_probe_id: i64,
    pub(super) pending_rpcs: Vec<PendingRpc>,
    pub(super) probe_in_flight: HashMap<String, ProbeInFlight>,
    pub(super) failed_probe_sessions: HashSet<String>,
    pub(super) pending_startup_loads: HashMap<i64, String>,
    pub(super) pending_filter_ids: HashSet<String>,
    pub(super) filters_ready_emitted: bool,
    pub(super) queued_clicks: Vec<String>,
    pub(super) pending_uninstall_upgrade: HashMap<i64, String>,
    pub(super) pending_stub_cleanup: HashMap<i64, String>,
    pub(super) pending_uninstall_cmd: HashMap<i64, String>,
    pub(super) pending_reload_cmd: HashMap<i64, String>,
    /// Pre-resume setup CDP command IDs mapped to their session ID so any setup error marks
    /// `sess.setup_failed = true` and blocks resume when `Fetch.enable` replies (READER-7 R1).
    pub(super) pending_setup_cmds: HashMap<i64, String>,
    /// Tracks `Fetch.enable` command IDs waiting for Chromium's reply (`UpdateSubresourceLoaderFactories`
    /// completed) before sending `Runtime.runIfWaitingForDebugger` (`review-rd274.md` Round-2 §1c).
    /// Value is `(session_id, send_resume_when_confirmed)`.
    pub(super) pending_fetch_resume: HashMap<i64, (String, bool)>,
    /// Sessions whose `Fetch.enable` confirmed cleanly while their extension was still awaiting
    /// post-load `verify_extension_file_access_disabled` (`ext.loaded == false`, READER-7 F2).
    /// Value is `(session_id, send_resume_when_loaded)`. Resumed strictly after
    /// `verify_extension_file_access_disabled` passes and `ext.loaded = true`.
    pub(super) pending_loaded_resume: Vec<(String, bool)>,
    /// Duplicate SW `Target.attachedToTarget` sessions held quiet while the primary SW session is
    /// still waiting on `Fetch.enable` or post-load verification (`ext.loaded`), keyed by `targetId`.
    /// Released only after BOTH confirm (fail-closed if either fails; avoids waitForDebugger deadlock).
    pub(super) deferred_dup_sw_detaches: HashMap<String, Vec<(String, bool)>>,
    sw_wake: sw_wake::SwWakeState,
    pub(super) pipe_closed: bool,
    pub(super) open_tab_rates: HashMap<String, RateWindow>,
    pub(super) action_rates: HashMap<String, RateWindow>,
    pub(super) popup_resize_rates: HashMap<String, RateWindow>,
    pub(super) notification_rates: HashMap<String, RateWindow>,
    pub(super) notifications: HashMap<String, Vec<String>>,
    pub(super) notifications_enabled: bool,
    pub(super) window_created: bool,
    pub(super) window_focused: bool,
    pub(super) window_width: i32,
    pub(super) window_height: i32,
    pub metrics: ShimMetrics,
}

impl ExtensionHost {
    pub fn new(
        pipe: CdpPipe,
        inbound_rx: Receiver<PipeInbound>,
        wake_pending: Arc<AtomicBool>,
        stub_dirs_by_id: HashMap<String, PathBuf>,
        stub_root: Option<PathBuf>,
        menu_storage_dir: Option<PathBuf>,
    ) -> Self {
        let listener_storage_dir =
            menu_storage_dir.as_deref().and_then(|d| d.parent().map(|p| p.join("opencode-ext-listeners")));
        let catalog = match menu_storage_dir {
            Some(dir) => context_menus::ExtensionContextMenuCatalog::with_storage_dir(dir),
            None => context_menus::ExtensionContextMenuCatalog::default(),
        };
        Self {
            pipe,
            inbound_rx,
            wake_pending,
            next_cdp_id: 2, // id=1 was pre-written Target.setAutoAttach
            extensions: HashMap::new(),
            verified_startup: HashMap::new(),
            stub_dirs_by_id,
            stub_root,
            sessions: HashMap::new(),
            execution_contexts: HashMap::new(),
            subscribers: HashMap::new(),
            tabs: Vec::new(),
            actions: HashMap::new(),
            context_menus: Arc::new(std::sync::Mutex::new(catalog)),
            web_nav: web_nav::WebNavTracker::default(),
            expected_targets: VecDeque::new(),
            seed_session_id: None,
            seed_probe_started: false,
            seed_eval_id: None,
            ext_tab_ids: HashMap::new(),
            ext_last_known_session_id: HashMap::new(),
            announced_active: HashMap::new(),
            next_probe_id: 1,
            pending_rpcs: Vec::new(),
            probe_in_flight: HashMap::new(),
            failed_probe_sessions: HashSet::new(),
            pending_startup_loads: HashMap::new(),
            pending_filter_ids: HashSet::new(),
            filters_ready_emitted: false,
            queued_clicks: Vec::new(),
            pending_uninstall_upgrade: HashMap::new(),
            pending_stub_cleanup: HashMap::new(),
            pending_uninstall_cmd: HashMap::new(),
            pending_reload_cmd: HashMap::new(),
            pending_setup_cmds: HashMap::new(),
            pending_fetch_resume: HashMap::new(),
            pending_loaded_resume: Vec::new(),
            deferred_dup_sw_detaches: HashMap::new(),
            sw_wake: sw_wake::SwWakeState::with_storage_dir(listener_storage_dir),
            pipe_closed: false,
            open_tab_rates: HashMap::new(),
            action_rates: HashMap::new(),
            popup_resize_rates: HashMap::new(),
            notification_rates: HashMap::new(),
            notifications: HashMap::new(),
            // Off until the app says Settings > Notifications allows them, so `getPermissionLevel`
            // never answers "granted" in the moment before `SetNotificationsEnabled` arrives.
            notifications_enabled: false,
            window_created: false,
            window_focused: false,
            window_width: 1280,
            window_height: 800,
            metrics: ShimMetrics::default(),
        }
    }

    /// Drains up to 64 inbound CDP pipe messages per pump tick plus checks probe timeouts.
    pub fn drain_inbound(&mut self) -> Vec<ExtEffect> {
        self.wake_pending.store(false, Ordering::Release);
        let mut effects = Vec::new();
        for _ in 0..64 {
            match self.inbound_rx.try_recv() {
                Ok(PipeInbound::Message(val)) => effects.extend(self.on_cdp_message(val)),
                Ok(PipeInbound::FrameDropped) => effects.extend(self.on_frame_dropped()),
                Ok(PipeInbound::Closed) => {
                    if !self.pipe_closed {
                        self.pipe_closed = true;
                        effects.extend(self.on_pipe_closed());
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if !self.pipe_closed {
                        self.pipe_closed = true;
                        effects.extend(self.on_pipe_closed());
                    }
                    break;
                }
            }
        }
        effects.extend(self.tick_timeouts());
        effects
    }

    /// Delivers the background parallel SHA-256 verification outcome once `cef::initialize()`
    /// finishes: upgrades & uninstalls inert stubs for tampered extensions, and asynchronously
    /// upgrades verified extensions via `Extensions.loadUnpacked` (DNR filter extensions first).
    pub fn on_startup_verified(&mut self, startup: StartupExtensions) -> Vec<ExtEffect> {
        let mut effects = Vec::new();
        for bad_id in startup.rejected_ids {
            self.sw_wake.remove_extension(&bad_id, true);
            self.uninstall_inert_stub(&bad_id);
            effects.push(ExtEffect::IntegrityFailed { ext_id: bad_id });
        }

        // Load DNR filter extensions first so ad-blockers become active ahead of large extensions.
        let mut ordered = startup.verified;
        ordered.sort_by_key(|item| !item.manifest.is_filter_extension());

        for item in ordered {
            let is_filter = item.manifest.is_filter_extension();
            let id = item.id.clone();
            let staged_dir = (item.load_dir != item.dir).then(|| item.load_dir.clone());
            let Some(path_str) = crate::context::canonical_extension_load_path(&item.load_dir) else {
                if let Some(ref staged) = staged_dir {
                    integrity::cleanup_staged_dir(staged);
                }
                self.sw_wake.remove_extension(&id, true);
                self.uninstall_inert_stub(&id);
                effects.push(ExtEffect::IntegrityFailed { ext_id: id });
                continue;
            };
            // Fail closed if Chromium refuses to revoke `ALLOW_FILE_ACCESS` before load
            // (hashes the exact single `path_str` passed to `loadUnpacked`; `review-rd274.md` Round-3 §1).
            if !crate::context::disallow_extension_file_access(&id, &path_str) {
                if let Some(ref staged) = staged_dir {
                    integrity::cleanup_staged_dir(staged);
                }
                self.sw_wake.remove_extension(&id, true);
                self.uninstall_inert_stub(&id);
                effects.push(ExtEffect::IntegrityFailed { ext_id: id });
                continue;
            }
            if is_filter {
                self.pending_filter_ids.insert(id.clone());
            }
            self.verified_startup.insert(id.clone(), item.clone());
            self.register_extension(id.clone(), item.dir, staged_dir, item.sha256, item.manifest, false, false);
            let cmd_id = self.send_cdp("Extensions.loadUnpacked", json!({ "path": path_str }), None);
            self.pending_startup_loads.insert(cmd_id, id);
        }

        if self.pending_filter_ids.is_empty() && !self.filters_ready_emitted {
            self.filters_ready_emitted = true;
            effects.push(ExtEffect::FiltersReady);
        }
        effects
    }

    /// Upgrades a `kCommandLine` inert stub dir to `kUnpacked` so `Extensions.uninstall` removes
    /// it cleanly (Chromium rejects `Extensions.uninstall` directly on `kCommandLine` extensions).
    pub(super) fn uninstall_inert_stub(&mut self, bad_id: &str) {
        if let Some(stub_dir) = self.stub_dirs_by_id.get(bad_id).cloned() {
            if let Some(path_str) = crate::context::canonical_extension_load_path(&stub_dir) {
                let _ = crate::context::disallow_extension_file_access(bad_id, &path_str);
                let cid = self.send_cdp("Extensions.loadUnpacked", json!({ "path": path_str }), None);
                self.pending_stub_cleanup.insert(cid, bad_id.to_owned());
            } else {
                let _ = self.send_cdp("Extensions.uninstall", json!({ "id": bad_id }), None);
            }
        } else {
            let _ = self.send_cdp("Extensions.uninstall", json!({ "id": bad_id }), None);
        }
    }

    /// How many extensions are installed (Clear browsing data keeps their service workers).
    pub fn installed_count(&self) -> usize {
        self.extensions.len()
    }

    pub fn filters_ready(&self) -> bool {
        self.filters_ready_emitted
    }

    pub fn close_pipe(&self) {
        self.pipe.close();
    }

    /// Runtime disable / uninstall with ZERO engine restart.
    pub fn uninstall_extension(&mut self, ext_id: &str) -> Vec<ExtEffect> {
        // Immediately drop any queued clicks, wake events & listener records so a disable-in-flight
        // extension can never be woken or receive a late click while uninstalling.
        self.queued_clicks.retain(|id| id != ext_id);
        self.sw_wake.remove_extension(ext_id, true);
        let Some(ext) = self.extensions.get(ext_id).cloned() else {
            return vec![ExtEffect::ExtensionUninstalled {
                ext_id: ext_id.to_owned(),
                ok: false,
                error: Some("Extension not loaded".into()),
            }];
        };
        if ext.is_unpacked {
            let id = self.send_cdp("Extensions.uninstall", json!({ "id": ext_id }), None);
            self.pending_uninstall_cmd.insert(id, ext_id.to_owned());
        } else {
            let Some((_, load_dir)) =
                verify_extension_dir_and_stage(&ext.dir, ext_id, &ext.sha256, self.stub_root.as_deref())
            else {
                return vec![ExtEffect::ExtensionUninstalled {
                    ext_id: ext_id.to_owned(),
                    ok: false,
                    error: Some("Extension files changed on disk; restart required.".into()),
                }];
            };
            let staged_dir = (load_dir != ext.dir).then(|| load_dir.clone());
            let Some(path_str) = crate::context::canonical_extension_load_path(&load_dir) else {
                if let Some(ref staged) = staged_dir {
                    integrity::cleanup_staged_dir(staged);
                }
                return vec![ExtEffect::ExtensionUninstalled {
                    ext_id: ext_id.to_owned(),
                    ok: false,
                    error: Some("Could not resolve extension path.".into()),
                }];
            };
            if !crate::context::disallow_extension_file_access(ext_id, &path_str) {
                if let Some(ref staged) = staged_dir {
                    integrity::cleanup_staged_dir(staged);
                }
                return vec![ExtEffect::ExtensionUninstalled {
                    ext_id: ext_id.to_owned(),
                    ok: false,
                    error: Some("Could not disable file:// access before uninstall upgrade.".into()),
                }];
            }
            if let Some(cur) = self.extensions.get_mut(ext_id) {
                if let Some(old) = cur.staged_dir.replace(staged_dir.unwrap_or_default())
                    && !old.as_os_str().is_empty()
                {
                    integrity::cleanup_staged_dir(&old);
                }
                if cur.staged_dir.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
                    cur.staged_dir = None;
                }
            }
            let id = self.send_cdp("Extensions.loadUnpacked", json!({ "path": path_str }), None);
            self.pending_uninstall_upgrade.insert(id, ext_id.to_owned());
        }
        Vec::new()
    }

    /// Runtime reload / re-enable of a previously verified startup-exempt extension by ID.
    /// Re-verifies SHA-256 tree digest & parses manifest from hashed bytes, pre-registers
    /// `ext_id` BEFORE `Extensions.loadUnpacked` so `Target.attachedToTarget` never detaches the
    /// reloaded service worker unshimmed (`review-rd274.md` §7).
    pub fn reload_extension(&mut self, ext_id: &str) -> Vec<ExtEffect> {
        let Some(item) = self.verified_startup.get(ext_id).cloned() else {
            return vec![ExtEffect::ExtensionReloaded {
                ext_id: ext_id.to_owned(),
                ok: false,
                error: Some("Extension was not exempted at engine startup; restart required.".into()),
            }];
        };
        let Some((manifest, load_dir)) =
            verify_extension_dir_and_stage(&item.dir, &item.id, &item.sha256, self.stub_root.as_deref())
        else {
            self.sw_wake.remove_extension(ext_id, true);
            return vec![ExtEffect::ExtensionReloaded {
                ext_id: ext_id.to_owned(),
                ok: false,
                error: Some("Extension integrity digest mismatch.".into()),
            }];
        };
        let staged_dir = (load_dir != item.dir).then(|| load_dir.clone());
        let Some(path_str) = crate::context::canonical_extension_load_path(&load_dir) else {
            if let Some(ref staged) = staged_dir {
                integrity::cleanup_staged_dir(staged);
            }
            return vec![ExtEffect::ExtensionReloaded {
                ext_id: ext_id.to_owned(),
                ok: false,
                error: Some("Could not resolve extension path.".into()),
            }];
        };
        if !crate::context::disallow_extension_file_access(&item.id, &path_str) {
            if let Some(ref staged) = staged_dir {
                integrity::cleanup_staged_dir(staged);
            }
            return vec![ExtEffect::ExtensionReloaded {
                ext_id: ext_id.to_owned(),
                ok: false,
                error: Some("Could not disable file:// access for extension.".into()),
            }];
        }
        self.register_extension(item.id.clone(), item.dir, staged_dir, item.sha256, manifest, true, false);
        let id = self.send_cdp("Extensions.loadUnpacked", json!({ "path": path_str }), None);
        self.pending_reload_cmd.insert(id, item.id);
        Vec::new()
    }
}

pub(super) fn shim_source(is_popup: bool, declared_perms: &[String]) -> String {
    let perms_json = serde_json::to_string(declared_perms).unwrap_or_else(|_| "[]".into());
    SHIM_TEMPLATE
        .replace("__IS_POPUP__", if is_popup { "true" } else { "false" })
        .replace("__DECLARED_PERMS__", &perms_json)
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}
