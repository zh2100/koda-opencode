//! Both entry points replace whole folders. Validate ownership before touching any process,
//! and check again immediately before the swap.
#![allow(unsafe_code)]
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use win_install::{EXE, Product};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
    Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDiskFreeSpaceExW, GetDriveTypeW},
    System::{Threading::CreateMutexW, WindowsProgramming::DRIVE_FIXED},
};

pub struct Lock(HANDLE);
impl Lock {
    pub fn acquire(p: &Product) -> Result<Self, String> {
        let name: Vec<_> = format!(r"Local\{}.setup", p.id()).encode_utf16().chain([0]).collect();
        // SAFETY: name is terminated, no security descriptor. Keeping the handle alive
        // holds the named object until the last installer releases it.
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if handle.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let lock = Self(handle);
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return Err("另一个安装任务正在进行，请稍后再试。".into());
            }
            Ok(lock)
        }
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: this owns the handle returned by CreateMutexW.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    New,
    Empty,
    Upgrade,
}

fn name_ok(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains([':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        && !["COM", "LPT"].iter().any(|s| stem.strip_prefix(s).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit()))
}

fn key(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase().replace('/', "\\"))
}

pub fn validate(p: &Product, root: &Path) -> Result<Target, String> {
    let path = root.to_string_lossy().replace('/', "\\");
    let bytes = path.as_bytes();
    if bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || &bytes[1..3] != b":\\"
        || !path[3..].trim_end_matches('\\').split('\\').all(name_ok)
    {
        return Err("请填写完整的本地安装路径，例如 D:\\Koda。".into());
    }
    if path.encode_utf16().count() > 208 {
        return Err("安装路径过长，请选择较短的目录。".into());
    }
    let drive: Vec<_> = path[..3].encode_utf16().chain([0]).collect();
    // SAFETY: drive is a terminated drive root.
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != DRIVE_FIXED {
        return Err("请选择本地固定磁盘上的文件夹。".into());
    }
    let dest = key(root);
    if win_install::protected_folders().iter().any(|d| key(d).starts_with(&dest))
        || ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"]
            .iter()
            .filter_map(std::env::var_os)
            .any(|d| dest.starts_with(key(Path::new(&d))))
        || std::env::current_exe().is_ok_and(|e| key(&e).starts_with(&dest))
    {
        return Err("不能使用系统目录、用户主目录或安装程序所在目录。".into());
    }
    for ancestor in root.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(meta) if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
                return Err("路径包含文件或目录链接，请选择普通文件夹。".into());
            }
            Ok(_) if ancestor != root && ancestor.join(win_install::RECEIPT).exists() => return Err("不能嵌套在其他安装目录内。".into()),
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(format!("无法访问该目录：{e}")),
        }
    }
    let registered = win_install::installed_root(p);
    let here = registered.as_ref().is_some_and(|d| key(d) == dest);
    if !here && registered.is_some_and(|d| d.join(EXE).is_file()) {
        return Err("已有 Koda 安装，请在原目录更新。如需更换位置，请先卸载旧版。".into());
    }
    if !root.try_exists().map_err(|e| e.to_string())? {
        return Ok(Target::New);
    }
    let mut files = fs::read_dir(root).map_err(|e| e.to_string())?.peekable();
    if files.peek().is_none() {
        return Ok(Target::Empty);
    }
    if !here || !root.join(EXE).is_file() || !win_install::has_receipt(root) {
        return Err("此文件夹包含其他文件。请选择空文件夹或已登记的 Koda 安装目录。".into());
    }
    for file in files {
        let file = file.map_err(|e| e.to_string())?;
        let meta = fs::symlink_metadata(file.path()).map_err(|e| e.to_string())?;
        if !meta.is_file()
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || !matches!(
                file.file_name().to_str(),
                Some(
                    EXE | "koda.dll"
                        | "koda-browser.tar.zst"
                        | "koda-office.tar.zst"
                        | "koda-cli.exe"
                        | "koda-cli.version"
                        | "install.json"
                        | "notification-icon.png"
                        | "LICENSE"
                        | "THIRD_PARTY_NOTICES.md"
                        | "process-lock-win32-x64.node"
                        | "process-lock-manifest.json"
                )
            )
        {
            return Err(format!("安装目录存在其他文件，请先移出：{}", file.file_name().to_string_lossy()));
        }
    }
    Ok(Target::Upgrade)
}

pub fn check_space(parent: &Path, needed: u64) -> Result<(), String> {
    let name: Vec<_> = parent.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: the path is terminated and free is a live output; unused fields are optional.
    if unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if free < needed {
        return Err(format!("磁盘空间不足，需要 {} MB，可用 {} MB。", needed.div_ceil(1 << 20), free >> 20));
    }
    Ok(())
}
