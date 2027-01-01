//! Discovers the local background service when `OPENCODE_SERVER_PASSWORD` is unset. Koda's
//! Koda service registration is resolved only inside the active Koda profile. The bundled CLI may
//! still write the compatibility `<profile>/service/state/opencode/service.json` file, so the
//! Koda-owned `<profile>/service/state/koda/service.json` alias is preferred. OpenCode's user
//! config and state directories are never used as runtime fallbacks.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
use crate::client::DEFAULT_SERVER;
use crate::client::Server;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalService {
    pub base: String,
    pub port: u16,
    pub password: Option<String>,
}

/// Returns Koda's profile root for the current build channel. This is deliberately independent
/// of OpenCode's `OPENCODE_CONFIG_DIR` and XDG config fallbacks.
pub fn koda_profile_dir() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("KODA_ROOT").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(root));
    }
    if let Some(root) = std::env::var_os("RUNE_DIRS_ROOT").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(root).join("data").join("koda"));
    }
    let appdata = std::env::var_os("APPDATA").filter(|value| !value.is_empty())?;
    let profile = if cfg!(debug_assertions) {
        "koda.debug"
    } else {
        match option_env!("KODA_BUILD_CHANNEL").or(option_env!("OPENCODE_RUNE_BUILD_CHANNEL")) {
            Some("stable") => "koda.stable",
            Some("beta") => "koda.beta",
            _ => "koda",
        }
    };
    Some(PathBuf::from(appdata).join(profile))
}

/// The only configuration directory a Koda-managed local service may use.
pub fn koda_service_config_dir() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("KODA_SERVICE_ROOT").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(root).join("config"));
    }
    Some(koda_profile_dir()?.join("service").join("config"))
}

/// The only state directory a Koda-managed local service may use.
pub fn koda_service_state_dir() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("KODA_SERVICE_ROOT").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(root).join("state"));
    }
    Some(koda_profile_dir()?.join("service").join("state"))
}

/// Parses a `service.json` written by `opencode serve --service`: the registration (`url`) or the
/// CLI's config (`hostname`, `port`).
pub fn parse_service_json(text: &str) -> Option<LocalService> {
    let v: Value = serde_json::from_str(text).ok()?;
    let (raw_host, port) = match v.get("url").and_then(Value::as_str) {
        Some(url) => {
            let authority = url.trim().strip_prefix("http://")?.split('/').next()?;
            let (host, port) = authority.rsplit_once(':')?;
            (host, port.parse::<u64>().ok()?)
        }
        None => (v.get("hostname").and_then(Value::as_str).unwrap_or("127.0.0.1"), v.get("port")?.as_u64()?),
    };
    let port = u16::try_from(port).ok().filter(|p| *p > 0)?;
    let host = match raw_host.trim() {
        "" | "0.0.0.0" | "localhost" | "127.0.0.1" => "127.0.0.1",
        "::" | "[::]" | "::1" | "[::1]" => "[::1]",
        _ => return None,
    };
    let password = v
        .get("password")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some(LocalService { base: format!("http://{host}:{port}"), port, password })
}

/// The files to try, in order, from an environment lookup (see the module docs).
fn candidate_paths(var: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let set = |k: &str| var(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let local = var("OPENCODE_DESKTOP_SERVER_CHANNEL").is_some_and(|c| c == "local");
    let registration = if local { "service-local.json" } else { "service.json" };
    let Some(state) = set("KODA_SERVICE_ROOT")
        .map(|root| root.join("state"))
        .or_else(|| koda_service_state_dir())
    else {
        return Vec::new();
    };
    // Koda owns both registration candidates below. The `opencode` child directory is retained
    // only because the bundled CLI still writes that filename. It is never the user's OpenCode
    // state directory.
    vec![
        state.join("koda").join(registration),
        state.join("opencode").join(registration),
    ]
}

pub fn read_local_service_from(paths: &[PathBuf]) -> Option<LocalService> {
    paths.iter().find_map(|p| read_one(p))
}

fn read_one(path: &Path) -> Option<LocalService> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_service_json(&text)
}

/// Reads the first valid service registration in the active Koda profile.
pub fn read_local_service() -> Option<LocalService> {
    read_local_service_from(&candidate_paths(|k| std::env::var_os(k)))
}

fn local_port(base: &str) -> Option<u16> {
    let (scheme, rest) = base.trim_end_matches('/').split_once("://")?;
    if scheme != "http" {
        return None;
    }
    let host_port = rest.split('/').next()?;
    let (host, port) = host_port.rsplit_once(':')?;
    if !matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
        return None;
    }
    port.parse::<u16>().ok()
}

/// Returns the `service.json` password when `base` targets the same local port.
pub fn password_for_base(base: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    if let Some(password) = page_password(base) {
        return Some(password);
    }
    let port = local_port(base)?;
    let svc = read_local_service()?;
    (svc.port == port).then_some(svc.password).flatten()
}

/// The passwords a page was handed for its servers (`?password=` in its address), by base: a
/// browser has no `service.json` to read them from.
#[cfg(target_arch = "wasm32")]
static PAGE_PASSWORDS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Remembers `password` for the server at `base`, for every [`Server::new`] of it from now on.
#[cfg(target_arch = "wasm32")]
pub fn remember_page_password(base: &str, password: &str) {
    let base = base.trim_end_matches('/').to_owned();
    let mut all = PAGE_PASSWORDS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(b, _)| *b != base);
    all.push((base, password.to_owned()));
}

#[cfg(target_arch = "wasm32")]
fn page_password(base: &str) -> Option<String> {
    let base = base.trim_end_matches('/');
    PAGE_PASSWORDS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(b, _)| b == base).map(|(_, p)| p.clone())
}

/// Whether `server`, which accepts connections, answers as OpenCode's server
/// (`packages/client/src/service-probe.ts:39-90`).
#[cfg(not(target_arch = "wasm32"))]
fn answers(server: &Server) -> bool {
    server
        .get_json("/api/info", None, std::time::Duration::from_millis(500))
        .ok()
        .is_some_and(|(v, _)| crate::servers::probe::ServerInfo::from_json(&v).is_some())
}

#[cfg(not(target_arch = "wasm32"))]
fn candidate_for_service(svc: &LocalService, media_refs: bool) -> Server {
    let mut candidate = Server::anonymous(&svc.base);
    if let Some(pw) = &svc.password {
        candidate = candidate.with_password(pw);
    }
    if media_refs {
        candidate = candidate.with_media_refs();
    }
    candidate
}

/// The server and whether it accepts connections (none when it wasn't tried). `registered_up`:
/// what a caller that has just tried the registered service's address found, so it isn't tried again.
#[cfg(not(target_arch = "wasm32"))]
fn discover_with_service(default: &Server, explicit_env_url: bool, svc: Option<LocalService>, registered_up: Option<bool>) -> (Server, Option<bool>) {
    if explicit_env_url {
        return (default.clone(), None);
    }
    // Official Desktop resolves its own server from `<state>/opencode/service.json`
    // (`packages/desktop/src/main/service/background-service.ts:48-86,130-153`,
    // `packages/client/src/service-probe.ts:39-90`), never preferring an unauthenticated or 401
    // server on `:4096` ahead of a registered service that answers with its credentials.
    let reg = svc.as_ref().map(|s| candidate_for_service(s, default.media_refs));
    // Each address is tried once. Where nothing listens a try costs its whole 250 ms on Windows
    // (`Server::reachable`), and each address was tried twice here and once more by the caller:
    // a launch with no server running learned so after three of them (790 ms).
    let reg_up = reg.as_ref().is_some_and(|candidate| registered_up.unwrap_or_else(|| candidate.reachable()));
    if let Some(candidate) = &reg
        && reg_up
        && answers(candidate)
    {
        return (candidate.clone(), Some(true));
    }
    let mut fallback = Server::new(DEFAULT_SERVER);
    if default.media_refs {
        fallback = fallback.with_media_refs();
    }
    let fallback_up = fallback.reachable();
    if fallback_up && answers(&fallback) {
        return (fallback, Some(true));
    }
    match reg {
        Some(candidate) if reg_up => (candidate, Some(true)),
        _ if fallback_up => (fallback, Some(true)),
        Some(candidate) => (candidate, Some(false)),
        None => (fallback, Some(false)),
    }
}

/// The background service `service.json` registers, as a server to talk to, with nothing asked
/// of it: none when `OPENCODE_SERVER_URL` names the server, or no registration is there. A
/// launch reads from it at once; whether it is OpenCode's is what its answers say, and one
/// that fails them is looked for again the long way ([`discover_local_server`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn registered(default: &Server) -> Option<Server> {
    // Public standalone discovery API; opencode-kit has no app config.rs layer.
    #[allow(clippy::disallowed_methods)]
    let explicit_env_url = std::env::var("OPENCODE_SERVER_URL").ok().is_some_and(|v| !v.trim().is_empty());
    if explicit_env_url {
        return None;
    }
    read_local_service().map(|svc| candidate_for_service(&svc, default.media_refs))
}

/// Resolves the app's own local OpenCode server when `--server` was not passed: prefers a
/// registered background service in `service.json` when it answers `/api/info`, falls back to
/// `http://127.0.0.1:4096` (with `OPENCODE_SERVER_PASSWORD` if set) only when no registration
/// answers, and re-reads `service.json` even if an earlier probe moved to another port.
pub fn discover_local_server(default: &Server) -> Server {
    discover_local_reach(default, None).0
}

/// [`discover_local_server`], with whether the server it names accepts connections when finding
/// it tried that (the caller needn't try again). `registered_up`: what a caller that has just
/// tried the registered service's address found ([`registered`]).
pub fn discover_local_reach(default: &Server, registered_up: Option<bool>) -> (Server, Option<bool>) {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = registered_up;
        return (default.clone(), None);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Public standalone discovery API; opencode-kit has no app config.rs layer.
        #[allow(clippy::disallowed_methods)]
        let explicit_env_url = std::env::var("OPENCODE_SERVER_URL").ok().is_some_and(|v| !v.trim().is_empty());
        discover_with_service(default, explicit_env_url, read_local_service(), registered_up)
    }
}

