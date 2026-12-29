//! Windows: a per-user install that replaces itself folder by folder.
//!
//! The install model, which the Windows installer lays out:
//!
//! ```text
//! %LOCALAPPDATA%\Programs\Koda\                    the install root: Start menu shortcut,
//!   koda.exe                                        taskbar pin, toast activator and
//!                                                   uninstall entry all point in here
//! %LOCALAPPDATA%\Programs\.Koda.staged\            the next version, verified, beside it
//! %LOCALAPPDATA%\Programs\.Koda.old-<pid>\         the previous one while the swap runs
//! %LOCALAPPDATA%\koda\Cache\Updates\       downloads, the helper's copy and its log
//! %LOCALAPPDATA%\koda\Cache\Updates\ready  the version staged, so a restart knows it
//!
//! Older `rune-opencode` update folders are migration inputs only. New writes always use the
//! Koda folder returned by `workspace::system::dirs::updates`.
//! ```
//!
//! Why: a per-user folder needs no administrator to replace, as Hex's and VS Code's user
//! installs; Windows locks a running program's files, so the swap waits for the app to exit;
//! renaming a folder is atomic within a volume, and staging beside the root keeps it on the same
//! volume; the root's path never changes, so nothing that points into it needs updating; and
//! the previous folder stays until the new one is in place, so a failed swap puts it back.
//!
//! A check reads the signed feed's `windows-x64-zst` (or `windows-arm64-zst`) `.tar.zst` target.
//! The download's size, SHA-256 and unpacked file hashes must match the manifest, and it unpacks
//! beside the root. Clicking Update / Install and restart hard-links the staged version's own
//! executable into the updates folder (a copy across volumes) and starts it as the helper (`--apply-update`, see
//! `apply.rs`), which waits for this process to exit, swaps the folders and starts the new
//! version with the same arguments. Install on quit skips relaunch.
//!
//! Only the setup's install replaces itself: its root carries the setup's receipt
//! (`install.json`, `win_install::write_receipt`), which the helper's swap carries into each new
//! version. Any other copy (a zip run in place, a folder this user can't write) keeps checking
//! and offers the setup's download instead. `DisableUpdates` under
//! `SOFTWARE\Policies\Anomaly\OpenCode` (machine or user) turns the updater off.

pub(super) mod bundle;
pub(super) mod receipt;
pub(crate) mod release;

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::engine::{Engine, Facts};
use super::feed;
use super::platform::Platform;
use super::protocol::{ArchiveFormat, Target};

pub const EXE: &str = "koda.exe";

/// Who signs every program and library of a release: the signing certificate's subject name as
/// `CertGetNameStringW` reads it (`CERT_NAME_SIMPLE_DISPLAY_TYPE`: the CN), the identity Azure
/// Artifact Signing gives OpenCode's and Hex's Windows builds too. The release workflow's
/// `verify-windows` job reads it from here.
pub const EXPECTED_PUBLISHER: &str = "Anomaly Innovations, Inc https://anoma.ly/";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

static SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
struct Staged {
    version: String,
    sha256: String,
    dir: PathBuf,
    envelope: Option<String>,
}

/// Whose builds an update may carry.
enum Trust {
    /// Koda's pinned release key authenticates the archive and every staged file.
    Koda,
    /// A debug build's non-loopback feed still requires the original publisher.
    Publisher,
    /// Anything, signed or not: a debug build's loopback feed, since local builds aren't signed.
    Anything,
}

pub struct Windows {
    engine: Engine,
    version: String,
    root: PathBuf,
    trust: Trust,
    /// The setup's receipt (`install.json`) names this install, so it replaces itself; any other
    /// copy only links to the setup.
    owned: bool,
    staged: Mutex<Option<Staged>>,
    /// The arguments to start the new version with.
    args: Vec<std::ffi::OsString>,
}

/// Koda's installer uses the local build identity. Keep its profile and install receipt across
/// releases. Debug builds and bare Cargo binaries never join the production feed.
pub fn platform(exe: &Path, version: &str, build_channel: &str, updates: PathBuf) -> Option<Windows> {
    let (service, trust) = match feed::debug_feed() {
        Some(url) if feed::loopback(&url) => (url, Trust::Anything),
        Some(url) => (url, Trust::Publisher),
        None if !cfg!(debug_assertions) && cfg!(any(target_arch = "x86_64", target_arch = "aarch64"))
            && build_channel == "local" && release::version(version).is_ok()
            && win_install::build_env::bundle_id() == Some("koda.desktop")
            && exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case(EXE)) && exe.with_extension("dll").is_file() =>
            (feed::WINDOWS_SERVICE_URL.to_owned(), Trust::Koda),
        None => return None,
    };
    if !feed::allowed_update_url(&service) {
        log(&format!("updater: off: refusing insecure feed URL {service}"));
        return None;
    }
    if updates_disabled_by_policy() {
        log(&format!(r"updater: off (DisableUpdates is set under {POLICY_KEY})"));
        return None;
    }
    let root = exe.parent()?.to_path_buf();
    let owned = owned(&root, &trust);
    if owned {
        sweep(&root, &updates);
        let _ = receipt::at(&root);
    }
    let facts = Facts { version: version.to_owned(), channel: feed::feed_channel(), service, updates };
    let args = rune::tooling::without_relaunch_drops(std::env::args_os().skip(1).collect());
    Some(Windows { engine: Engine::new(facts), version: version.to_owned(), root, trust, owned, staged: Mutex::new(None), args })
}

/// `HKEY_LOCAL_MACHINE` (or `HKEY_CURRENT_USER`) `\SOFTWARE\Policies\Anomaly\OpenCode`, value
/// `DisableUpdates`: an administrator turned updates off, so this install never checks.
const POLICY_KEY: &str = r"SOFTWARE\Policies\Anomaly\OpenCode";

fn updates_disabled_by_policy() -> bool {
    [windows_registry::LOCAL_MACHINE, windows_registry::CURRENT_USER]
        .into_iter()
        .any(|hive| hive.open(POLICY_KEY).and_then(|key| key.get_u32("DisableUpdates")).is_ok_and(|v| v != 0))
}

/// Whether this install is the setup's: its receipt names it, or (a setup from before the
/// receipt) an Apps & features entry of the app does, and then its receipt is written now. A
/// debug build testing a local feed counts as one.
fn owned(root: &Path, trust: &Trust) -> bool {
    if matches!(trust, Trust::Anything) || win_install::has_receipt(root) {
        return true;
    }
    if !win_install::installed_by_setup(root) {
        log(&format!("updater: {} has no install receipt; updates link to the setup", root.display()));
        return false;
    }
    match win_install::write_receipt(root) {
        Ok(()) => {
            log(&format!("updater: wrote the install receipt for {}", root.display()));
            true
        }
        Err(e) => {
            log(&format!("updater: {e}; updates link to the setup"));
            false
        }
    }
}

impl Platform for Windows {
    fn version(&self) -> &str {
        &self.version
    }

    fn check(&self) -> Result<Option<super::machine::Target>, String> {
        // A racing launch can own the workspace on the old image. That process must never
        // replace the newer tree it is no longer running from, even on an offline check.
        if self.owned && let Some(installed) = receipt::at(&self.root)
            && installed.version != self.version
        {
            return Ok(Some(super::machine::Target::Installed(installed.version)));
        }
        let Some(version) = self.engine.check()? else { return Ok(None) };
        // Never overwrite an install that isn't the setup's, or one this user can't replace.
        if !self.owned || check_replaceable(&self.root).is_err() {
            return Ok(Some(super::machine::Target::External { url: self.download_url(&version), version }));
        }
        Ok(Some(super::machine::Target::Restart(version)))
    }

    fn stage(&self, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
        let found = self.engine.found().ok_or_else(|| "No update to download".to_owned())?;
        let matched_staged = receipt::staged_dir_if_matches(&self.root, &found.version, &found.target.sha256)
            .map(|dir| (found.target.sha256.clone(), dir))
            .or_else(|| {
                let fb = found.fallback.as_ref()?;
                receipt::staged_dir_if_matches(&self.root, &found.version, &fb.sha256).map(|dir| (fb.sha256.clone(), dir))
            });
        if let Some((sha256, staged_dir)) = matched_staged
            && self.verify_staged(&staged_dir, &found.target.files).is_ok()
        {
            if matches!(self.trust, Trust::Koda) {
                self.verify_reconstructed_version(&staged_dir, &found.version)?;
            } else {
                first_start(&staged_dir.join(EXE));
            }
            *self.staged.lock().unwrap_or_else(|e| e.into_inner()) = Some(Staged { version: found.version, sha256, dir: staged_dir, envelope: found.target.envelope });
            return Ok(());
        }
        if let Ok(staged) = self.staged.lock()
            && let Some(st) = staged.as_ref()
            && (st.sha256 == found.target.sha256
                || found.fallback.as_ref().is_some_and(|fb| st.sha256 == fb.sha256))
            && st.version == found.version
            && self.verify_staged(&st.dir, &found.target.files).is_ok()
        {
            return Ok(());
        }
        check_replaceable(&self.root)?;
        let staged = match self.stage_target(&found.version, &found.target, progress) {
            Ok(staged) => staged,
            Err(primary_err) if found.target.format == ArchiveFormat::TarZst => {
                let Some(fallback) = found.fallback.as_ref().filter(|fb| fb.format == ArchiveFormat::Zip) else {
                    return Err(primary_err);
                };
                log(&format!("updater: tar.zst staging failed ({primary_err}); retrying with legacy zip fallback"));
                self.stage_target_archive(&found.version, fallback, progress)?
            }
            Err(err) => return Err(err),
        };
        log(&format!("updater: {} staged in {}", staged.version, staged.dir.display()));
        if let Ok(mut slot) = self.staged.lock() {
            *slot = Some(staged);
        }
        Ok(())
    }

    fn install(&self) -> Result<(), String> {
        self.hand_off(true)
    }

    /// Koda also defaults to install-on-quit on Windows (packages/gui-plugins/src/updater/platform.ts).
    fn installs_on_quit(&self) -> bool {
        self.owned && super::install_on_quit_enabled()
    }

    fn install_on_quit(&self) {
        if let Err(e) = self.hand_off(false) {
            log(&format!("updater: couldn't install on quit: {e}"));
        }
    }

    fn take_last_error(&self) -> Option<String> {
        let installed = receipt::at(&self.root).map(|r| r.version);
        receipt::take_apply_failure(&self.engine.facts.updates, &self.version, installed.as_deref())
    }

    fn external(&self) -> bool {
        true
    }

    fn external_install(&self, url: &str) -> Result<(), String> {
        let url = url.trim();
        if !feed::allowed_update_url(url) || !browser_policy::is_safe_os_external_url(url) {
            return Err("Refusing unsafe update URL".into());
        }
        if harness_log::record("openExternal", &[("url", url)]) {
            return Ok(());
        }
        let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        match Command::new(system.join("System32").join("rundll32.exe")).arg("url.dll,FileProtocolHandler").arg(url).creation_flags(CREATE_NO_WINDOW).status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("Could not open the download ({s})")),
            Err(e) => Err(format!("Could not open the download: {e}")),
        }
    }
}

impl Windows {
    fn stage_target(&self, version: &str, target: &Target, progress: &dyn Fn(u64, u64)) -> Result<Staged, String> {
        if let Some(res) = self.stage_target_patch(version, target, progress) {
            match res {
                Ok(staged) => return Ok(staged),
                Err(why) => log(&format!("updater: delta patch failed ({why}); falling back to full archive")),
            }
        }
        self.stage_target_archive(version, target, progress)
    }

    /// Attempts to stage `target` by downloading and applying an `ocpatch-v1` binary delta
    /// directly from the running install directory into a fresh staging directory, followed by
    /// full Authenticode and reconstructed-version verification.
    fn stage_target_patch(&self, version: &str, target: &Target, progress: &dyn Fn(u64, u64)) -> Option<Result<Staged, String>> {
        let patch = self.engine.matching_patch(target)?;
        let updates = &self.engine.facts.updates;
        if let Err(e) = std::fs::create_dir_all(updates) {
            return Some(Err(format!("could not create update dir: {e}")));
        }
        let pid = std::process::id();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let download = updates.join(format!("download-{pid}-{seq}"));
        let unpack = beside(&self.root, &format!("staging-{pid}-{seq}"));
        let result: Result<Staged, String> = (|| {
            std::fs::create_dir_all(&download).map_err(|e| format!("could not create download dir: {e}"))?;
            std::fs::create_dir_all(&unpack).map_err(|e| format!("could not create unpack dir: {e}"))?;
            let patch_path = download.join("update.ocpatch");
            self.engine.download_patch(&patch, &patch_path, progress)?;
            let stats = update_delta::apply_patch(&self.root, &patch_path, &unpack, Some(&patch.from_sha256), Some(&target.sha256))?;
            std::fs::remove_file(&patch_path).ok();
            self.verify(&unpack)?;
            self.verify_reconstructed_version(&unpack, version)?;
            log(&format!(
                "updater: applied delta for {version} ({} bytes vs {} full; {} copied, {} patched, {} replaced)",
                patch.size, target.size, stats.copied_files, stats.patched_files, stats.replaced_files
            ));
            let dest = beside(&self.root, &format!("ready-{}-{pid}-{seq}", target.sha256));
            if std::fs::symlink_metadata(&dest).is_ok() {
                return Err(format!("could not stage the update: stage path {} already exists", dest.display()));
            }
            std::fs::rename(&unpack, &dest).map_err(|e| format!("could not stage the update: {e}"))?;
            receipt::stage(&dest, version, &target.sha256)?;
            flush(&dest);
            first_start(&dest.join(EXE));
            Ok(Staged { version: version.to_owned(), sha256: target.sha256.clone(), dir: dest, envelope: target.envelope.clone() })
        })();
        std::fs::remove_dir_all(&download).ok();
        std::fs::remove_dir_all(&unpack).ok();
        Some(result)
    }

    /// Confirms the reconstructed binary reports the expected release version (and channel on
    /// signed release feeds) via `--version`, catching any mismatched or mislabelled patch.
    fn verify_reconstructed_version(&self, app: &Path, expected_version: &str) -> Result<(), String> {
        let mut child = Command::new(app.join(EXE))
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("could not run reconstructed {EXE} --version: {e}"))?;
        let deadline = rune::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return Err(format!("reconstructed {EXE} --version exited with {status}"));
                    }
                    let mut raw = String::new();
                    if let Some(mut stdout) = child.stdout.take() {
                        use std::io::Read as _;
                        stdout.read_to_string(&mut raw).ok();
                    }
                    let reported = raw.trim();
                    let channel = if matches!(self.trust, Trust::Koda) { "local" } else { &self.engine.facts.channel };
                    let expected = format!("koda {expected_version} ({channel})");
                    let matches = match self.trust {
                        Trust::Koda | Trust::Publisher => reported == expected,
                        Trust::Anything => reported == expected || reported.starts_with(&format!("koda {expected_version} (")),
                    };
                    if !matches {
                        return Err(format!("reconstructed binary reported '{reported}', expected '{expected}'"));
                    }
                    return Ok(());
                }
                Ok(None) if rune::time::Instant::now() >= deadline => {
                    child.kill().ok();
                    child.wait().ok();
                    return Err(format!("reconstructed {EXE} --version timed out"));
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(e) => return Err(format!("failed waiting on reconstructed {EXE} --version: {e}")),
            }
        }
    }

    fn stage_target_archive(&self, version: &str, target: &Target, progress: &dyn Fn(u64, u64)) -> Result<Staged, String> {
        let updates = &self.engine.facts.updates;
        std::fs::create_dir_all(updates).map_err(|e| format!("could not create update dir: {e}"))?;
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let download = updates.join(format!("download-{}-{seq}", std::process::id()));
        let unpack = beside(&self.root, &format!("staging-{}-{seq}", std::process::id()));
        let result: Result<Staged, String> = (|| {
            std::fs::create_dir_all(&download).map_err(|e| format!("could not create download dir: {e}"))?;
            let ext = match target.format {
                ArchiveFormat::TarZst => "tar.zst",
                ArchiveFormat::Zip => "zip",
            };
            let archive = download.join(format!("update.{ext}"));
            self.engine.download_target(target, &archive, progress)?;
            log(&format!("updater: downloaded {version} ({} bytes, SHA-256 {} matches)", target.size, target.sha256));
            std::fs::create_dir(&unpack).map_err(|e| format!("could not create unpack dir: {e}"))?;
            match target.format {
                ArchiveFormat::TarZst => tar_zst::unpack_file(&archive, &unpack, tar_zst::Policy { symlinks: false })?,
                ArchiveFormat::Zip => unpack_zip(&archive, &unpack)?,
            }
            let app = locate(&unpack)?;
            if matches!(self.trust, Trust::Koda) {
                release::verify_files(&app, &target.files)?;
                self.verify_reconstructed_version(&app, version)?;
            } else {
                self.verify(&app)?;
            }
            // Always stage into a PID-tagged sibling directory so another profile sharing this
            // install root sees our live PID in `sweep()` and never retires our active stage, and
            // an obstructed legacy `.ready-<sha256>` (locked file or reparse point) is never touched.
            let dest = beside(&self.root, &format!("ready-{}-{}-{seq}", target.sha256, std::process::id()));
            if std::fs::symlink_metadata(&dest).is_ok() {
                return Err(format!("could not stage the update: stage path {} already exists", dest.display()));
            }
            std::fs::rename(&app, &dest).map_err(|e| format!("could not stage the update: {e}"))?;
            receipt::stage(&dest, version, &target.sha256)?;
            flush(&dest);
            if !matches!(self.trust, Trust::Koda) { first_start(&dest.join(EXE)); }
            Ok(Staged { version: version.to_owned(), sha256: target.sha256.clone(), dir: dest, envelope: target.envelope.clone() })
        })();
        std::fs::remove_dir_all(&download).ok();
        std::fs::remove_dir_all(&unpack).ok();
        result
    }

    /// The channel's setup for this PC.
    fn download_url(&self, version: &str) -> String {
        if matches!(self.trust, Trust::Koda) {
            return release::asset(version, "-setup.exe");
        }
        let facts = &self.engine.facts;
        format!("{}/{}/{}/{}/{}-setup", facts.service.trim_end_matches('/'), super::protocol::APP_NAME, super::protocol::ARTIFACT_NAME, facts.channel, feed::target_name())
    }

    /// Every program and library in `app` must be signed by the release's publisher (or, from a
    /// local feed in a debug build, may be unsigned).
    fn verify(&self, app: &Path) -> Result<(), String> {
        if !app.join(EXE).is_file() {
            return Err(format!("the update has no {EXE}"));
        }
        let mut files = Vec::new();
        binaries(app, &mut files);
        for file in &files {
            let name = file.strip_prefix(app).unwrap_or(file).display().to_string();
            match (authenticode::signer(file), &self.trust) {
                (_, Trust::Koda) => return Err("expected a full signed Koda update".into()),
                (Ok(signer), _) if signer == EXPECTED_PUBLISHER => {}
                (Ok(signer), Trust::Anything) => log(&format!("updater: {name} is signed by {signer}; allowed from a local feed")),
                (Err(e), Trust::Anything) => log(&format!("updater: {name}: {e}; allowed from a local feed")),
                (Ok(signer), Trust::Publisher) => return Err(format!("{name} is signed by {signer}, not {EXPECTED_PUBLISHER}")),
                (Err(e), Trust::Publisher) => return Err(format!("the update couldn't be verified: {name}: {e}")),
            }
        }
        log(&format!("updater: checked the signatures of {} files", files.len()));
        Ok(())
    }

    /// Starts the staged version's executable as the helper, which swaps the folders once this
    /// process exits.
    fn hand_off(&self, relaunch: bool) -> Result<(), String> {
        // The marks time each step between the click and a started helper, the wait a person
        // has before the app even starts to quit (310-665 ms in nine real updates of 25 Nov,
        // no step named): `--launch-trace` writes them with the process's other marks.
        rune::marks::mark("update.handoff.start");
        let Staged { version, sha256, dir, envelope } = self.staged.lock().ok()
            .and_then(|s| s.clone()).ok_or_else(|| "No staged update ready to install.".to_owned())?;
        if let Some(installed) = receipt::at(&self.root) {
            if installed.version == version && installed.sha256 == sha256 {
                return Ok(());
            }
            if matches!(self.trust, Trust::Koda) && installed.version != self.version {
                return Err("Koda changed on disk. Restart before updating again.".into());
            }
        }
        if matches!(self.trust, Trust::Koda) && !win_install::has_receipt(&self.root) {
            return Err("Koda install receipt is missing or no longer matches".into());
        }
        if matches!(self.trust, Trust::Koda) {
            release::verify_handoff(envelope.as_deref().ok_or("missing Koda signature")?, &dir, &version, &sha256)?;
        } else {
            self.verify_staged(&dir, &Default::default())?;
        }
        rune::marks::mark("update.handoff.verified");
        // The helper carries the receipt after the parent exits. Keep the signed stage clean
        // for a retry if helper preparation or launch fails.
        let updates = &self.engine.facts.updates;
        let helper = updates.join(format!("opencode-update-helper-{}.exe", std::process::id()));
        // A hard link to the staged executable, not a copy of it: the helper is then the new
        // version's own file. A copy is 170 MB that Windows flushes to the disk and scans before
        // the copy's first start: 918,904 us from here to a started helper, against 88,747 us
        // for a link (medians of 5, dev-475, a folder Windows Defender scans), and the version
        // the helper starts is then a file Windows has loaded and scanned already (its start:
        // 23,962 us against 81,811 us). The swap renames folders, which a file running through
        // another link doesn't hold (the transacted and the plain renames both). A copy when
        // the updates folder is on another volume, where a link can't be made.
        std::fs::remove_file(&helper).ok();
        std::fs::remove_file(helper.with_extension("dll")).ok();
        std::fs::hard_link(dir.join(EXE), &helper)
            .or_else(|_| {
                let mut source = std::fs::File::open(dir.join(EXE))?;
                let mut dest = std::fs::File::create_new(&helper)?;
                std::io::copy(&mut source, &mut dest).map(drop)
            })
            .map_err(|e| format!("could not prepare the update: {e}"))?;
        rune::marks::mark("update.handoff.linked");
        let mut cmd = Command::new(&helper);
        cmd.arg("--apply-update")
            .arg("--wait")
            .arg(std::process::id().to_string())
            .arg("--root")
            .arg(&self.root)
            .arg("--staged")
            .arg(&dir)
            .arg("--exe")
            .arg(EXE)
            .arg("--version")
            .arg(&version)
            .arg("--sha256")
            .arg(&sha256)
            .arg("--updates")
            .arg(updates)
            .arg("--cwd")
            .arg(std::env::current_dir().unwrap_or_else(|_| self.root.clone()));
        if let Some(raw) = envelope {
            cmd.arg("--signed-release").arg(hex::encode(raw));
        }
        if relaunch {
            cmd.arg("--relaunch");
        }
        // A working folder inside the install would hold it open against the swap.
        cmd.arg("--").args(&self.args).current_dir(updates).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // Out of any job the app runs in, so the helper outlives it.
        let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        let child = cmd.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB).spawn().or_else(|_| cmd.creation_flags(flags).spawn()).map_err(|e| format!("could not start the update: {e}"))?;
        rune::marks::mark("update.handoff.spawned");
        log(&format!("updater: helper {} (pid {}) installs {version} after this process exits{}", helper.display(), child.id(), if relaunch { ", then restarts" } else { "" }));
        Ok(())
    }

    /// The staged executable, which runs as the helper, is still there and still trusted.
    fn verify_staged(&self, dir: &Path, files: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
        if matches!(self.trust, Trust::Koda) {
            return release::verify_files(dir, files);
        }
        let exe = dir.join(EXE);
        if !exe.is_file() {
            return Err(format!("the staged update lost {}", exe.display()));
        }
        match (authenticode::signer(&exe), &self.trust) {
            (Ok(signer), Trust::Publisher) if signer != EXPECTED_PUBLISHER => Err(format!("the staged update is signed by {signer}, not {EXPECTED_PUBLISHER}")),
            (Err(e), Trust::Publisher) => Err(format!("the staged update couldn't be verified: {e}")),
            _ => Ok(()),
        }
    }
}

/// Has Windows write every program and library of the staged build to the disk, while the update
/// still shows as downloading.
///
/// Windows doesn't map a file as an image while bytes of it are only in its file cache: the
/// first run of a build `tar` had just unpacked waited 775 to 1,481 ms for that (the 146 MiB
/// library, n = 8), against 26 to 29 ms once the files were flushed (the setup does the same,
/// `apps/installer/src/install.rs` `flush`). Without it the first process to load the staged
/// library pays the wait: `first_start` below, or the update helper at the click (1.1 to 1.7 s
/// in six real updates whose staging step didn't run the build).
fn flush(dir: &Path) {
    let started = rune::time::Instant::now();
    let mut files = Vec::new();
    binaries(dir, &mut files);
    let flushed = files.iter().filter(|path| std::fs::OpenOptions::new().write(true).open(path).and_then(|file| file.sync_all()).is_ok()).count();
    log(&format!("updater: {flushed} of {} staged programs and libraries are on the disk after {} us", files.len(), started.elapsed().as_micros()));
}

/// Runs the staged build once, with `--version`, where nobody waits for it: so Windows has made
/// a process from its exe AND has loaded its library before the person clicks.
///
/// A packaged build is a thin exe that loads the app from a library beside it
/// (`apps/desktop-thin`). Two things are slow the first time and not after, and both were paid
/// between the click and the new window:
/// - Windows Defender checks a new exe the first time a process is made from it, inside
///   `CreateProcess` (391-1,654 ms for a thin exe it has not seen; 25-48 ms for one it has). It
///   keeps the answer for the file, also through a hard link and a renamed folder.
/// - Windows makes the image of a file that was just written the first time it is loaded: the
///   146 MiB library's first load took 87-492 ms right after the unpack (60-182 ms when the
///   file was flushed first), and 1-4 ms once its image had been made.
///
/// A suspended process that is ended before it runs (what this did while the app was one exe:
/// 694,598 -> 2,280 us at the click) pays the first only: the library is loaded by the exe's own
/// code. `--version` prints and exits before storage, the instance claim or a window
/// (`launch::print_version_if_asked`). A build that doesn't exit is ended after ten seconds.
fn first_start(exe: &Path) {
    let started = rune::time::Instant::now();
    let child = Command::new(exe).arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW).spawn();
    match child {
        Ok(mut child) => {
            let exited = (0..1_000).any(|_| {
                let done = matches!(child.try_wait(), Ok(Some(_)));
                if !done {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                done
            });
            if !exited {
                child.kill().ok();
                child.wait().ok();
            }
            log(&format!("updater: the staged {EXE} ran once ({}) in {} us", if exited { "its library loaded" } else { "ended after 10 s" }, started.elapsed().as_micros()));
        }
        Err(e) => log(&format!("updater: the staged {EXE} could not be run ahead: {e}")),
    }
}
/// `<root's parent>\.<root's name>.<what>`: beside the install, on its volume.
pub fn beside(root: &Path, what: &str) -> PathBuf {
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    root.parent().unwrap_or(root).join(format!(".{name}.{what}"))
}

fn check_replaceable(root: &Path) -> Result<(), String> {
    let parent = root.parent().ok_or_else(|| "The install folder has no parent folder.".to_owned())?;
    let probe = parent.join(format!(".opencode-rune-update-probe-{}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map(drop)
        .and_then(|()| std::fs::remove_file(&probe))
        .map_err(|_| format!("{} is not writable, so Koda can't update itself there.", parent.display()))
}

/// Windows' own bsdtar reads zip archives (a GNU tar earlier on PATH doesn't). It reads its
/// arguments in the ANSI code page, where a path with other characters (a user folder named
/// `测试`) arrives as `??` and the update fails: so no path goes in an argument. The archive
/// comes on standard input and the target is the working directory.
fn unpack_zip(zip: &Path, into: &Path) -> Result<(), String> {
    let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let archive = std::fs::File::open(zip).map_err(|e| format!("could not open update archive: {e}"))?;
    let out = Command::new(system.join("System32").join("tar.exe"))
        .args(["-xf", "-"])
        .current_dir(into)
        .stdin(archive)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("failed to run tar: {e}"))?;
    if !out.status.success() {
        return Err(format!("could not unpack update archive: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

/// The unpacked install folder: the archive's root, or its one folder.
fn locate(unpacked: &Path) -> Result<PathBuf, String> {
    if unpacked.join(EXE).is_file() {
        return Ok(unpacked.to_path_buf());
    }
    let dirs: Vec<PathBuf> = std::fs::read_dir(unpacked).map_err(|e| format!("could not read unpacked dir: {e}"))?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    match dirs.as_slice() {
        [one] if one.join(EXE).is_file() => Ok(one.clone()),
        _ => Err(format!("the update archive has no {EXE}")),
    }
}

/// Every `.exe` and `.dll` under `dir`.
fn binaries(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            binaries(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe") || x.eq_ignore_ascii_case("dll")) {
            out.push(p);
        }
    }
}

/// Clears what an earlier update left: the previous version's folder, unfinished unpacks and
/// downloads, and the helper's links or copies.
fn sweep(root: &Path, updates: &Path) {
    repair_interrupted(root);
    let mut helper_running = false;
    if let Ok(entries) = std::fs::read_dir(updates) {
        for e in entries.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(pid) = n.strip_prefix("download-").and_then(|s| s.split_once('-')).and_then(|(p, _)| p.parse::<u32>().ok())
                && bundle::process_gone(pid)
            {
                std::fs::remove_dir_all(e.path()).ok();
            } else if let Some(rest) = n.strip_prefix("opencode-update-helper-") {
                // A helper's copy can't be removed while it runs. A hard-linked helper can (its
                // file has another name, the staged executable's), so the app it waits on, the
                // pid in its name, stands for it, and its link stays until that app is gone.
                let Some(pid) = rest.strip_suffix(".exe").or_else(|| rest.strip_suffix(".dll"))
                    .and_then(|pid| pid.parse::<u32>().ok()) else { continue };
                let waiting = pid != std::process::id() && !bundle::process_gone(pid);
                if waiting || std::fs::remove_file(e.path()).is_err() {
                    helper_running = true;
                }
            }
        }
    }
    let root_intact = root.join(EXE).is_file();
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let keep_ready = receipt::staged()
        .and_then(|st| st.staged_path(root).file_name().map(|n| n.to_string_lossy().into_owned()));
    if let Some(parent) = root.parent()
        && let Ok(entries) = std::fs::read_dir(parent)
    {
        let old_prefix = format!(".{name}.old-");
        let staging_prefix = format!(".{name}.staging-");
        let ready_prefix = format!(".{name}.ready-");
        let entries: Vec<(String, PathBuf)> = entries.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
        let swap_in_progress = entries
            .iter()
            .any(|(n, _)| n.strip_prefix(&old_prefix).and_then(|pid| pid.parse::<u32>().ok()).is_some_and(|pid| !bundle::process_gone(pid)));
        for (n, path) in &entries {
            if root_intact
                && let Some(pid) = n.strip_prefix(&old_prefix).and_then(|pid| pid.parse::<u32>().ok())
                && bundle::process_gone(pid)
            {
                // A locked image does not protect the assets beside it. Never remove even one
                // entry on a refusal; another launch tries again. Stages belong to their helper.
                bundle::retire(path).ok();
            } else if let Some(pid) = n.strip_prefix(&staging_prefix).and_then(|s| s.split_once('-')).and_then(|(p, _)| p.parse::<u32>().ok())
                && bundle::process_gone(pid)
            {
                bundle::retire(path).ok();
            } else if root_intact
                && !swap_in_progress
                && !helper_running
                && let Some(rest) = n.strip_prefix(&ready_prefix)
                && keep_ready.as_deref().is_none_or(|k| !k.eq_ignore_ascii_case(n))
            {
                // Reclaim orphaned `.ready-*` folders from skipped releases (matching official
                // `installer.nsh:152-215` `removeStagedUpdates`), keeping any stage owned by a
                // still-living process (including another profile sharing this install root).
                let live_owner = rest
                    .split_once('-')
                    .and_then(|(_, tail)| tail.split_once('-'))
                    .and_then(|(pid, _)| pid.parse::<u32>().ok())
                    .is_some_and(|pid| pid == std::process::id() || !bundle::process_gone(pid));
                if !live_owner {
                    bundle::retire(path).ok();
                }
            }
        }
    }
}

/// If a non-transacted helper was killed in the window after moving `root` to `.old-<pid>` and
/// before placing the verified stage, restore `root` from the verified stage (or `.old-<pid>`)
/// once that helper PID is gone, before any `.old-*` retirement can run.
fn repair_interrupted(root: &Path) {
    if root.exists() {
        return;
    }
    let Some(parent) = root.parent() else { return };
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(entries) = std::fs::read_dir(parent) else { return };
    let mut dead_old: Option<PathBuf> = None;
    for e in entries.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if let Some(pid) = n.strip_prefix(&format!(".{name}.old-")).and_then(|p| p.parse::<u32>().ok())
            && bundle::process_gone(pid)
            && e.path().join(EXE).is_file()
        {
            dead_old = Some(e.path());
            break;
        }
    }
    let Some(old) = dead_old else { return };
    if let Some(st) = receipt::staged() {
        let staged_dir = st.staged_path(root);
        if bundle::matches_id(&staged_dir, &st.bundle) && std::fs::rename(&staged_dir, root).is_ok() {
            log(&format!("updater: completed interrupted swap of {} into {}", st.version, root.display()));
            return;
        }
    }
    if std::fs::rename(&old, root).is_ok() {
        log(&format!("updater: restored {} from {}", root.display(), old.display()));
    }
}

fn log(message: &str) {
    eprintln!("{message}");
}


