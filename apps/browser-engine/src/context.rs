//! Shared partitioned `CefRequestContext` pool (`apps/browser-engine/src/context.rs`) — the
//! **sole** caller of `cef::request_context_create_context` across WS-1, PREVIEWS (`#281`), WS-9
//! (`#274`), and BROWSER-TOOLS.
//!
//! ## Scope Partitioning & Canonical Keys
//! - `ContextKind::Default` -> Global persistent profile (`OPENCODE_BROWSER_PROFILE/Default`,
//!   `persist_session_cookies: 1`); tracked in `default_tabs` (ready immediately).
//! - `ContextKind::Preview { workspace, grant }` -> `ContextKey::Preview { workspace, grant }`
//!   (trimmed). Distinct per workspace and grant.
//! - `ContextKind::Artifact { artifact_id }` -> `ContextKey::Artifact(artifact_id)` (trimmed).
//!   Separate enum variant and key namespace from `Preview`.
//! - `ContextKind::Private` -> `ContextKey::Private(tab_id)`. Unique per private tab.
//! - `ContextKind::RemoteServer { server_id, proxy }` -> `ContextKey::RemoteServer(server_id)`
//!   (trimmed canonical `ServerKey::as_str()` identity, never display name). **ALWAYS requires a
//!   live authenticated loopback IP-literal tunnel proxy** (`browser.proxy.required` if absent,
//!   `browser.proxy.invalid` if non-IP / non-loopback / missing credentials).
//!
//! ## Fail-Closed Readiness Gate (`#281`), Readback Verification & Transient vs Fatal Lifecycle (`#292`)
//! - **Single fail-closed readiness gate (`is_tab_ready(tab_id)`):**
//!   - Returns `false` for unknown, closed, uninitialized, failed-preference, or proxy-suspended tabs.
//!   - Returns `true` for live `Default` tabs and live isolated tabs ONLY when
//!     `initialized && prefs_ok && !suspended` (for `RemoteServer`, that guarantees the loopback
//!     proxy is live and verified via `ctx.preference(...)` read-back).
//!   - While `!ready`, `PreInitBlockResourceHandler` (context-wide), `TabRequestHandler`,
//!     `TabResourceRequestHandler`, and `TabLifeSpanHandler` cancel every non-`about:blank`
//!     request/navigation/popup, and `EngineManager` rejects `CdpCall`, `ContextMenuAction`,
//!     `ClearSite*`, `SiteCookies`, `SetInspect`, `HighlightNode`, `Emulate`, `Back`, `Forward`,
//!     and `Reload`.
//! - **Preference read-back verification (`apply_context_prefs`):** After `set_preference`, every
//!   required preference (`proxy` dictionary `mode`/`server`/`bypass_list`,
//!   `webrtc.ip_handling_policy`, `net.network_prediction_options`, `net.quic_allowed`) is read
//!   back via `ctx.preference(...)` and asserted to equal the written value (fail closed on any
//!   mismatch; zero `mode: "direct"` fallback for `RemoteServer`).
//! - **Transient tunnel loss vs fatal/revocation teardown:**
//!   - `SetPartitionProxy(None)` (transient tunnel drop/sleep/reconnect): suspends the live context
//!     (`suspended = true`, `ready = false`), closes connections via `NoopCompletion`, and emits
//!     `Refused("browser.proxy.required")` so zero bytes escape while preserving open user tabs
//!     and unsaved JS state until the tunnel reconnects (`SetPartitionProxy(Some(new_cfg))`).
//!   - Fatal preference failure (`ProxyFatal`) or explicit revocation (`DropContext`): refuses and
//!     closes affected live tabs and tears down the context.

mod pool;

mod preferences;
use preferences::{apply_context_prefs, set_and_verify_bool_pref, set_optional_bool_pref};
pub use preferences::{disable_non_proxied_udp, lock_chrome_services, proxy_matches_challenge, validate_proxy};
mod extension_policy;
pub use extension_policy::*;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use cef::rc::Rc as _;
use cef::{
    Browser, Callback, CefString, CompletionCallback, Frame, ImplCompletionCallback, ImplCookieManager,
    ImplDictionaryValue, ImplListValue, ImplPreferenceManager, ImplRequest, ImplRequestContext,
    ImplRequestContextHandler, ImplResourceRequestHandler, ImplValue, Request, RequestContext, RequestContextHandler,
    RequestContextSettings, ResourceRequestHandler, Response, ReturnValue, WrapCompletionCallback,
    WrapRequestContextHandler, WrapResourceRequestHandler, sys, wrap_completion_callback, wrap_request_context_handler,
    wrap_resource_request_handler,
};

use crate::wire::{ContextKind, RemoteProxyConfig};

const DEFAULT_PROXY_REALM: &str = "OpenCode Browser Proxy";

// CEF 156.0.26 dereferences a null `CefCompletionCallback*` (`0xC0000005` at `libcef.dll+0x2e7810`)
// when `NetworkContext::CloseAllConnections` completes on a live `CefBrowserContext`.
wrap_completion_callback! {
    struct NoopCompletion;
    impl CompletionCallback {
        fn on_complete(&self) {}
    }
}

fn close_connections(ctx: &RequestContext) {
    let mut cb = NoopCompletion::new();
    ctx.close_all_connections(Some(&mut cb));
}

/// Canonical pool key guaranteeing every isolation scope occupies its own disjoint namespace.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ContextKey {
    Preview { workspace: String, grant: String },
    Artifact(String),
    Private(u64),
    RemoteServer(String),
}

/// Optional context-wide `CefResourceRequestHandler` callback (used by PREVIEWS `#281` to confine
/// Web Workers, `sendBeacon`, WebSockets, and subresources on `oc-preview://` contexts).
pub type ResourceHook = Arc<
    dyn Fn(
            Option<&mut Browser>,
            Option<&mut Frame>,
            Option<&mut Request>,
            i32,
            i32,
            Option<&CefString>,
            Option<&mut i32>,
        ) -> Option<ResourceRequestHandler>
        + Send
        + Sync,
>;

/// Per-creation hooks allowing callers such as PREVIEWS (`#281`) to register custom scheme
/// factories and context-wide resource filters without duplicating `request_context_create_context`.
#[derive(Default)]
pub struct ContextHooks {
    pub resource_filter: Option<ResourceHook>,
    pub exclude_default_cookie_schemes: bool,
    /// Retained for compatibility with `#281` callers; all isolated contexts enforce verified
    /// lockdown preferences unconditionally.
    #[allow(dead_code)]
    pub require_lockdown_prefs: bool,
    /// Invoked inside `on_request_context_initialized` ONLY AFTER `apply_context_prefs` succeeds
    /// (e.g. registering `PreviewSchemeHandlerFactory` only once lockdown prefs are verified).
    pub on_initialized: Option<Box<dyn FnOnce(&RequestContext) + Send>>,
}

/// Outcome produced once a deferred context finishes `on_request_context_initialized`.
pub enum DeferredOutcome {
    Load { tab_id: u64, generation: u64, url: String },
    Refuse { tab_id: u64, generation: u64, reason: &'static str },
}

impl DeferredOutcome {
    pub fn tab_id(&self) -> u64 {
        match self {
            Self::Load { tab_id, .. } | Self::Refuse { tab_id, .. } => *tab_id,
        }
    }
}

/// Result of updating a remote server's loopback proxy via `set_partition_proxy`.
pub enum ProxyUpdate {
    /// New proxy verified and applied (and old connections closed); caller MUST sync
    /// `t.prompts.proxy` and `t.context` on live tabs BEFORE calling `activate_ready.store(true)`.
    Applied { config: RemoteProxyConfig, activate_ready: Option<Arc<AtomicBool>> },
    /// Transient proxy loss (`proxy: None`): live tabs are suspended (`ready = false`, network
    /// blocked fail-closed) without destroying open pages or unsaved user state.
    Suspended(Vec<u64>),
}

/// Failure from `set_partition_proxy` or `resolve_with_hooks` proxy update; `close_tabs` lists
/// any live tabs left in a broken context that MUST be refused & closed immediately.
pub struct ProxyFatal {
    pub reason: &'static str,
    pub close_tabs: Vec<u64>,
}

struct ContextEntry {
    ctx: RequestContext,
    tabs: HashSet<u64>,
    require_proxy: bool,
    initialized: Arc<AtomicBool>,
    prefs_ok: Arc<AtomicBool>,
    suspended: Arc<AtomicBool>,
    /// True ONLY when `initialized && prefs_ok && !suspended` (and `on_initialized` has run).
    /// For `RemoteServer`, `require_proxy` guarantees a verified live proxy is active whenever `ready`.
    ready: Arc<AtomicBool>,
    proxy: Arc<Mutex<Option<RemoteProxyConfig>>>,
    /// `(tab_id, generation, url)` loads waiting for `on_request_context_initialized`.
    deferred_loads: Arc<Mutex<Vec<(u64, u64, String)>>>,
}

impl ContextEntry {
    fn teardown(&self) {
        self.suspended.store(true, Ordering::Release);
        self.ready.store(false, Ordering::Release);
        self.deferred_loads.lock().unwrap().clear();
        self.ctx.clear_scheme_handler_factories();
        close_connections(&self.ctx);
        if let Some(mgr) = self.ctx.cookie_manager(None) {
            let _ = mgr.delete_cookies(None, None, None);
        }
    }
}

// Fail-closed pre-initialization & suspended resource filter attached by `IsolatedContextHandler`
// while `!ready` so NO non-`about:blank` subresource, worker, beacon, or redirect can leave an
// isolated context before `on_request_context_initialized` verifies preferences or while suspended.
wrap_resource_request_handler! {
    struct PreInitBlockResourceHandler;

    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            let url = request.map(|r| CefString::from(&r.url()).to_string()).unwrap_or_default();
            if url.trim().eq_ignore_ascii_case("about:blank") {
                ReturnValue::CONTINUE
            } else {
                ReturnValue::CANCEL
            }
        }

        fn on_resource_redirect(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _response: Option<&mut Response>,
            new_url: Option<&mut CefString>,
        ) {
            if let Some(target) = new_url {
                *target = CefString::from("");
            }
        }

        fn on_protocol_execution(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            allow_os_execution: Option<&mut ::std::os::raw::c_int>,
        ) {
            if let Some(allow) = allow_os_execution {
                *allow = 0;
            }
        }
    }
}

wrap_request_context_handler! {
    struct IsolatedContextHandler {
        require_proxy: bool,
        initialized: Arc<AtomicBool>,
        prefs_ok: Arc<AtomicBool>,
        suspended: Arc<AtomicBool>,
        ready: Arc<AtomicBool>,
        proxy: Arc<Mutex<Option<RemoteProxyConfig>>>,
        ready_loads: Arc<Mutex<Vec<DeferredOutcome>>>,
        deferred_loads: Arc<Mutex<Vec<(u64, u64, String)>>>,
        on_initialized: Arc<Mutex<Option<Box<dyn FnOnce(&RequestContext) + Send>>>>,
        resource_filter: Option<ResourceHook>,
        pump: Sender<crate::Event>,
    }

    impl RequestContextHandler {
        fn on_request_context_initialized(&self, request_context: Option<&mut RequestContext>) {
            let proxy = self.proxy.lock().unwrap().clone();
            // Preview and artifact contexts (the ones with a resource filter) never print: nobody
            // need be watching them, and a native print dialog stops the whole engine (#662).
            let applied = request_context.as_deref().is_some_and(|ctx| {
                apply_context_prefs(ctx, proxy.as_ref(), self.require_proxy)
                    && (self.resource_filter.is_none() || set_and_verify_bool_pref(ctx, "printing.enabled", false))
            });
            if applied
                && let Some(ctx) = request_context.as_deref()
            {
                crate::preview::handler::ban_file_scheme(ctx);
                if let Some(hook) = self.on_initialized.lock().unwrap().take() {
                    hook(ctx);
                }
            }
            let is_suspended = self.suspended.load(Ordering::Acquire);
            self.prefs_ok.store(applied, Ordering::Release);
            self.ready.store(applied && !is_suspended, Ordering::Release);
            self.initialized.store(true, Ordering::Release);
            let pending = std::mem::take(&mut *self.deferred_loads.lock().unwrap());
            if !pending.is_empty() {
                let mut out = self.ready_loads.lock().unwrap();
                for (tab_id, generation, url) in pending {
                    if applied {
                        if !is_suspended {
                            out.push(DeferredOutcome::Load { tab_id, generation, url });
                        }
                    } else {
                        let reason = if self.require_proxy {
                            "browser.proxy.invalid"
                        } else {
                            "browser.context.unavailable"
                        };
                        out.push(DeferredOutcome::Refuse { tab_id, generation, reason });
                    }
                }
                let _ = self.pump.send(crate::Event::Pump(0));
            }
        }

        fn resource_request_handler(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            is_navigation: ::std::os::raw::c_int,
            is_download: ::std::os::raw::c_int,
            request_initiator: Option<&CefString>,
            disable_default_handling: Option<&mut ::std::os::raw::c_int>,
        ) -> Option<ResourceRequestHandler> {
            // Cancel every non-`about:blank` request before `on_request_context_initialized`
            // finishes or while a remote context is suspended (`!ready`).
            if !self.ready.load(Ordering::Acquire) {
                return Some(PreInitBlockResourceHandler::new());
            }
            self.resource_filter.as_ref().and_then(|hook| {
                hook(
                    browser,
                    frame,
                    request,
                    is_navigation,
                    is_download,
                    request_initiator,
                    disable_default_handling,
                )
            })
        }
    }
}

/// Pool of non-default partitioned `CefRequestContext` instances managed by `EngineManager`.
pub struct ContextPool {
    entries: HashMap<ContextKey, ContextEntry>,
    /// Tracks which pooled context each open isolated `tab_id` belongs to for immediate teardown.
    tab_keys: HashMap<u64, ContextKey>,
    /// Monotonic generation per isolated `tab_id` guarding deferred loads against `tab_id` reuse.
    tab_gens: HashMap<u64, u64>,
    /// Live `ContextKind::Default` tabs (ready immediately) so `is_tab_ready(tab_id)` stays
    /// fail-closed (`false`) for any unknown or already-torn-down `tab_id`.
    default_tabs: HashSet<u64>,
    /// Pre-configured remote server proxies kept across tab close/reopen until cleared/dropped.
    remote_proxies: HashMap<String, RemoteProxyConfig>,
    /// Outcomes promoted by `on_request_context_initialized` ready for `EngineManager::poll_picks`.
    ready_loads: Arc<Mutex<Vec<DeferredOutcome>>>,
    next_generation: u64,
    pump: Sender<crate::Event>,
}

/// Result of resolving a tab's `ContextKind` before creating its CEF browser.
pub struct ResolvedContext {
    pub request_context: Option<RequestContext>,
    pub proxy: Option<RemoteProxyConfig>,
    /// Shared readiness flag (`true` immediately for `Default`; becomes `true` for isolated
    /// contexts ONLY when initialized, preferences verified via read-back, AND proxy is live).
    pub ready: Arc<AtomicBool>,
    /// True while a newly opened tab sits on placeholder `about:blank` waiting for its deferred
    /// initial URL so `TabLoadHandler` does not settle `loading: false` prematurely.
    pub deferred_initial: Arc<AtomicBool>,
    /// Monotonic generation token guarding deferred load/refusal outcomes against `tab_id` reuse.
    pub generation: u64,
    /// When `true`, open on `about:blank` and defer `initial_url` until context preferences verify.
    pub defer_initial_load: bool,
    /// Present when `resolve_with_hooks` rotated/unsuspended an existing `RemoteServer` context's
    /// proxy: `(server_id, new_config, activate_ready)`. Caller MUST sync `t.context` and
    /// `t.prompts.proxy` on all matching live tabs BEFORE flipping `activate_ready` to `true`.
    pub proxy_updated: Option<(String, RemoteProxyConfig, Option<Arc<AtomicBool>>)>,
}

fn create_isolated_context(
    proxy: Option<RemoteProxyConfig>,
    require_proxy: bool,
    ready_loads: Arc<Mutex<Vec<DeferredOutcome>>>,
    pump: Sender<crate::Event>,
    hooks: ContextHooks,
) -> Result<ContextEntry, &'static str> {
    let initialized = Arc::new(AtomicBool::new(false));
    let prefs_ok = Arc::new(AtomicBool::new(false));
    let suspended = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(AtomicBool::new(false));
    let proxy_arc = Arc::new(Mutex::new(proxy));
    let deferred_loads = Arc::new(Mutex::new(Vec::new()));
    let mut handler = IsolatedContextHandler::new(
        require_proxy,
        initialized.clone(),
        prefs_ok.clone(),
        suspended.clone(),
        ready.clone(),
        proxy_arc.clone(),
        ready_loads,
        deferred_loads.clone(),
        Arc::new(Mutex::new(hooks.on_initialized)),
        hooks.resource_filter,
        pump,
    );
    // Empty `cache_path` + `persist_session_cookies: 0` creates a strictly ephemeral in-memory
    // storage/cookie/cache/SW partition isolated from `OPENCODE_BROWSER_PROFILE` and extensions.
    let settings = RequestContextSettings {
        size: std::mem::size_of::<sys::_cef_request_context_settings_t>(),
        cache_path: CefString::default(),
        persist_session_cookies: 0,
        accept_language_list: CefString::default(),
        cookieable_schemes_list: CefString::default(),
        cookieable_schemes_exclude_defaults: i32::from(hooks.exclude_default_cookie_schemes),
    };
    let Some(ctx) = cef::request_context_create_context(Some(&settings), Some(&mut handler)) else {
        return Err("browser.context.unavailable");
    };
    Ok(ContextEntry {
        ctx,
        tabs: HashSet::new(),
        require_proxy,
        initialized,
        prefs_ok,
        suspended,
        ready,
        proxy: proxy_arc,
        deferred_loads,
    })
}
