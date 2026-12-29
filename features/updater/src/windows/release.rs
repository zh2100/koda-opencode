//! Koda 2 Windows release policy. The signed bytes are the UTF-8 payload string, so JSON
//! formatting of the outer envelope and Git line-ending conversion cannot change the signature.
use std::collections::BTreeMap;
use std::os::windows::fs::MetadataExt as _;
use std::path::Path;

use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use semver::Version;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

use crate::{feed, protocol};

const PUBLIC_KEY: &str = include_str!("release-key.hex");
const BASE: &str = "https://github.com/zh2100/koda-opencode/releases/download";

#[derive(serde::Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}

fn authenticate(text: &str) -> Result<String, String> {
    let envelope: Envelope = serde_json::from_str(text).map_err(|e| format!("invalid Koda update envelope: {e}"))?;
    let key = hex::decode(PUBLIC_KEY.trim()).map_err(|e| e.to_string())?;
    let signature = hex::decode(envelope.signature).map_err(|e| e.to_string())?;
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key)
        .verify(envelope.payload.as_bytes(), &signature)
        .map_err(|_| "invalid Koda release signature")?;
    Ok(envelope.payload)
}

pub(crate) fn version(text: &str) -> Result<Version, String> {
    Version::parse(text)
        .ok()
        .filter(|v| v.major == 2 && v.pre.is_empty() && v.build.is_empty())
        .ok_or_else(|| format!("not a Koda 2 stable version: {text}"))
}

pub(super) fn asset(version: &str, suffix: &str) -> String {
    format!("{BASE}/koda-v{version}/Koda-{version}-{}{suffix}", feed::target_name())
}

fn validate(manifest: &protocol::Manifest) -> Result<(), String> {
    if manifest.app != protocol::APP_NAME || manifest.artifact != protocol::ARTIFACT_NAME || manifest.channel != feed::CHANNEL {
        return Err("unexpected Koda product or channel".into());
    }
    let r = &manifest.release;
    version(&r.version)?;
    let Some(t) = &r.target else { return Ok(()) };
    if t.url != asset(&r.version, ".tar.zst") || t.size == 0 || r.fallback.is_some() || !t.patches.is_empty() {
        return Err("expected a full GitHub archive for this Koda version and architecture".into());
    }
    for (name, hash) in &t.files {
        if name.eq_ignore_ascii_case(win_install::RECEIPT) || name.contains(['/', '\\', ':'])
            || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
            return Err(format!("invalid signed file entry: {name}"));
        }
    }
    for file in ["koda.exe", "koda.dll", "koda-cli.exe", "koda-cli.version", "koda-browser.tar.zst", "koda-office.tar.zst"] {
        if !t.files.contains_key(file) {
            return Err(format!("missing signed digest for {file}"));
        }
    }
    Ok(())
}

fn signed_manifest(raw: &str) -> Result<protocol::Manifest, String> {
    // The helper receives a hex-encoded envelope along with paths and relaunch arguments.
    // Reserve space for those in Windows' 32,767-character command line.
    if raw.len() > 12 * 1024 {
        return Err("Koda release manifest too large for update handoff".into());
    }
    let url = protocol::manifest_url(feed::WINDOWS_SERVICE_URL, feed::CHANNEL);
    let mut manifest = protocol::parse_manifest_targets(&authenticate(raw)?, &url, &feed::preferred_targets()[..1])?;
    validate(&manifest)?;
    if let Some(target) = &mut manifest.release.target {
        target.envelope = Some(raw.to_owned());
    }
    Ok(manifest)
}

pub(crate) fn decide(raw: &str, running: &str, bucket: u8) -> Result<protocol::Decision, String> {
    decision(&signed_manifest(raw)?, running, bucket)
}

fn decision(manifest: &protocol::Manifest, running: &str, bucket: u8) -> Result<protocol::Decision, String> {
    if version(&manifest.release.version)? <= version(running)? {
        return Ok(protocol::Decision::UpToDate);
    }
    protocol::decide(manifest, feed::CHANNEL, running, None, bucket)
}

pub(crate) fn verify_handoff(raw: &str, dir: &Path, expected: &str, sha256: &str) -> Result<(), String> {
    let release = signed_manifest(raw)?.release;
    let target = release.target.ok_or("missing target for this architecture")?;
    if release.version != expected || target.sha256 != sha256 {
        return Err("Koda helper received a different release".into());
    }
    verify_files(dir, &target.files)
}

/// Offline release inspection for packagers. Never launches a payload or changes an install.
pub fn inspect_release(index: &Path, archive: Option<&Path>, running: &str) -> Result<String, String> {
    let raw = std::fs::read_to_string(index).map_err(|e| e.to_string())?;
    let manifest = signed_manifest(&raw)?;
    let decision = decision(&manifest, running, 0)?;
    if let Some(path) = archive {
        let target = manifest.release.target.as_ref().ok_or("missing target for this architecture")?;
        let (size, hash) = super::bundle::hash_file(path).map_err(|e| e.to_string())?;
        if size != target.size || hash != target.sha256 {
            return Err("archive size or SHA-256 mismatch".into());
        }
        let dir = std::env::temp_dir().join(format!("koda-release-{}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        let result = tar_zst::unpack_file(path, &dir, tar_zst::Policy { symlinks: false }).and_then(|_| verify_files(&dir, &target.files));
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        result?;
    }
    let status = match decision {
        protocol::Decision::UpToDate => "up-to-date",
        protocol::Decision::NoTarget => return Err("missing target for this architecture".into()),
        protocol::Decision::Install { .. } => "available",
        protocol::Decision::RolloutDeferred { .. } => "deferred",
    };
    Ok(format!("Koda {} {}: {status} (running {running})", manifest.release.version, feed::target_name()))
}

/// The small launcher stays identical between versions. Bind the DLL, CLI and both engines
/// to this exact signed release too, including when reusing a stage after another launch.
pub(super) fn verify_files(dir: &Path, files: &BTreeMap<String, String>) -> Result<(), String> {
    let err = |e: std::io::Error| e.to_string();
    if dir.symlink_metadata().map_err(err)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("invalid staged directory".into());
    }
    let mut count = 0;
    for entry in dir.read_dir().map_err(err)? {
        let entry = entry.map_err(err)?;
        let path = entry.path();
        let meta = path.symlink_metadata().map_err(err)?;
        let name = entry.file_name().into_string().map_err(|_| "invalid filename")?;
        if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !files.contains_key(&name) {
            return Err(format!("unexpected staged entry: {name}"));
        }
        if super::bundle::hash_file(&path).map_err(err)?.1 != files[&name] {
            return Err(format!("staged file SHA-256 mismatch: {name}"));
        }
        count += 1;
    }
    if count != files.len() {
        return Err("incomplete staged update".into());
    }
    Ok(())
}

/// Windows' manual system proxy, when no environment proxy was specified.
pub(crate) fn system_proxy() -> Option<ureq::Proxy> {
    let settings = windows_registry::CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings").ok()?;
    if settings.get_u32("ProxyEnable").ok()? == 0 {
        return None;
    }
    let servers = settings.get_string("ProxyServer").ok()?;
    let proxy = if servers.contains('=') {
        servers.split(';').find_map(|s| s.trim().strip_prefix("https="))?
    } else {
        servers.trim()
    };
    if proxy.contains("://") { ureq::Proxy::new(proxy).ok() } else { ureq::Proxy::new(&format!("http://{proxy}")).ok() }
}
