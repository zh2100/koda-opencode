use super::*;

/// The socket for this app. Connections use `try_socket_path` to report directory errors.
#[cfg(feature = "engine")]
pub fn socket_path() -> PathBuf {
    try_socket_path().unwrap_or_else(|_| fallback_dir().join(socket_name()))
}

#[cfg(feature = "engine")]
pub fn try_socket_path() -> Result<PathBuf, &'static str> {
    if let Some(custom) = dev_override("OPENCODE_BROWSER_SOCKET") {
        return custom_socket(Path::new(&custom));
    }
    let dirs = engine_dirs().ok_or(NO_DIRS)?;
    let name = socket_name();
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::DirBuilderExt;
        // The cache may already be shared with other callers. Create a dedicated socket
        // directory with private permissions from the outset, and validate it before use.
        let dir = dirs.cache().join("ipc");
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .map_err(|_| "Couldn't create the browser socket directory.")?;
        let dir = dir.canonicalize().map_err(|_| "Couldn't resolve the browser socket directory.")?;
        custom_socket(&dir.join(name)).map_err(
            |_| "The browser IPC directory must be owned by you with mode 0700 and have secure parent directories.",
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        create_private_dir(dirs.cache()).ok();
        fit_socket(dirs.cache().join(name))
    }
}

/// The longest path a socket binds: `sun_path` holds 104 bytes on macOS and 108 on Windows, with
/// the NUL. Past it the engine can't listen and ends while starting. (Linux keeps its path: the
/// same limit applies there, but nothing has run this on Linux yet.)
#[cfg(all(feature = "engine", not(target_os = "linux")))]
const SOCKET_PATH_MAX: usize = if cfg!(target_os = "macos") { 103 } else { 107 };

/// `path`, or when it is too long for a socket (a long home folder or `RUNE_DIRS_ROOT`: the
/// cache's own part of it is about 60 bytes on macOS), `s-<hash of path>.sock` in a folder only
/// this user can open under the system's short per-user temporary folder. A path that fits stays
/// where every app and engine before this looked; a long one never worked, so no running engine
/// is lost. The hash keeps two apps, or one app with two homes, apart.
#[cfg(all(feature = "engine", not(target_os = "linux")))]
fn fit_socket(path: PathBuf) -> Result<PathBuf, &'static str> {
    const ERR: &str = "Couldn't create the browser socket directory.";
    if path.as_os_str().len() <= SOCKET_PATH_MAX {
        return Ok(path);
    }
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let hash: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    let dir = short_socket_dir();
    create_private_dir(&dir).map_err(|_| ERR)?;
    let short = dir.join(format!("s-{hash}.sock"));
    if short.as_os_str().len() > SOCKET_PATH_MAX {
        return Err(ERR);
    }
    Ok(short)
}

/// macOS: `TMPDIR` (the system's per-user `/var/folders/…/T`, private to the user and about 50
/// bytes, unless it was moved), or when that is too long too, the folder the system names.
#[cfg(all(feature = "engine", target_os = "macos"))]
#[allow(unsafe_code)]
fn short_socket_dir() -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    // `/s-<16 hex>.sock` inside `opencode-browser`.
    const LEAF: usize = 24;
    let tmp = std::env::temp_dir();
    let candidate = tmp.join("opencode-browser");
    if candidate.as_os_str().len() + LEAF <= SOCKET_PATH_MAX {
        return candidate;
    }
    let mut buf = [0u8; 1024];
    // SAFETY: confstr writes at most `buf.len()` bytes, NUL included, and returns the length the
    // whole value needs (0 on failure).
    let n = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr().cast(), buf.len()) };
    let base = if n > 1 && n <= buf.len() { PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..n - 1])) } else { tmp };
    base.join("opencode-browser")
}

/// Windows: the user's own temporary folder, or when its path is too long (a long user folder name,
/// or a short one in a script whose UTF-8 bytes add up: Cyrillic, CJK), the same folder by its 8.3
/// name where the volume keeps them, or a short folder only this user can open (`private_dir`)
/// where it doesn't. Without them such a user had no browser at all: "Couldn't create the browser
/// socket directory."
#[cfg(all(feature = "engine", windows))]
#[allow(unsafe_code)]
fn short_socket_dir() -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    // `\s-<16 hex>.sock` inside `opencode-browser`.
    const LEAF: usize = 24;
    let tmp = std::env::temp_dir();
    let candidate = tmp.join("opencode-browser");
    if candidate.as_os_str().len() + LEAF <= SOCKET_PATH_MAX {
        return candidate;
    }
    let wide: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buf = [0u16; 1024];
    // SAFETY: `wide` is a NUL-terminated path that outlives the call; the call writes at most
    // `buf.len()` units, NUL included, and returns the length written without it (0 on failure, or
    // the size it needs when `buf` is too small).
    let n = unsafe {
        windows::Win32::Storage::FileSystem::GetShortPathNameW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut buf))
    } as usize;
    let base = if n > 0 && n < buf.len() { PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])) } else { tmp };
    let short = base.join("opencode-browser");
    if short.as_os_str().len() + LEAF <= SOCKET_PATH_MAX {
        return short;
    }
    // No 8.3 name either (8.3 off, ReFS, a Dev Drive): a short folder only this user can open.
    crate::private_dir::private_short_dir().unwrap_or(short)
}

/// The engine chmods its socket's parent. On Linux, only pass an override in an already private
/// directory, using a path that another user can't replace between this check and spawn.
#[cfg(feature = "engine")]
pub(crate) fn custom_socket(path: &Path) -> Result<PathBuf, &'static str> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        const ERR: &str = "Choose an existing private directory (mode 0700, no symlinks) for the browser socket.";
        let path = std::path::absolute(path).map_err(|_| ERR)?;
        let parent = path.parent().ok_or(ERR)?;
        let uid = user_id();
        let mut prefix = PathBuf::new();
        for component in parent.components() {
            prefix.push(component);
            let meta = prefix.symlink_metadata().map_err(|_| ERR)?;
            if !meta.is_dir() || (meta.uid() != 0 && meta.uid() != uid) {
                return Err(ERR);
            }
            if prefix == parent {
                if meta.uid() != uid || meta.mode() & 0o7777 != 0o700 {
                    return Err(ERR);
                }
            } else if meta.mode() & 0o022 != 0 && meta.mode() & 0o1000 == 0 {
                // A sticky ancestor (e.g. /tmp) protects the next owned directory.
                return Err(ERR);
            }
        }
        path.file_name().ok_or(ERR)?;
        Ok(path)
    }
    #[cfg(not(target_os = "linux"))]
    Ok(path.to_owned())
}

/// The engine serves one app at a time: the last to connect takes every frame and tab update,
/// and every app numbers its tabs from 1. So each app (by executable path) runs its own engine.
#[cfg(feature = "engine")]
pub fn socket_name_for(exe: &Path, uid: u32) -> String {
    format!("browser-{uid}-{}.sock", exe_tag(exe))
}

#[cfg(feature = "engine")]
fn socket_name() -> String {
    #[cfg(unix)]
    let uid = user_id();
    #[cfg(windows)]
    let uid = 0;
    socket_name_for(&std::env::current_exe().unwrap_or_default(), uid)
}

/// Eight hex digits of the executable path's hash, pairing an app's socket with its profile.
#[cfg(feature = "engine")]
pub(crate) fn exe_tag(exe: &Path) -> String {
    let digest = Sha256::digest(exe.as_os_str().as_encoded_bytes());
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(all(feature = "engine", not(target_os = "linux")))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
