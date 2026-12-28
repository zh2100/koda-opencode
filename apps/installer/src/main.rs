//! `opencode-rune-setup.exe`: Koda's Windows setup. The wizard installs the app for
//! the user, with no administrator, where the updater expects it (`win_install`):
//!
//! 1. Read and accept the notice, then choose an install location and desktop shortcut.
//! 2. Ask permission to close the registered app if it is running.
//! 3. The embedded release archive (the `.tar.zst` the updater downloads) unpacks beside the install
//!    folder and takes its place with a rename, the way the updater swaps versions, so a failed
//!    install leaves the previous version as it was.
//! 4. The Start menu shortcut (and the desktop one), the Apps & features entry, the app's URL
//!    scheme (`koda://`) and the toasts' name and icon are
//!    registered (`win_install::register`).
//! 5. Only Finish with the launch checkbox checked opens the app in interactive mode.
//!
//! The browser engine isn't in the setup: the app downloads it in the background once it's idle
//! (`browser_pane::prefetch`), into the engine folder every Koda build shares.
//!
//! ```text
//! opencode-rune-setup.exe [--silent --accept-notice 1] [--desktop-shortcut] [--launch] [--dir <install folder>] [--log <file>]
//! ```
//!
//! `--silent` or `/S` requires explicit versioned consent. `--dir` names the final folder.
//!
//! Release builds are Authenticode-signed (the release workflow's `sign-windows` and
//! `sign-windows-setup`): the setup, and the install folder in its payload before it's archived.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
mod install;
#[cfg(target_os = "windows")]
mod pages;

fn main() {
    #[cfg(target_os = "windows")]
    std::process::exit(install::run());
    #[cfg(not(target_os = "windows"))]
    eprintln!("koda-setup installs Koda on Windows; other systems use their own packages.");
}
