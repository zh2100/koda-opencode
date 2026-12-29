//! Where a new office engine comes from and which engines this build accepts: the two inputs a
//! release sets, [`SOURCE`] and [`TRUST`], and the release this platform picks from the source's
//! index. Mirrors `crates/browser-pane/src/source.rs`.

#[cfg(not(target_arch = "wasm32"))]
use std::io::Read;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
use super::installer::{Distrust, Fault, OFFICE_ENGINE_REVISION, TRUST_MARKER, Version};

/// Maximum accepted archive byte size (512 MiB).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

// For the OOXML formats in packages/app/src/components/prompt-input/files.ts,
// Koda's viewer uses the engine shipped with the desktop. An invalid
// pin or a missing archive must never switch it back to a remote release.
const BUNDLE: Option<&str> = option_env!("KODA_OFFICE_BUNDLE");

pub(crate) fn bundled() -> bool {
    BUNDLE.is_some()
}

/// The index's URL: `https://`, `http://` (loopback only, unless the trust rule is a publisher or
/// hashes), or `file:`. Set when the app is built (`OPENCODE_OFFICE_ENGINE_SOURCE`).
pub const SOURCE: &str = match option_env!("OPENCODE_OFFICE_ENGINE_SOURCE") {
    Some(s) => s,
    None => DEV_SOURCE,
};

/// Which archives install (`OPENCODE_OFFICE_ENGINE_TRUST`, set when the app is built):
/// - `publisher:<name>`: every program and library in it is signed by `<name>`.
/// - `sha256:<hex>[,<hex>...]`: the archive is one of these.
/// - `local`: whatever a loopback or `file:` source lists, checked against size and SHA-256.
pub const TRUST: &str = match option_env!("OPENCODE_OFFICE_ENGINE_TRUST") {
    Some(t) => t,
    None => DEV_TRUST,
};

#[cfg(any(all(windows, not(debug_assertions)), target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
const RELEASE_SOURCE: &str = "https://anoma.ly/release/opencode-rune/office-engine/stable.json";

#[cfg(all(windows, debug_assertions))]
const DEV_SOURCE: &str = "http://127.0.0.1:47982/index.json";
#[cfg(all(windows, debug_assertions))]
const DEV_TRUST: &str = "local";

#[cfg(all(windows, not(debug_assertions)))]
const DEV_SOURCE: &str = RELEASE_SOURCE;
#[cfg(all(windows, not(debug_assertions)))]
const DEV_TRUST: &str = "publisher:Anomaly Innovations, Inc https://anoma.ly/";

#[cfg(target_os = "macos")]
const DEV_SOURCE: &str = RELEASE_SOURCE;
#[cfg(target_os = "macos")]
const DEV_TRUST: &str = "publisher:5NZ4Q7NXJ4";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const DEV_SOURCE: &str = RELEASE_SOURCE;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const DEV_TRUST: &str = "";

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const DEV_SOURCE: &str = RELEASE_SOURCE;
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const DEV_TRUST: &str = "";

#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))))]
const DEV_SOURCE: &str = "";
#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))))]
const DEV_TRUST: &str = "";

/// This platform's target in the release index.
const TARGET: &str = if cfg!(all(windows, target_arch = "aarch64")) {
    "windows-arm64"
} else if cfg!(windows) {
    "windows-x64"
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "macos-arm64"
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    "macos-x64"
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    "linux-x64"
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    "linux-arm64"
} else {
    "unsupported"
};

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Trust {
    Local,
    Sha256(Vec<String>),
    Publisher(String),
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub(crate) struct Release {
    pub version: Version,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    pub trust: Trust,
}

#[allow(clippy::disallowed_methods)]
fn inputs() -> (String, String) {
    let runtime = |name: &str| cfg!(debug_assertions).then(|| std::env::var_os(name)).flatten().and_then(|v| v.into_string().ok());
    (
        runtime("OPENCODE_OFFICE_ENGINE_SOURCE").unwrap_or_else(|| SOURCE.to_owned()),
        runtime("OPENCODE_OFFICE_ENGINE_TRUST").unwrap_or_else(|| TRUST.to_owned()),
    )
}

/// Whether this build has both a source and a trust rule to download an office engine.
pub fn configured() -> bool {
    if bundled() {
        return true;
    }
    let (source, trust) = inputs();
    TARGET != "unsupported" && !source.trim().is_empty() && !trust.trim().is_empty()
}

/// The configured source URL (for diagnostics and `--office-check`).
pub fn source_url() -> String {
    if bundled() {
        return if cfg!(target_os = "macos") { "koda-office.zip" } else { "koda-office.tar.zst" }.to_owned();
    }
    inputs().0
}

#[cfg(not(target_arch = "wasm32"))]
fn bundle_identity(pin: &str) -> Result<(Version, u64, &str), Fault> {
    let mut fields = pin.split(':');
    if fields.next() != Some("koda-office-v1") || fields.next() != Some(TARGET) {
        return Err(Fault::Untrusted(Distrust::Rule));
    }
    let version = fields.next().and_then(Version::parse).ok_or(Fault::Corrupt)?;
    if !version.accepted() {
        return Err(Fault::Incompatible { expected: OFFICE_ENGINE_REVISION, served: version });
    }
    let size = fields
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| (1..=MAX_ARCHIVE_BYTES).contains(n))
        .ok_or(Fault::Corrupt)?;
    let hash = fields.next().ok_or(Fault::Corrupt)?;
    if fields.next().is_some() || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Fault::Untrusted(Distrust::Rule));
    }
    Ok((version, size, hash))
}

#[cfg(not(target_arch = "wasm32"))]
fn bundled_release(pin: &str) -> Result<Release, Fault> {
    let (version, size, hash) = bundle_identity(pin)?;
    let exe = std::env::current_exe().map_err(|_| Fault::Corrupt)?;
    #[cfg(target_os = "macos")]
    let path = exe.ancestors().nth(2).ok_or(Fault::Corrupt)?.join("Resources/koda-office.zip");
    #[cfg(target_os = "linux")]
    let path = exe.ancestors().nth(2).ok_or(Fault::Corrupt)?.join("share/koda/koda-office.tar.zst");
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let path = exe.with_file_name("koda-office.tar.zst");
    if super::installer::is_reparse_or_symlink(&path) || !path.metadata().is_ok_and(|m| m.is_file() && m.len() == size) {
        return Err(Fault::Corrupt);
    }
    // file_path decodes percent escapes, including literal % sequences in a Windows folder name.
    let path = path.to_str().ok_or(Fault::Corrupt)?.replace('%', "%25");
    Ok(Release {
        version,
        url: format!("file:{path}"),
        size,
        sha256: hash.to_owned(),
        trust: Trust::Sha256(vec![hash.to_owned()]),
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn latest() -> Result<Release, Fault> {
    if let Some(pin) = BUNDLE {
        return bundled_release(pin);
    }
    let (source, trust) = inputs();
    let source = source.trim();
    if source.is_empty() || trust.trim().is_empty() {
        return Err(Fault::NotPublished);
    }
    let trust = parse_trust(&trust).ok_or(Fault::Untrusted(Distrust::Rule))?;
    if !allowed_url(source, &trust) {
        return Err(Fault::Untrusted(Distrust::Rule));
    }
    let index: Value = serde_json::from_slice(&fetch_small(source)?).map_err(|_| Fault::Unexpected { host: Fault::host(source) })?;
    let release = &index["release"];
    let version = release["version"].as_str().and_then(Version::parse).ok_or(Fault::NotPublished)?;
    let target = &release["targets"][TARGET];
    let (Some(url), Some(size), Some(sha256)) = (target["url"].as_str(), target["size"].as_u64(), target["sha256"].as_str()) else {
        return Err(Fault::NotPublished);
    };
    if size == 0 || size > MAX_ARCHIVE_BYTES {
        return Err(Fault::Corrupt);
    }
    if !version.accepted() {
        return Err(Fault::Incompatible { expected: OFFICE_ENGINE_REVISION, served: version });
    }
    let sha256 = sha256.to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Fault::Untrusted(Distrust::Rule));
    }
    if let Trust::Sha256(allowed) = &trust
        && !allowed.contains(&sha256)
    {
        return Err(Fault::Untrusted(Distrust::Rule));
    }
    let resolved = resolve(source, url);
    // Never let a remote HTTP/HTTPS index redirect an archive download to a local file:/UNC or
    // loopback URL, and enforce the same scheme/locality rule on the resolved archive URL.
    if (resolved.starts_with("file:") && !source.starts_with("file:")) || (!is_local(source) && is_local(&resolved)) {
        return Err(Fault::Untrusted(Distrust::Rule));
    }
    if !allowed_url(&resolved, &trust) {
        return Err(Fault::Untrusted(Distrust::Rule));
    }
    Ok(Release { version, url: resolved, size, sha256, trust })
}

#[cfg(not(target_arch = "wasm32"))]
fn allowed_url(url: &str, trust: &Trust) -> bool {
    match trust {
        Trust::Local => is_local(url),
        Trust::Sha256(_) | Trust::Publisher(_) => url.starts_with("https://") || is_local(url),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn marker(trust: &Trust, sha256: &str) -> String {
    match trust {
        Trust::Local => "local".to_owned(),
        Trust::Sha256(_) => format!("sha256:{sha256}"),
        Trust::Publisher(name) => format!("publisher:{name}"),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn accepts_install(version_dir: &std::path::Path) -> bool {
    let trust = if let Some(pin) = BUNDLE {
        let Ok((version, _, hash)) = bundle_identity(pin) else { return false };
        if version_dir.file_name().and_then(|s| s.to_str()).and_then(Version::parse) != Some(version) {
            return false;
        }
        Trust::Sha256(vec![hash.to_owned()])
    } else {
        let Some(trust) = parse_trust(&inputs().1) else { return false };
        trust
    };
    let marker = std::fs::read_to_string(version_dir.join(TRUST_MARKER)).ok();
    match (marker.as_deref().map(str::trim), &trust) {
        (_, Trust::Local) => true,
        (None, _) => false,
        (Some(m), Trust::Sha256(allowed)) => m.strip_prefix("sha256:").is_some_and(|h| allowed.iter().any(|a| a == h)),
        (Some(m), Trust::Publisher(name)) => m.strip_prefix("publisher:") == Some(name.as_str()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_trust(rule: &str) -> Option<Trust> {
    let rule = rule.trim();
    if rule == "local" {
        return Some(Trust::Local);
    }
    if let Some(hashes) = rule.strip_prefix("sha256:") {
        let list: Vec<String> = hashes.split(',').map(|h| h.trim().to_ascii_lowercase()).filter(|h| h.len() == 64).collect();
        return (!list.is_empty()).then_some(Trust::Sha256(list));
    }
    rule.strip_prefix("publisher:").map(str::trim).filter(|p| !p.is_empty()).map(|p| Trust::Publisher(p.to_owned()))
}

#[cfg(not(target_arch = "wasm32"))]
fn is_local(url: &str) -> bool {
    if url.starts_with("file:") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    let host = host.rsplit_once(':').filter(|(h, port)| !h.is_empty() && port.bytes().all(|b| b.is_ascii_digit())).map_or(host, |(h, _)| h);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve(index: &str, url: &str) -> String {
    if url.contains("://") || url.starts_with("file:") {
        return url.to_owned();
    }
    if let Some(path) = url.strip_prefix('/') {
        let origin_end = index.find("://").map_or(0, |i| i + 3);
        let origin = index[origin_end..].find('/').map_or(index, |slash| &index[..origin_end + slash]);
        return format!("{origin}/{path}");
    }
    let dir = index.rfind('/').map_or(index, |slash| &index[..=slash]);
    format!("{dir}{url}")
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn file_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file:")?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let rest = if cfg!(windows) { rest.strip_prefix('/').filter(|r| r.as_bytes().get(1) == Some(&b':')).unwrap_or(rest) } else { rest };
    Some(PathBuf::from(percent_decode(rest)))
}

#[cfg(not(target_arch = "wasm32"))]
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(h), Some(l)) = (bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(not(target_arch = "wasm32"))]
fn fetch_small(url: &str) -> Result<Vec<u8>, Fault> {
    let mut body = Vec::new();
    if let Some(path) = file_path(url) {
        std::fs::File::open(path).and_then(|f| f.take(1 << 20).read_to_end(&mut body)).map_err(|_| Fault::NotPublished)?;
        return Ok(body);
    }
    let agent = super::download::small_agent(Duration::from_secs(15));
    let mut resp = agent.get(url).call().map_err(|e| super::download::request_fault(url, e))?;
    resp.body_mut().as_reader().take(1 << 20).read_to_end(&mut body).map_err(|e| super::download::io_fault(url, &e))?;
    Ok(body)
}
