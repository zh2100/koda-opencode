//! Profile cookie store management (`CefCookieManager`), persistence probe, "Sign out everywhere",
//! and loop-free two-way remote cookie mirroring (`link-machine.ts` parity).
//!
//! - Uses Chromium's real OS-backed encrypted cookie store (DPAPI on Windows, Keychain on macOS,
//!   Secret Service / KWallet on Linux — `--use-mock-keychain` is removed).
//! - Excludes the short-lived internal probe cookie (`cookie-check.opencode.invalid`) from all
//!   user-visible listings and remote mirrors.
//! - Keeps remote server partitions unlinked by default (`share_sign_ins = false`). When enabled,
//!   reconciles `Default` <-> each `RemoteServer` partition using `reconcile_cookie` (`link-machine.ts`),
//!   never mirroring `IsolatedPreview` contexts. Turning sharing off clears remote partition cookies.

mod operations;
mod sharing;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cef::rc::Rc;
use cef::{
    Basetime, CefString, CompletionCallback, Cookie, CookieManager, CookiePriority, CookieSameSite, CookieVisitor,
    DeleteCookiesCallback, ImplCompletionCallback, ImplCookieManager, ImplCookieVisitor, ImplDeleteCookiesCallback,
    ImplRequestContext, ImplSetCookieCallback, RequestContext, SetCookieCallback, WrapCompletionCallback,
    WrapCookieVisitor, WrapDeleteCookiesCallback, WrapSetCookieCallback, wrap_completion_callback, wrap_cookie_visitor,
    wrap_delete_cookies_callback, wrap_set_cookie_callback,
};

use crate::context::ContextPool;
use crate::engine::sign_in_gate::{HeldNav, SignInGates};
use crate::output::Output;
use crate::wire::{CookieSameSite as WireSameSite, EngineMsg, WireCookie};

pub const PROBE_COOKIE_HOST: &str = "cookie-check.opencode.invalid";
pub const PROBE_COOKIE_NAME: &str = "opencode_cookie_check";

/// Seconds between 1601-01-01 (Chromium's `base::Time` epoch) and 1970-01-01 (Unix epoch).
const WINDOWS_EPOCH_OFFSET_SECS: f64 = 11_644_473_600.0;
const MIRROR_POLL_INTERVAL: Duration = Duration::from_millis(1500);
const MAX_IMPORT_COOKIES: usize = 50_000;
const MAX_COOKIE_HOST: usize = 255;
const MAX_COOKIE_NAME: usize = 4096;
const MAX_COOKIE_VALUE: usize = 8192;
const MAX_COOKIE_PATH: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSide {
    Profile,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CookieKey {
    host: String,
    path: String,
    name: String,
}

impl CookieKey {
    fn from_cookie(c: &WireCookie) -> Self {
        Self { host: c.host.clone(), path: c.path.clone(), name: c.name.clone() }
    }
}

fn is_probe_cookie(c: &WireCookie) -> bool {
    c.host.trim_start_matches('.').eq_ignore_ascii_case(PROBE_COOKIE_HOST) && c.name == PROBE_COOKIE_NAME
}

fn now_unix_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

pub fn cookie_url(cookie: &WireCookie) -> String {
    let bare = cookie.host.trim_start_matches('.');
    let bracketed = if bare.contains(':') && !bare.starts_with('[') { format!("[{bare}]") } else { bare.to_owned() };
    let scheme = if cookie.secure { "https" } else { "http" };
    let path = if cookie.path.starts_with('/') { cookie.path.as_str() } else { "/" };
    format!("{scheme}://{bracketed}{path}")
}

fn to_cef_cookie(cookie: &WireCookie, now_secs: f64) -> Option<(String, Cookie)> {
    let bare = cookie.host.trim_start_matches('.');
    if bare.is_empty()
        || bare.len() > MAX_COOKIE_HOST
        || cookie.name.len() > MAX_COOKIE_NAME
        || cookie.value.len() > MAX_COOKIE_VALUE
        || cookie.path.len() > MAX_COOKIE_PATH
        || (cookie.name.is_empty() && cookie.value.is_empty())
    {
        return None;
    }
    if !valid_cookie_host(&cookie.host)
        || cookie.name.chars().any(|c| matches!(c, '\0' | '\r' | '\n'))
        || cookie.path.chars().any(|c| matches!(c, '\0' | '\r' | '\n'))
    {
        return None;
    }
    if let Some(exp) = cookie.expires
        && (!exp.is_finite() || exp <= now_secs)
    {
        return None;
    }
    let path = if cookie.path.starts_with('/') { cookie.path.as_str() } else { "/" };
    // Host-only cookies omit `domain` so Chromium binds them to the URL's host; `__Host-` cookies
    // must remain host-only per RFC 6265bis (`cookie.ts:58`).
    let domain = if cookie.host.starts_with('.') && !cookie.name.starts_with("__Host-") {
        CefString::from(cookie.host.as_str())
    } else {
        CefString::default()
    };
    let (has_expires, expires) = match cookie.expires {
        Some(sec) => {
            let micros = ((sec + WINDOWS_EPOCH_OFFSET_SECS) * 1_000_000.0).round() as i64;
            (1, Basetime { val: micros })
        }
        None => (0, Basetime { val: 0 }),
    };
    let same_site = match cookie.same_site {
        WireSameSite::Unspecified => CookieSameSite::UNSPECIFIED,
        WireSameSite::NoRestriction => CookieSameSite::NO_RESTRICTION,
        WireSameSite::Lax => CookieSameSite::LAX_MODE,
        WireSameSite::Strict => CookieSameSite::STRICT_MODE,
    };
    let cef_cookie = Cookie {
        size: std::mem::size_of::<cef::sys::_cef_cookie_t>(),
        name: CefString::from(cookie.name.as_str()),
        value: CefString::from(cookie.value.as_str()),
        domain,
        path: CefString::from(path),
        secure: i32::from(cookie.secure),
        httponly: i32::from(cookie.http_only),
        creation: Basetime { val: 0 },
        last_access: Basetime { val: 0 },
        has_expires,
        expires,
        same_site,
        priority: CookiePriority::MEDIUM,
    };
    let url = cookie_url(cookie);
    // The URL Chromium binds the cookie to must name exactly this host: no user info, no port.
    let parsed = url::Url::parse(&url).ok()?;
    let same_host = match parsed.host()? {
        url::Host::Domain(d) => d.eq_ignore_ascii_case(bare),
        url::Host::Ipv4(ip) => bare.parse::<std::net::Ipv4Addr>().is_ok_and(|b| b == ip),
        url::Host::Ipv6(ip) => {
            bare.trim_start_matches('[').trim_end_matches(']').parse::<std::net::Ipv6Addr>().is_ok_and(|b| b == ip)
        }
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() || !same_host {
        return None;
    }
    Some((url, cef_cookie))
}

/// A cookie host a browser would store (`browser_pane::cookies::format::valid_cookie_host`, kept in
/// step): a plain hostname or an IP literal, at most one leading dot; never `user@host`, `?`, `#`,
/// `%`, a port, a stray `:`, controls or spaces.
fn valid_cookie_host(host: &str) -> bool {
    let bare = host.strip_prefix('.').unwrap_or(host);
    if bare.is_empty() || bare.len() > 253 {
        return false;
    }
    if let Some(inner) = bare.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return inner.parse::<std::net::Ipv6Addr>().is_ok();
    }
    if bare.contains(':') {
        return bare.parse::<std::net::Ipv6Addr>().is_ok();
    }
    bare.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

fn from_cef_cookie(c: &Cookie) -> WireCookie {
    let expires = if c.has_expires != 0 && c.expires.val > 0 {
        Some((c.expires.val as f64) / 1_000_000.0 - WINDOWS_EPOCH_OFFSET_SECS)
    } else {
        None
    };
    let same_site = if c.same_site == CookieSameSite::NO_RESTRICTION {
        WireSameSite::NoRestriction
    } else if c.same_site == CookieSameSite::LAX_MODE {
        WireSameSite::Lax
    } else if c.same_site == CookieSameSite::STRICT_MODE {
        WireSameSite::Strict
    } else {
        WireSameSite::Unspecified
    };
    let path = c.path.to_string();
    WireCookie {
        host: c.domain.to_string(),
        name: c.name.to_string(),
        value: c.value.to_string(),
        path: if path.is_empty() { "/".to_owned() } else { path },
        secure: c.secure != 0,
        http_only: c.httponly != 0,
        expires,
        same_site,
    }
}

fn same_cookie(a: Option<&WireCookie>, b: Option<&WireCookie>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.value == b.value
                && a.secure == b.secure
                && a.http_only == b.http_only
                && a.same_site == b.same_site
                && a.expires.map(|x| x.round() as i64) == b.expires.map(|x| x.round() as i64)
        }
        _ => false,
    }
}

struct CookieStep {
    base: Option<WireCookie>,
    write: Option<(LinkSide, Option<WireCookie>)>,
}

/// Exact port of upstream `link-machine.ts::reconcileCookie`.
fn reconcile_cookie(
    base: Option<&WireCookie>,
    profile: Option<&WireCookie>,
    other: Option<&WireCookie>,
    changed: LinkSide,
) -> CookieStep {
    if same_cookie(profile, other) {
        return CookieStep { base: profile.cloned(), write: None };
    }
    let profile_moved = !same_cookie(profile, base);
    let other_moved = !same_cookie(other, base);
    let from = if profile_moved && other_moved {
        changed
    } else if profile_moved {
        LinkSide::Profile
    } else {
        LinkSide::Other
    };
    let cookie = match from {
        LinkSide::Profile => profile.cloned(),
        LinkSide::Other => other.cloned(),
    };
    let to = match from {
        LinkSide::Profile => LinkSide::Other,
        LinkSide::Other => LinkSide::Profile,
    };
    CookieStep { base: cookie.clone(), write: Some((to, cookie)) }
}

// --- Zero-cookie-safe CEF visitor & completion callbacks ---

struct VisitDone {
    cookies: Mutex<Vec<WireCookie>>,
    include_probe: bool,
    on_done: Mutex<Option<Box<dyn FnOnce(Vec<WireCookie>) + Send>>>,
}

impl Drop for VisitDone {
    fn drop(&mut self) {
        if let Some(cb) = self.on_done.lock().unwrap().take() {
            let cookies = std::mem::take(&mut *self.cookies.lock().unwrap());
            cb(cookies);
        }
    }
}

wrap_cookie_visitor! {
    struct CollectCookiesVisitor {
        state: Arc<VisitDone>,
    }

    impl CookieVisitor {
        fn visit(
            &self,
            cookie: Option<&Cookie>,
            _count: std::os::raw::c_int,
            _total: std::os::raw::c_int,
            _delete_cookie: Option<&mut std::os::raw::c_int>,
        ) -> std::os::raw::c_int {
            if let Some(c) = cookie {
                let wire = from_cef_cookie(c);
                if self.state.include_probe || !is_probe_cookie(&wire) {
                    self.state.cookies.lock().unwrap().push(wire);
                }
            }
            1
        }
    }
}

pub(crate) fn visit_all<F>(mgr: &CookieManager, include_probe: bool, on_done: F)
where
    F: FnOnce(Vec<WireCookie>) + Send + 'static,
{
    let state = Arc::new(VisitDone {
        cookies: Mutex::new(Vec::new()),
        include_probe,
        on_done: Mutex::new(Some(Box::new(on_done))),
    });
    let mut visitor = CollectCookiesVisitor::new(state);
    if mgr.visit_all_cookies(Some(&mut visitor)) == 0 {
        // `visitor` drops immediately and triggers `VisitDone::drop` with an empty list.
    }
}

struct CompletionOnce {
    cb: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Drop for CompletionOnce {
    fn drop(&mut self) {
        if let Some(cb) = self.cb.lock().unwrap().take() {
            cb();
        }
    }
}

wrap_completion_callback! {
    struct OnceCompletion {
        inner: Arc<CompletionOnce>,
    }

    impl CompletionCallback {
        fn on_complete(&self) {
            if let Some(cb) = self.inner.cb.lock().unwrap().take() {
                cb();
            }
        }
    }
}

pub(crate) fn completion_cb<F: FnOnce() + Send + 'static>(cb: F) -> CompletionCallback {
    OnceCompletion::new(Arc::new(CompletionOnce { cb: Mutex::new(Some(Box::new(cb))) }))
}

struct SetOnce {
    cb: Mutex<Option<Box<dyn FnOnce(bool) + Send>>>,
}

impl Drop for SetOnce {
    fn drop(&mut self) {
        if let Some(cb) = self.cb.lock().unwrap().take() {
            cb(false);
        }
    }
}

wrap_set_cookie_callback! {
    struct OnceSetCookie {
        inner: Arc<SetOnce>,
    }

    impl SetCookieCallback {
        fn on_complete(&self, success: std::os::raw::c_int) {
            if let Some(cb) = self.inner.cb.lock().unwrap().take() {
                cb(success != 0);
            }
        }
    }
}

fn set_cookie_cb<F: FnOnce(bool) + Send + 'static>(cb: F) -> SetCookieCallback {
    OnceSetCookie::new(Arc::new(SetOnce { cb: Mutex::new(Some(Box::new(cb))) }))
}

struct DeleteOnce {
    cb: Mutex<Option<Box<dyn FnOnce(i32) + Send>>>,
}

impl Drop for DeleteOnce {
    fn drop(&mut self) {
        if let Some(cb) = self.cb.lock().unwrap().take() {
            cb(-1);
        }
    }
}

wrap_delete_cookies_callback! {
    struct OnceDeleteCookies {
        inner: Arc<DeleteOnce>,
    }

    impl DeleteCookiesCallback {
        fn on_complete(&self, num_deleted: std::os::raw::c_int) {
            if let Some(cb) = self.inner.cb.lock().unwrap().take() {
                cb(num_deleted);
            }
        }
    }
}

fn delete_cookies_cb<F: FnOnce(i32) + Send + 'static>(cb: F) -> DeleteCookiesCallback {
    OnceDeleteCookies::new(Arc::new(DeleteOnce { cb: Mutex::new(Some(Box::new(cb))) }))
}

// --- Controller & Mirror ---

/// Why a mirror ended (`MirrorPartition::cancel`): still mirroring, sharing turned off, or signed out
/// everywhere. A reconcile in flight reads it before every read and write, as official's
/// `state.stopped` (`profile/link.ts:51,55`), and once its last write lands it removes what it
/// raced in (`stop(forget)` waits for the queues first, `link.ts:104-115`).
const LIVE: u8 = 0;
const STOPPED: u8 = 1;
const SIGNED_OUT: u8 = 2;

struct MirrorPartition {
    base: Arc<Mutex<HashMap<CookieKey, WireCookie>>>,
    in_flight: Arc<AtomicBool>,
    /// Set once the partition's first profile -> remote sign-in copy ends (finished, failed, or cancelled).
    initial_settled: Arc<AtomicBool>,
    pending_side: Arc<Mutex<Option<LinkSide>>>,
    cancel: Arc<AtomicU8>,
}

impl MirrorPartition {
    fn new() -> Self {
        Self {
            base: Arc::new(Mutex::new(HashMap::new())),
            in_flight: Arc::new(AtomicBool::new(false)),
            initial_settled: Arc::new(AtomicBool::new(false)),
            pending_side: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicU8::new(LIVE)),
        }
    }
}

/// Marks a partition's initial profile -> remote sign-in copy settled on drop (whether the copy
/// finished, wrote zero cookies, failed, or was cancelled) and wakes the engine loop immediately
/// so held HTTP/HTTPS navigations release without stalling (`UP-151`, official `profile/link.ts`).
struct InitialCopyGuard {
    settled: Arc<AtomicBool>,
    pump: Sender<crate::Event>,
}

impl Drop for InitialCopyGuard {
    fn drop(&mut self) {
        if !self.settled.swap(true, Ordering::AcqRel) {
            let _ = self.pump.send(crate::Event::Pump(0));
        }
    }
}

/// A cookie for this machine's own loopback (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`):
/// on a remote server's partition it belongs to that other machine, so it never crosses the mirror
/// either way (stricter than official's `link.ts`, which mirrors every key).
fn is_loopback_host(host: &str) -> bool {
    // `.localhost.` and `[::ffff:127.0.0.1]` are the same hosts as `localhost` and `127.0.0.1`.
    let h = host
        .trim_start_matches('.')
        .trim_end_matches('.')
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    h == "localhost"
        || h.ends_with(".localhost")
        || match h.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V6(v6)) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()),
            Ok(ip) => ip.is_loopback(),
            Err(_) => false,
        }
}

/// Counts what still acts on a remote partition from an ended mirror (a batch of writes in flight,
/// a wipe queued): while it is above zero no new mirror starts there, so an old batch's wipe can
/// never land after a new mirror seeded the partition and read as the remote signing out of
/// everything (which would delete the person's own sign-ins from the profile).
struct Draining {
    count: Arc<AtomicUsize>,
    pump: Sender<crate::Event>,
}

impl Draining {
    fn new(count: Arc<AtomicUsize>, pump: Sender<crate::Event>) -> Self {
        Self { count, pump }
    }

    fn start(&self) -> DrainGuard {
        self.count.fetch_add(1, Ordering::AcqRel);
        DrainGuard { count: self.count.clone(), pump: self.pump.clone() }
    }
}

/// Ends one draining action when dropped (after its callback ran, or with it if it never runs),
/// waking the engine loop when draining reaches zero so any waiting initial copy starts immediately.
struct DrainGuard {
    count: Arc<AtomicUsize>,
    pump: Sender<crate::Event>,
}

impl Drop for DrainGuard {
    fn drop(&mut self) {
        if self.count.fetch_sub(1, Ordering::AcqRel) == 1 {
            let _ = self.pump.send(crate::Event::Pump(0));
        }
    }
}

pub struct CookieController {
    share_sign_ins: bool,
    mirrors: HashMap<String, MirrorPartition>,
    /// Per remote partition: actions of ended mirrors still running (`Draining`).
    draining: HashMap<String, Arc<AtomicUsize>>,
    /// Per-partition readiness gate holding initial remote HTTP/HTTPS navigations until the
    /// initial async sign-in copy settles (`UP-151`, official `pane.ts:889-891`).
    gates: SignInGates,
    /// Navigations released from `gates` ready to be dispatched by `EngineManager`.
    released_loads: Vec<HeldNav>,
    dirty_all_profile: Arc<AtomicBool>,
    last_periodic: Instant,
    pump: Sender<crate::Event>,
}

impl CookieController {
    pub fn new(pump: Sender<crate::Event>) -> Self {
        Self {
            share_sign_ins: false,
            mirrors: HashMap::new(),
            draining: HashMap::new(),
            gates: SignInGates::default(),
            released_loads: Vec::new(),
            dirty_all_profile: Arc::new(AtomicBool::new(false)),
            last_periodic: Instant::now(),
            pump,
        }
    }

    /// Ensures the initial profile -> remote sign-in copy has been armed and started for
    /// `partition` when sharing is on (called when a `RemoteServer` tab opens).
    pub fn ensure_initial_copy(&mut self, contexts: &ContextPool, partition: &str) {
        if !self.share_sign_ins {
            return;
        }
        let partition = partition.trim();
        let Some(ctx) = contexts.remote_context(partition) else {
            return;
        };
        if !self.mirrors.contains_key(partition) {
            self.gates.begin_copy(partition, Instant::now());
        }
        self.reconcile_partition(partition, ctx, LinkSide::Profile, None);
    }

    /// Holds an HTTP/HTTPS navigation on `partition` while its initial sign-in copy is still in
    /// flight; non-HTTP URLs and already-settled partitions return `false` immediately.
    pub fn gate_navigation(&mut self, partition: &str, nav: HeldNav) -> bool {
        let partition = partition.trim();
        self.sync_partition_settled(partition);
        self.gates.gate_navigation(partition, nav)
    }

    /// Cancels any queued sign-in navigation for `tab_id` without stopping the partition's copy.
    pub fn cancel_tab_gate(&mut self, tab_id: u64) -> bool {
        self.released_loads.retain(|nav| nav.tab_id != tab_id);
        self.gates.cancel_tab(tab_id)
    }

    /// Whether `tab_id` currently has a navigation queued in a partition's sign-in gate.
    pub fn is_tab_gated(&self, tab_id: u64) -> bool {
        self.gates.is_tab_held(tab_id)
    }

    /// Drains navigations released when a partition's initial copy finished, failed, timed out,
    /// or sharing was turned off.
    pub fn take_released_loads(&mut self) -> Vec<HeldNav> {
        std::mem::take(&mut self.released_loads)
    }

    fn sync_partition_settled(&mut self, partition: &str) {
        if self.mirrors.get(partition).is_some_and(|m| m.initial_settled.load(Ordering::Acquire))
            && self.gates.is_copying(partition)
        {
            self.released_loads.extend(self.gates.settle(partition));
        }
    }

    fn settle_gate_if_unstarted(&mut self, partition: &str) {
        if !self.mirrors.contains_key(partition) && self.gates.is_copying(partition) {
            self.released_loads.extend(self.gates.settle(partition));
            if !self.released_loads.is_empty() {
                let _ = self.pump.send(crate::Event::Pump(0));
            }
        }
    }
}

/// Runs `done` once, when the last of its parts ends, with whether every part succeeded. A part
/// dropped without running counts as failed (`completion_cb`'s drop runs it).
pub(crate) struct Join {
    left: AtomicUsize,
    ok: AtomicBool,
    done: Mutex<Option<Box<dyn FnOnce(bool) + Send>>>,
}

impl Join {
    pub(crate) fn new(parts: usize, done: Box<dyn FnOnce(bool) + Send>) -> Arc<Join> {
        Arc::new(Join { left: AtomicUsize::new(parts), ok: AtomicBool::new(true), done: Mutex::new(Some(done)) })
    }
}

pub(crate) trait JoinPart {
    fn part(&self) -> Box<dyn FnOnce(bool) + Send>;
}

impl JoinPart for Arc<Join> {
    fn part(&self) -> Box<dyn FnOnce(bool) + Send> {
        let join = self.clone();
        Box::new(move |ok| {
            if !ok {
                join.ok.store(false, Ordering::Release);
            }
            if join.left.fetch_sub(1, Ordering::AcqRel) == 1
                && let Some(done) = join.done.lock().unwrap().take()
            {
                done(join.ok.load(Ordering::Acquire));
            }
        })
    }
}
