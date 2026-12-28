//! The installing itself, shared by the pages and `--silent`.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use win_install::{EXE, Product};
mod target;
use std::sync::mpsc::{Receiver, Sender};
use target::Target;
pub use target::validate;

/// The app: a `.tar.zst` (or legacy `.zip`) of its install folder (see `build.rs`).
static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
const CREATE_SUSPENDED: u32 = 0x0000_0004;
const DETACHED_PROCESS: u32 = 0x0000_0008;
/// Allow a normal exit without forcibly terminating any process.
const CLOSE_GRACE: Duration = Duration::from_secs(10);

pub fn product() -> Product {
    Product::from_build(
        win_install::build_env::window_title(),
        win_install::build_env::bundle_id(),
        win_install::build_env::channel(),
        win_install::build_env::url_scheme(),
        win_install::build_env::version().unwrap_or(env!("CARGO_PKG_VERSION")),
    )
}

/// What the command line asked for.
#[derive(Clone, Default)]
pub struct Args {
    pub silent: bool,
    pub notice: Option<String>,
    pub desktop_shortcut: bool,
    pub launch: bool,
    pub dir: Option<PathBuf>,
    pub log: Option<PathBuf>,
}

impl Args {
    fn parse() -> Args {
        let mut a = Args::default();
        let mut it = std::env::args().skip(1);
        while let Some(flag) = it.next() {
            match flag.as_str() {
                "--silent" | "/S" => a.silent = true,
                "--accept-notice" => a.notice = it.next(),
                "--desktop-shortcut" => a.desktop_shortcut = true,
                "--launch" => a.launch = true,
                "--dir" => a.dir = Some(PathBuf::from(it.next().unwrap_or_default().replace('/', "\\"))),
                "--log" => a.log = it.next().map(PathBuf::from),
                _ => {}
            }
        }
        a
    }

    pub fn log(&self, line: &str) {
        let Some(path) = &self.log else { return };
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            writeln!(f, "[setup pid {}] {line}", std::process::id()).ok();
        }
    }
}

pub fn run() -> i32 {
    let args = Args::parse();
    let p = product();
    let Some(root) = args.dir.clone().or_else(|| win_install::installed_root(&p)).or_else(|| win_install::default_root(&p)) else {
        args.log("no folder to install in");
        return 1;
    };
    if !args.silent {
        return crate::pages::run(&p, &root, &args);
    }
    if args.notice.as_deref() != Some("1") {
        return 2;
    }
    match install(&p, &root, args.desktop_shortcut, &|line| args.log(line), &Control::Silent) {
        Ok(()) if args.launch => launch(&root, &args),
        Ok(()) => {
            // Nobody waits on a silent install's last moment: Windows' check of the new exe is paid here.
            first_start(&root, &args.log).join().ok();
            0
        }
        Err(e) => {
            args.log(&format!("couldn't install: {e}"));
            1
        }
    }
}

pub enum Update {
    Running,
    Extract(Option<u32>),
    Ready,
    Register,
    Flush,
    Restore,
    Finished(Result<(), String>),
}

pub enum Permit {
    Close,
    Commit,
    Cancel,
}
pub enum Control {
    Silent,
    Wizard(Sender<Update>, Receiver<Permit>),
}
impl Control {
    fn report(&self, update: Update) {
        if let Self::Wizard(tx, _) = self {
            tx.send(update).ok();
        }
    }
    fn checkpoint(&self) -> Result<(), String> {
        if let Self::Wizard(_, rx) = self
            && !matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))
        {
            return Err("已取消安装".into());
        }
        Ok(())
    }
    fn ready(&self) -> Result<(), String> {
        if let Self::Wizard(_, rx) = self {
            self.report(Update::Ready);
            if !matches!(rx.recv(), Ok(Permit::Commit)) {
                return Err("已取消安装".into());
            }
        }
        Ok(())
    }
    fn close(&self, root: &Path) -> Result<(), String> {
        if win_install::running_under(root).is_empty() {
            return Ok(());
        }
        if let Self::Wizard(_, rx) = self {
            self.report(Update::Running);
            if !matches!(rx.recv(), Ok(Permit::Close)) {
                return Err("请先保存工作并退出 Koda。".into());
            }
            win_install::request_close(root);
            let deadline = std::time::Instant::now() + CLOSE_GRACE;
            while std::time::Instant::now() < deadline {
                self.checkpoint()?;
                if win_install::running_under(root).is_empty() {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        Err("Koda 仍在运行。请从系统托盘退出 Koda，并关闭相关命令行后重试。".into())
    }
}

/// Installs the payload at `root` and registers it.
pub fn install(p: &Product, root: &Path, desktop_shortcut: bool, log: &dyn Fn(&str), control: &Control) -> Result<(), String> {
    if PAYLOAD.is_empty() {
        return Err("缺少应用文件，请重新获取完整安装包。".into());
    }
    let _lock = target::Lock::acquire(p)?;
    let target = validate(p, root)?;
    let started = std::time::Instant::now();
    log(&format!("installing {} {}", p.name(), p.version()));
    control.checkpoint()?;
    let parent = root.parent().ok_or("The install folder has no parent folder.")?;
    let size = env!("KODA_UNPACKED_BYTES").parse::<u64>().unwrap_or_default();
    let extra = if tar_zst::is_zstd(PAYLOAD) { 0 } else { PAYLOAD.len() as u64 };
    let existing = parent.ancestors().find(|d| d.is_dir()).ok_or("找不到安装磁盘。")?;
    target::check_space(existing, size.max(PAYLOAD.len() as u64) + extra + (16 << 20))?;
    if target == Target::Upgrade {
        control.close(root)?;
    }
    control.checkpoint()?;
    std::fs::create_dir_all(parent).map_err(|e| format!("无法创建安装目录，请选择可写位置：{e}"))?;
    let stage = tempfile::Builder::new().prefix(".koda-setup-").tempdir_in(parent).map_err(|e| format!("无法写入安装位置：{e}"))?;
    let staging = stage.path().join("new");
    let app = unpack(&staging, control, size)?;
    if !cfg!(debug_assertions) && !app.join("koda-browser.tar.zst").metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        return Err("缺少内置浏览器引擎，请重新获取完整安装包。".into());
    }
    if !cfg!(debug_assertions) && !app.join("koda-office.tar.zst").metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        return Err("缺少 Office 预览引擎，请重新获取完整安装包。".into());
    }
    if !app.join("LICENSE").is_file() || !app.join("THIRD_PARTY_NOTICES.md").is_file() || !app.join("notification-icon.png").is_file() {
        return Err("缺少许可文件或通知图标，请重新获取完整安装包。".into());
    }
    control.checkpoint()?;
    let backup = win_install::RegistrationBackup::capture(p, desktop_shortcut)?;
    control.ready()?;
    if validate(p, root)? != target || !win_install::running_under(root).is_empty() {
        return Err("安装目录或占用状态已变化，请重新检查后再试。".into());
    }
    let old = stage.path().join("previous");
    // No automatic TempDir cleanup past this point: even a panic must preserve the backup.
    let work = stage.keep();
    if target != Target::New
        && let Err(e) = rename(root, &old)
    {
        win_install::remove_dir(&work);
        return Err(format!("无法移动原目录，请检查文件占用和权限：{e}"));
    }
    if let Err(e) = rename(&app, root) {
        if target != Target::New
            && let Err(r) = rename(&old, root)
        {
            return Err(format!("无法写入应用文件：{e}\n恢复失败：{r}\n请保留备份目录：{}", old.display()));
        }
        win_install::remove_dir(&work);
        return Err(format!("无法写入应用文件：{e}"));
    }
    let result = (|| -> Result<(), String> {
        control.report(Update::Register);
        win_install::write_receipt(root)?;
        if let Err(e) = win_install::register(p, root, desktop_shortcut) {
            control.report(Update::Restore);
            return match backup.restore() {
                Ok(()) => Err(format!("登记应用失败：{e}")),
                Err(r) => Err(format!("登记应用失败：{e}\n部分系统设置未能恢复：{r}")),
            };
        }
        control.report(Update::Flush);
        let flushed = flush(root);
        log(&format!("flushed {} programs in {} ms", flushed.0, flushed.1.as_millis()));
        Ok(())
    })();
    if let Err(e) = result {
        control.report(Update::Restore);
        if rename(root, &app).is_err() || (target != Target::New && rename(&old, root).is_err()) {
            return Err(format!("{e}\n无法自动恢复，请保留并检查备份目录：{}", work.display()));
        }
        win_install::remove_dir(&work);
        return Err(e);
    }
    if !win_install::remove_dir(&work) {
        log(&format!("cleanup pending: {}", work.display()));
    }
    log(&format!("installed in {} ms", started.elapsed().as_millis()));
    Ok(())
}

/// Unpacks the embedded payload into `staging` and returns the app's folder in it.
/// `.tar.zst` payloads stream directly from memory via libzstd; legacy `.zip` payloads fall back
/// to Windows' own bsdtar on standard input (no path in argv, avoiding ANSI code-page corruption).
fn unpack(staging: &Path, control: &Control, total: u64) -> Result<PathBuf, String> {
    std::fs::create_dir(staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    control.report(Update::Extract(None));
    if tar_zst::is_zstd(PAYLOAD) {
        let mut written = 0;
        tar_zst::unpack_with_progress(PAYLOAD, staging, tar_zst::Policy { symlinks: false }, |n| {
            control.checkpoint()?;
            if total > 0 && (written == 0 || written * 85 / total != n * 85 / total) {
                control.report(Update::Extract(Some((n * 85 / total).min(84) as u32)));
            }
            written = n;
            Ok(())
        })?;
        if total != 0 && written != total {
            return Err("解压文件总量与打包记录不符，请重新获取安装包。".into());
        }
    } else {
        let zip = staging.join("payload.zip");
        std::fs::write(&zip, PAYLOAD).map_err(|e| format!("couldn't write the app: {e}"))?;
        let archive = std::fs::File::open(&zip).map_err(|e| format!("couldn't read the app: {e}"))?;
        let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let out = Command::new(system.join("System32").join("tar.exe"))
            .args(["-xf", "-"])
            .current_dir(staging)
            .stdin(archive)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("couldn't run tar: {e}"))?;
        std::fs::remove_file(&zip).ok();
        if !out.status.success() {
            return Err(format!("couldn't unpack the app: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
    }
    if staging.join(EXE).is_file() {
        return Ok(staging.to_path_buf());
    }
    let dirs: Vec<PathBuf> =
        std::fs::read_dir(staging).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    match dirs.as_slice() {
        [one] if one.join(EXE).is_file() => Ok(one.clone()),
        _ => Err(format!("The app in this setup has no {EXE}.")),
    }
}

/// Has Windows write every program and library of the new install to the disk now, while the
/// Installing page still shows; returns how many and how long it took.
///
/// Windows doesn't map a file as an image while bytes of it are only in its file cache: the
/// first run of a build `tar` had just unpacked waited 775 to 1,481 ms for that (the 146 MiB
/// library, n = 8, a folder Windows Defender doesn't scan), against 26 to 29 ms once the files
/// were flushed, and it is per file, not per MiB. Left alone it takes Windows 20 to 60 s.
/// The setup's own first start (`first_start`) begins when the last page shows, so a Launch
/// within a second of that page waited with it: 1,030 to 1,454 ms, against 15 to 80 ms after
/// a flush. The flush takes 1 to 2 s of the Installing page instead.
fn flush(root: &Path) -> (usize, Duration) {
    let started = std::time::Instant::now();
    let programs = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe") || x.eq_ignore_ascii_case("dll")))
        .filter(|path| OpenOptions::new().write(true).open(path).and_then(|file| file.sync_all()).is_ok())
        .count();
    (programs, started.elapsed())
}

fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last = None;
    for _ in 0..40 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

/// Makes a process from the installed exe and ends it before a line of it runs, on a thread of
/// its own (as the updater does for a staged update: `features/updater/src/windows.rs`).
///
/// Windows Defender checks a new executable the first time a process is made from it, inside
/// `CreateProcess`, before that process exists; opening, reading or mapping the file does not
/// get the answer early. For this exe, unpacked as here into a folder Defender scans, that is
/// 372,854 to 704,455 µs of the person's first start (the signed build of 23 Nov, n = 3; an
/// unsigned one 900,000 µs). Windows keeps the answer for the file, so paid here, while the last
/// page shows, their own first start (its Launch box, or the Start menu later) has its process
/// after 2,000 to 3,500 µs (the updater's measure of the same call).
pub fn first_start(root: &Path, log: &Option<PathBuf>) -> std::thread::JoinHandle<()> {
    let root = root.to_owned();
    let (exe, args) = (root.join(EXE), Args { log: log.clone(), ..Args::default() });
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let child = Command::new(&exe)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn();
        match child {
            Ok(mut child) => {
                child.kill().ok();
                child.wait().ok();
                args.log(&format!("Windows checked {} in {} µs", exe.display(), started.elapsed().as_micros()));
            }
            Err(e) => args.log(&format!("couldn't check {} ahead: {e}", exe.display())),
        }
        // The GPU's cache for this exe, made now in a process nobody waits for (`--warm-gpu`):
        // Direct3D keeps it per user and per exe path, so the first launch finds its pipelines
        // compiled and its cache databases made. Below normal, so the last page stays smooth.
        let warm = Command::new(&exe)
            .arg("--warm-gpu")
            .env_remove("__COMPAT_LAYER")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
            .spawn();
        if let Err(e) = warm {
            args.log(&format!("couldn't warm the GPU's cache for {}: {e}", exe.display()));
        }
    })
}

/// Starts the installed app, in the user's home folder, as its Start menu shortcut does.
///
/// Without `__COMPAT_LAYER`: Windows starts a setup program with its Program Compatibility
/// Assistant's layer (`DetectorsAppHealth`) in the environment, and a process created with that
/// variable runs with ntdll's shim engine (`apphelp.dll` hooking every module before `main`):
/// the app's first start would take 6,320 µs longer than the Start menu's, and so would every
/// start the app itself made afterwards (an update's relaunch).
pub fn launch(root: &Path, args: &Args) -> i32 {
    let exe = root.join(EXE);
    let home = std::env::var_os("USERPROFILE").map_or_else(|| root.to_path_buf(), PathBuf::from);
    match Command::new(&exe).current_dir(home).env_remove("__COMPAT_LAYER").creation_flags(DETACHED_PROCESS).spawn() {
        Ok(child) => {
            args.log(&format!("started {} (pid {})", exe.display(), child.id()));
            0
        }
        Err(e) => {
            args.log(&format!("couldn't start {}: {e}", exe.display()));
            1
        }
    }
}
