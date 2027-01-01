//! Process-wide local Koda background service manager
//! (packages/desktop/src/main/service/background-service.ts,
//! background-service-machine.ts, sidecar-probe.ts).
//!
//! Driven by the explicit opencode_servers::sidecar state machine:
//! - On launch, probes the Koda service registration and the legacy `opencode` fallback; if found, adopts
//!   it immediately and verifies/upgrades it in the background.
//! - If none is running (or the registered service is dead/incompatible), spawns
//!   koda-cli serve --service detached via service::ensure and waits for it to register and
//!   answer /api/info.
//! - Every window shares the single in-flight connect/reconnect attempt and moves automatically
//!   whenever Effect::Publish reports a new origin or password.

#![deny(unsafe_code)]

mod cli;
mod process;
mod pty_handoff;
mod reasoning;
mod service;
mod shell_env;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once, OnceLock, mpsc};
use std::time::Duration;

use opencode_kit::client::Server;
use opencode_kit::servers::HttpBase;
use opencode_servers::sidecar::{self as machine, ConnectMode, Effect, Event, ReplyId};
use rune::machine::Attempt;
use serde_json::Value;

struct Inner {
    state: machine::State,
    next_reply: ReplyId,
    waiters: HashMap<ReplyId, mpsc::Sender<Result<HttpBase, String>>>,
    published: Option<HttpBase>,
    verified_preview: Option<HttpBase>,
    published_version: u64,
    retry_notice: Option<String>,
    wakers: Vec<rune::Waker>,
}

struct Manager {
    inner: Mutex<Inner>,
    disposed: AtomicBool,
}

static MANAGER: OnceLock<Manager> = OnceLock::new();
static STARTED: Once = Once::new();

// Koda Ultra is archived after repeated upstream blocking. Keep its ledger and
// migration code on disk, but never activate its managed service contract.
const ULTRA_ARCHIVED: bool = true;

/// Whether this process manages its own local Koda background service (windowed runs with no
/// explicit --server, OPENCODE_SERVER_URL, --fixture, or --demo).
pub fn managed() -> bool {
    if crate::headless() || crate::arg("--server").is_some() || crate::arg("--fixture").is_some() || crate::demo::requested() {
        return false;
    }
    let explicit_env = std::env::var_os("OPENCODE_SERVER_URL")
        .and_then(|v| v.into_string().ok())
        .is_some_and(|v| !v.trim().is_empty());
    !explicit_env
}

/// Starts the background service machine at process boot (before the first window opens),
/// matching startSidecarProbe + BackgroundServiceMachine.make in official Desktop.
pub fn start() {
    if !managed() {
        return;
    }
    let _ = manager();
}

/// Waits for (or starts) the local background service (BackgroundService.connection).
pub fn connection() -> Result<Server, String> {
    request(false)
}

/// Reconnects to (or restarts) the local background service (BackgroundService.reconnect).
pub fn reconnect() -> Result<Server, String> {
    request(true)
}

/// Resolves the Koda CLI command and service environment identically to [`ensure_service`]:
/// bundled/staged `koda-cli` first, then login-shell `PATH`, standard install locations, and
/// official Desktop's CLI (mirroring official Desktop's `ctx.cli` in
/// `packages/gui-plugins/src/pairing/main.ts:76-81`).
pub fn resolve_cli_command() -> (Option<Vec<String>>, BTreeMap<String, String>) {
    let (_, isolated) = server_flags();
    let env = shell_env::service_env(isolated);
    let command = cli::resolve(&env, isolated).ok().map(|c| c.command).filter(|c| !c.is_empty());
    (command, env)
}

/// Non-blocking CLI command resolution for `App:CliCommand()`: uses the cached resolved CLI or
/// fast path lookup without spawning `--version` on the UI thread.
pub fn cached_cli_command() -> Option<Vec<String>> {
    let (_, isolated) = server_flags();
    let env = shell_env::service_env(isolated);
    cli::resolve_fast(&env, isolated).filter(|c| !c.is_empty())
}

/// Full user environment merged with the cached Unix login-shell environment, or `None` on
/// Windows or when the login shell probe is unavailable.
pub fn login_env() -> Option<BTreeMap<String, String>> {
    shell_env::login_env()
}

/// Latest published local background service, if any (non-blocking).
pub fn current() -> Option<Server> {
    let m = MANAGER.get()?;
    let inner = m.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    inner.published.as_ref().map(server_from_http)
}

/// Monotonic version bumped whenever Effect::Publish updates the active sidecar endpoint.
pub fn published_version() -> u64 {
    let Some(m) = MANAGER.get() else { return 0 };
    m.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).published_version
}

/// Surfaces any pending sidecar spawn/replace retry notice to the desktop status bar and toast.
pub fn poll_notice(s: &mut crate::App) {
    let Some(m) = MANAGER.get() else { return };
    let notice = m
        .inner
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retry_notice
        .take();
    if let Some(msg) = notice {
        *s.diag.status = msg.clone();
        crate::status_toast::say(s, "Restarting background service", &msg);
    }
}

fn report_retry_notice(message: String) {
    let Some(m) = MANAGER.get() else { return };
    let wake_list = {
        let mut inner = m.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.retry_notice = Some(message);
        inner.wakers.clone()
    };
    for w in wake_list {
        w();
    }
}

/// Registers a window waker so background Publish events (e.g. Verify replacing an older
/// service) wake the window promptly.
pub fn register_wake(wake: rune::Waker) {
    let Some(m) = MANAGER.get() else { return };
    let mut inner = m.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if inner.wakers.len() >= 16 {
        inner.wakers.remove(0);
    }
    inner.wakers.push(wake);
}

/// Disposes waiters on app quit without stopping the detached background service daemon
/// (matching official background-service-machine.ts:346).
pub fn dispose() {
    let Some(m) = MANAGER.get() else { return };
    m.disposed.store(true, Ordering::Relaxed);
    dispatch(m, Event::Disposed);
}

/// Disposes waiters on app quit and stops the local background service when the user
/// turned off "Keep running in the background" (`packages/desktop/src/main/service/background-service.ts:48-57`,
/// `opencode#66499`). Never stops a reused development server.
pub fn shutdown_on_quit(stop_service: bool) {
    dispose();
    if !stop_service || !managed() {
        return;
    }
    let (reuse, isolated) = server_flags();
    // A reused development server belongs to whoever started it (`background-service.ts:123`).
    if reuse {
        return;
    }
    let env = shell_env::cached_service_env(isolated);
    let Some(file) = registration_file(false, isolated, Some(&env)) else { return };
    if let Err(err) = service::stop(&file, service::PtyMode::Clear, service::DEFAULT_TIMING) {
        eprintln!("koda: failed to stop local background service on quit: {err}");
    }
    if let Some(alias) = registration_alias(&file) {
        let _ = std::fs::remove_file(alias);
    }
}

fn server_from_http(http: &HttpBase) -> Server {
    let s = Server::anonymous(&http.url);
    match &http.password {
        Some(pw) if !pw.is_empty() => s.with_password(pw),
        _ => s,
    }
}

fn manager() -> &'static Manager {
    let initial_connect = Mutex::new(None);
    let mgr = MANAGER.get_or_init(|| {
        let (state, initial_fx) = machine::State::new();
        for effect in initial_fx {
            if let Effect::Connect { attempt, mode } = effect {
                *initial_connect.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((attempt, mode));
            }
        }
        Manager {
            inner: Mutex::new(Inner {
                state,
                next_reply: 0,
                waiters: HashMap::new(),
                published: None,
                verified_preview: None,
                published_version: 0,
                retry_notice: None,
                wakers: Vec::new(),
            }),
            disposed: AtomicBool::new(false),
        }
    });
    // Start the initial connect worker only after MANAGER is initialized so the thread never
    // observes MANAGER.get() == None.
    STARTED.call_once(|| {
        let (attempt, mode) = initial_connect
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .unwrap_or((Attempt(1), ConnectMode::Initial));
        spawn_connect(attempt, mode);
    });
    mgr
}

fn request(is_reconnect: bool) -> Result<Server, String> {
    let m = manager();
    let (tx, rx) = mpsc::channel();
    let reply_id = {
        let mut inner = m.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.next_reply = inner.next_reply.wrapping_add(1);
        let id = inner.next_reply;
        inner.waiters.insert(id, tx);
        id
    };
    let event = if is_reconnect { Event::ReconnectRequested(reply_id) } else { Event::ConnectionRequested(reply_id) };
    dispatch(m, event);
    rx.recv()
        .unwrap_or_else(|_| Err(machine::DISPOSED_ERROR.into()))
        .map(|http| server_from_http(&http))
}

fn dispatch(m: &Manager, event: Event) {
    let mut replies_ok: Vec<(mpsc::Sender<Result<HttpBase, String>>, HttpBase)> = Vec::new();
    let mut replies_err: Vec<(mpsc::Sender<Result<HttpBase, String>>, String)> = Vec::new();
    let mut connects: Vec<(Attempt, ConnectMode)> = Vec::new();
    let mut verifies: Vec<Attempt> = Vec::new();
    let mut wake_list: Vec<rune::Waker> = Vec::new();

    {
        let mut inner = m.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fx = machine::step(&mut inner.state, event);
        for effect in fx {
            match effect {
                Effect::Connect { attempt, mode } => connects.push((attempt, mode)),
                Effect::Verify { attempt } => verifies.push(attempt),
                Effect::Publish(data) => {
                    inner.published = Some(data);
                    inner.published_version = inner.published_version.wrapping_add(1);
                    inner.retry_notice = None;
                    wake_list = inner.wakers.clone();
                }
                Effect::Resolve { replies, data } => {
                    for id in replies {
                        if let Some(tx) = inner.waiters.remove(&id) {
                            replies_ok.push((tx, data.clone()));
                        }
                    }
                }
                Effect::Reject { replies, error } => {
                    for id in replies {
                        if let Some(tx) = inner.waiters.remove(&id) {
                            replies_err.push((tx, error.clone()));
                        }
                    }
                }
            }
        }
    }

    for (tx, data) in replies_ok {
        tx.send(Ok(data)).ok();
    }
    for (tx, err) in replies_err {
        tx.send(Err(err)).ok();
    }
    for w in wake_list {
        w();
    }
    for (attempt, mode) in connects {
        spawn_connect(attempt, mode);
    }
    for attempt in verifies {
        spawn_verify(attempt);
    }
}

fn spawn_connect(attempt: Attempt, mode: ConnectMode) {
    let _ = std::thread::Builder::new().name("koda-sidecar".into()).spawn(move || {
        let Some(m) = MANAGER.get() else { return };
        let (reuse, _) = server_flags();
        let reasoning_ready = reuse || match reasoning::sync() {
            Ok(()) => true,
            Err(error) => {
                eprintln!("koda: could not update the reasoning plugin: {error}");
                false
            }
        };
        // The fast registration probe cannot establish the managed Ultra contract. In preview
        // mode it would adopt an already-running ordinary service before ensure_service had a
        // chance to load the Koda plugin, validate the catalog, and set verified_preview.
        if mode == ConnectMode::Initial && reasoning_ready && !preview_requested()
            && let Some(data) = probe_initial()
        {
            dispatch(m, Event::ProbeSucceeded { attempt, data });
            return;
        }
        match ensure_service(mode, &m.disposed) {
            Ok(data) => dispatch(m, Event::ConnectSucceeded { attempt, data }),
            Err(error) => {
                eprintln!("koda: local background service failed: {error}");
                dispatch(m, Event::ConnectFailed { attempt, error });
            }
        }
    });
}

fn spawn_verify(attempt: Attempt) {
    let _ = std::thread::Builder::new().name("koda-sidecar-verify".into()).spawn(move || {
        let Some(m) = MANAGER.get() else { return };
        match ensure_service(ConnectMode::Initial, &m.disposed) {
            Ok(data) => dispatch(m, Event::VerifySucceeded { attempt, data }),
            Err(error) => {
                eprintln!("koda: local background service verification failed: {error}");
                dispatch(m, Event::VerifyFailed { attempt, error });
            }
        }
    });
}

/// Fast non-spawning initial probe (packages/desktop/src/main/service/sidecar-probe.ts,
/// background-service.ts:44-50).
fn probe_initial() -> Option<HttpBase> {
    let (reuse, isolated) = server_flags();
    let required = if reuse || isolated { None } else { cli::bundled_probe_version() };
    for file in registration_candidates(reuse, isolated, None)? {
        let Some(endpoint) = service::discover(&file, required.as_deref()) else { continue };
        if !legacy_image_generation_disabled(&endpoint) {
            eprintln!("koda: replacing a background service that still exposes generate_image");
            continue;
        }
        let Some(password) = endpoint.password.filter(|p| !p.is_empty()) else { continue };
        let Some(origin) = service::normalize_origin(&endpoint.url) else { continue };
        return Some(HttpBase { url: origin, password: Some(password) });
    }
    None
}

fn server_flags() -> (bool, bool) {
    let packaged = !cfg!(debug_assertions);
    let flag = |k: &str| std::env::var_os(k).is_some_and(|v| v == "1");
    let reuse = !packaged && flag("OPENCODE_DESKTOP_REUSE_SERVER");
    let isolated = !packaged && !reuse && flag("OPENCODE_DESKTOP_ISOLATED_SERVER");
    (reuse, isolated)
}

fn preview_requested() -> bool {
    let (reuse, _) = server_flags();
    !ULTRA_ARCHIVED && cfg!(debug_assertions)
        && !reuse
        && std::env::var_os("KODA_ULTRA_PREVIEW").is_some_and(|v| v == "1")
}

fn managed_catalog_ready(endpoint: &service::Endpoint, registration: &std::path::Path) -> bool {
    let Some(origin) = service::normalize_origin(&endpoint.url) else { return false };
    let mut server = Server::anonymous(&origin);
    if let Some(password) = endpoint.password.as_deref() {
        server = server.with_password(password);
    }

    let Some(config_dir) = registration
        .parent()
        .and_then(std::path::Path::parent)
        .and_then(std::path::Path::parent)
        .map(|service_root| service_root.join("config"))
    else {
        return false;
    };
    let directory = crate::arg("--directory").filter(|dir| !dir.trim().is_empty());
    let location = match directory.as_deref() {
        Some(directory) => server.get_ready_with_location("/api/location", directory).ok(),
        None => server.get_ready("/api/location").ok(),
    };
    let Some(location) = location else { return false };
    let Some(location) = opencode_kit::project::parse_location(&location) else { return false };
    let mut config = None;
    let mut providers = None;
    let mut models = None;
    // The listener becomes ready before the location's plugin supervisor finishes its first
    // activation. A cold location therefore reports empty catalogs for a short period.
    for attempt in 0..12 {
        config = server.get_ready_with_location("/api/config", &location.directory).ok();
        let plugins = server.get_ready_with_location("/api/plugin", &location.directory).ok();
        providers = server.get_ready_with_location("/api/provider", &location.directory).ok();
        models = server.get_ready_with_location("/api/model", &location.directory).ok();
        if config.as_ref().and_then(response_items).is_some_and(|items| !items.is_empty())
            && plugins.as_ref().and_then(response_items).is_some_and(|items| !items.is_empty())
            && providers.as_ref().and_then(response_items).is_some_and(|items| !items.is_empty())
            && models.as_ref().and_then(response_items).is_some_and(|items| !items.is_empty())
            && providers.as_ref().is_some_and(|value| models.as_ref().is_some_and(|models| managed_model_ready(value, models)))
        {
            break;
        }
        if attempt + 1 < 12 {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    let Some(config) = config else { return false };
    let Some(documents) = response_items(&config) else { return false };
    if documents.iter().any(|entry| {
        entry["type"].as_str() == Some("document")
            && entry["path"].as_str().is_some_and(|path| !path.trim().is_empty() && {
                !same_path(std::path::Path::new(path).parent().unwrap_or_else(|| std::path::Path::new(path)), &config_dir)
            })
    }) {
        return false;
    }

    let Some(providers) = providers else { return false };
    let Some(models) = models else { return false };
    managed_model_ready(&providers, &models)
}

fn managed_model_ready(providers: &Value, models: &Value) -> bool {
    let Some(providers) = response_items(providers) else { return false };
    let Some(models) = response_items(models) else { return false };
    models.iter().any(|model| {
        let provider_id = model["providerID"].as_str();
        let provider_present = provider_id.is_some_and(|id| providers.iter().any(|provider| provider["id"].as_str() == Some(id)));
        let capability = model["experimental"]["kodaUltra"].as_str();
        let valid_capability = capability.is_some_and(|value| {
            let Some(token) = value.strip_prefix("koda.ultra.v1:") else { return false };
            token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
        let Some(variants) = model["variants"].as_array() else { return false };
        let has_xhigh = variants.iter().any(|variant| variant["id"].as_str() == Some("xhigh"));
        let has_ultra = variants.iter().any(|variant| variant["id"].as_str() == Some("koda-ultra"));
        provider_present
            && valid_capability
            && has_xhigh
            && has_ultra
    })
}

fn response_items(value: &Value) -> Option<&Vec<Value>> {
    value.as_array().or_else(|| value.get("data").and_then(Value::as_array))
}

fn same_path(left: &std::path::Path, right: &std::path::Path) -> bool {
    let left = std::fs::canonicalize(left).unwrap_or_else(|_| left.to_path_buf());
    let right = std::fs::canonicalize(right).unwrap_or_else(|_| right.to_path_buf());
    if cfg!(windows) {
        left.to_string_lossy().eq_ignore_ascii_case(&right.to_string_lossy())
    } else {
        left == right
    }
}

/// The preview requires both the managed launch and the live sidecar credentials.
pub(crate) fn ultra_preview(server: &Server) -> bool {
    if ULTRA_ARCHIVED || !cfg!(debug_assertions) || !server.is_local() || server.auth_header().is_none() { return false; }
    let Some(manager) = MANAGER.get() else { return false };
    let inner = manager.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    inner.verified_preview.as_ref().is_some_and(|http| {
        inner.published.as_ref() == Some(http) && http.url == server.base
            && service::auth_header(http.password.as_deref()).as_deref() == server.auth_header()
    })
}

fn lookup_env(env: Option<&BTreeMap<String, String>>, key: &str) -> Option<std::ffi::OsString> {
    let Some(map) = env else {
        return std::env::var_os(key);
    };
    map.get(key)
        .or_else(|| {
            if cfg!(windows) {
                map.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
            } else {
                None
            }
        })
        .map(std::ffi::OsString::from)
}

fn registration_candidates(reuse: bool, isolated: bool, env: Option<&BTreeMap<String, String>>) -> Option<Vec<PathBuf>> {
    let var = |k: &str| lookup_env(env, k);
    if reuse {
        if let Some(custom) = var("OPENCODE_DESKTOP_REUSE_SERVICE_FILE").filter(|v| !v.is_empty()) {
            return Some(vec![PathBuf::from(custom)]);
        }
        return service::state_dir_with(var).map(|d| vec![d.join("koda").join("service.json"), d.join("opencode").join("service.json")]);
    }
    let state = if isolated {
        crate::dirs::data()?.join("service").join("state")
    } else if env.is_none() {
        // The initial probe runs before the service environment is assembled. Resolve the same
        // Koda-owned state folder that `service_env` will inject for the eventual spawn.
        crate::dirs::data().map(|d| d.join("service").join("state")).or_else(|| service::state_dir_with(var))?
    } else {
        service::state_dir_with(var)?
    };
    let local = var("OPENCODE_DESKTOP_SERVER_CHANNEL").is_some_and(|v| v == "local");
    let name = if local { "service-local.json" } else { "service.json" };
    Some(vec![state.join("koda").join(name), state.join("opencode").join(name)])
}

/// The legacy CLI still writes under `<state>/opencode`. Keep that as the write target while
/// reading the Koda path first and mirroring successful registrations for the next launch.
fn registration_file(reuse: bool, isolated: bool, env: Option<&BTreeMap<String, String>>) -> Option<PathBuf> {
    registration_candidates(reuse, isolated, env)?.pop()
}

fn registration_alias(file: &PathBuf) -> Option<PathBuf> {
    let parent = file.parent()?;
    if parent.file_name().and_then(|name| name.to_str()) != Some("opencode") {
        return None;
    }
    Some(parent.with_file_name("koda").join(file.file_name()?))
}

fn mirror_registration(file: &PathBuf) {
    let Some(alias) = registration_alias(file) else { return };
    let Some(parent) = alias.parent() else { return };
    if std::fs::create_dir_all(parent).is_ok() {
        let _ = std::fs::copy(file, alias);
    }
}

/// BackgroundService.ensure (packages/desktop/src/main/service/background-service.ts:52-156).
fn ensure_service(mode: ConnectMode, disposed: &AtomicBool) -> Result<HttpBase, String> {
    let (reuse, isolated) = server_flags();
    let mut env = shell_env::service_env(isolated);
    let resolved = cli::resolve(&env, isolated)?;
    env.remove("KODA_ULTRA_MANAGED");
    let reasoning_ready = reuse || match reasoning::sync() {
        Ok(()) => true,
        Err(error) => {
            eprintln!("koda: could not update the reasoning plugin: {error}");
            false
        }
    };
    let preview = !ULTRA_ARCHIVED && cfg!(debug_assertions) && !reuse && resolved.source == cli::Source::Bundled
        && resolved.version.as_deref() == Some("2.6.7-koda.13")
        && std::env::var_os("KODA_ULTRA_PREVIEW").is_some_and(|v| v == "1")
        && reasoning_ready;
    if preview {
        env.insert("KODA_ULTRA_MANAGED".into(), "koda.ultra.v1".into());
    }
    let file =
        registration_file(reuse, isolated, Some(&env)).ok_or_else(|| "Could not resolve service registration path".to_owned())?;

    let version = if reuse || resolved.source == cli::Source::System {
        None
    } else {
        resolved.version.as_deref().and_then(|v| cli::service_version(isolated, mode, v))
    };

    for candidate in registration_candidates(reuse, isolated, Some(&env)).into_iter().flatten() {
        if let Some(endpoint) = service::discover(&candidate, None) {
            if !legacy_image_generation_disabled(&endpoint) {
                eprintln!("koda: stopping a background service that still exposes generate_image");
                service::stop(&candidate, service::PtyMode::Clear, service::DEFAULT_TIMING)?;
            }
        }
    }

    let mut command = resolved.command.clone();
    command.push("serve".into());
    command.push("--service".into());
    if isolated {
        // 0x0c0c = 3084 (background-service.ts:67): fixed port prevents two isolated servers
        // from booting against the same database.
        command.push("--hostname".into());
        // Keep the isolated desktop service private. Ultra activation is archived and remains
        // disabled even when an isolated service is requested for ordinary debugging.
        command.push("127.0.0.1".into());
        command.push("--port".into());
        command.push(0x0c0c_u16.to_string());
    }

    let run = |req_version: Option<&str>| {
        service::ensure(
            &service::EnsureOptions {
                file: &file,
                version: req_version,
                command: &command,
                env: &env,
                timing: service::DEFAULT_TIMING,
                on_retry: &report_retry_notice,
            },
            disposed,
        )
    };

    let endpoint = match run(version.as_deref()) {
        Ok(ep) => ep,
        Err(err)
            if resolved.source != cli::Source::System
                && cli::should_retry_ensure(version.as_deref(), &err)
                && resolved.version.is_some() =>
        {
            run(resolved.version.as_deref())?
        }
        Err(err) => return Err(err),
    };

    mirror_registration(&file);

    let password = endpoint
        .password
        .clone()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| "V2 CLI background service did not provide authentication".to_owned())?;
    let origin = service::normalize_origin(&endpoint.url)
        .ok_or_else(|| format!("Invalid background service URL: {}", endpoint.url))?;

    let info = service::read_info(&file);
    let http = HttpBase { url: origin, password: Some(password) };
    if let Some(manager) = MANAGER.get() {
        let catalog_ready = preview && managed_catalog_ready(&endpoint, &file);
        let identity_ready = info.as_ref().is_some_and(|i| {
            i.version == resolved.version
                && service::normalize_origin(&i.url).as_ref() == Some(&http.url)
                && i.password == http.password
        });
        let verified = catalog_ready && identity_ready;
        if preview && !verified {
            eprintln!("koda: managed Ultra catalog verification failed; keeping ordinary model mode");
        }
        manager.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).verified_preview = verified.then(|| http.clone());
    }
    let running_version = info.and_then(|i| i.version);
    if mode == ConnectMode::Initial
        && let (Some(staged), Some(bundled_ver)) = (resolved.staged_binary.clone(), resolved.version.clone())
        && let Some(running_ver) = running_version
    {
        let keep = cli::kept_stages(&bundled_ver, Some(&running_ver));
        let _ = std::thread::Builder::new()
            .name("koda-cli-clean".into())
            .spawn(move || cli::clean_stages(&staged, &keep));
    }

    Ok(http)
}

/// Returns whether the running service has the legacy image tool disabled. The bundled CLI loads
/// `OPENCODE_CONFIG_CONTENT` as a high-precedence config source, so a false value in the final
/// `/api/config` document is the observable contract we need before reusing a process.
fn legacy_image_generation_disabled(endpoint: &service::Endpoint) -> bool {
    let mut server = Server::anonymous(&endpoint.url);
    if let Some(password) = endpoint.password.as_deref() {
        server = server.with_password(password);
    }
    let Ok(config) = server.get("/api/config") else { return false };
    let Some(documents) = config
        .as_array()
        .or_else(|| config.get("value").and_then(Value::as_array))
        .or_else(|| config.get("data").and_then(Value::as_array))
    else {
        return false;
    };
    documents
        .iter()
        .filter_map(|entry| entry["info"]["experimental"]["image_generate"].as_bool())
        .next_back()
        == Some(false)
}
