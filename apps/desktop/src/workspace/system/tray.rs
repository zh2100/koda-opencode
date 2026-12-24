//! Windows notification-area entry for Koda.
//!
//! The tray owns a message-only window on its own thread. It offers a reliable way to reopen the
//! desktop window and a clear "Exit Koda" action that closes the app through its normal shutdown
//! path, which in turn stops the bundled service when the app exits.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, Once, OnceLock};

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, HWND_MESSAGE, IMAGE_ICON, LR_DEFAULTSIZE,
    LoadImageW, MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW, PostQuitMessage,
    RegisterClassExW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTALIGN,
    TrackPopupMenu, TranslateMessage, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_OVERLAPPED,
};

const TRAY_MESSAGE: u32 = WM_APP + 0x42;
const TRAY_STOP: u32 = WM_APP + 0x43;
const OPEN_COMMAND: usize = 1;
const NEW_SESSION_COMMAND: usize = 2;
const EXIT_COMMAND: usize = 3;
const RECENT_COMMAND_BASE: usize = 1000;
const ICON_ID: u32 = 1;
const CLASS_NAME: &[u16] = &[
    b'K' as u16,
    b'o' as u16,
    b'd' as u16,
    b'a' as u16,
    b'T' as u16,
    b'r' as u16,
    b'a' as u16,
    b'y' as u16,
    0,
];

static STARTED: Once = Once::new();
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static RECENT: OnceLock<Mutex<Vec<RecentItem>>> = OnceLock::new();

#[derive(Clone, Debug)]
struct RecentItem {
    label: String,
    link: String,
}

/// Publishes the latest sessions for the notification-area menu. The UI thread owns the source
/// data, while the tray thread only takes a short snapshot when it builds the menu.
pub fn set_recent(items: Vec<(String, String)>) {
    let recent = RECENT.get_or_init(|| Mutex::new(Vec::new()));
    let mut current = recent
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    current.clear();
    current.extend(
        items
            .into_iter()
            .take(8)
            .map(|(label, link)| RecentItem { label, link }),
    );
}

/// Starts the notification-area icon once for this process.
pub fn start() {
    STARTED.call_once(|| {
        std::thread::Builder::new()
            .name("koda-tray".into())
            .spawn(run)
            .ok();
    });
}

/// Removes the icon before the process finishes. The app's own quit hook has already begun by the
/// time this runs, so the tray never becomes an orphaned notification-area entry.
pub fn stop() {
    let hwnd = TRAY_HWND.load(Ordering::Acquire) as HWND;
    if !hwnd.is_null() {
        // SAFETY: `hwnd` is the message-only window created by the tray thread.
        unsafe { _ = PostMessageW(hwnd, TRAY_STOP, 0, 0) };
    }
}

fn run() {
    // SAFETY: all Win32 calls below are made on the thread that owns the tray window and its
    // message queue. Pointers are static strings or values kept alive until each call returns.
    unsafe {
        let instance = GetModuleHandleW(null());
        let icon = LoadImageW(instance, 1usize as _, IMAGE_ICON, 16, 16, LR_DEFAULTSIZE) as _;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            hInstance: instance,
            lpfnWndProc: Some(window_proc),
            lpszClassName: CLASS_NAME.as_ptr(),
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return;
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME.as_ptr(),
            CLASS_NAME.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        TRAY_HWND.store(hwnd as isize, Ordering::Release);
        let mut data = notify_data(hwnd, icon);
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            TRAY_HWND.store(0, Ordering::Release);
            _ = DestroyWindow(hwnd);
            return;
        }
        data.Anonymous.uVersion = 4;
        _ = Shell_NotifyIconW(NIM_SETVERSION, &data);

        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        TRAY_HWND.store(0, Ordering::Release);
    }
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn notify_data(hwnd: HWND, icon: *mut c_void) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: TRAY_MESSAGE,
        hIcon: icon,
        ..Default::default()
    };
    let tip: Vec<u16> = "Koda".encode_utf16().chain(std::iter::once(0)).collect();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    data
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        TRAY_MESSAGE => match (lparam as u32) & 0xffff {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT => unsafe { open_koda() },
            WM_RBUTTONUP | WM_CONTEXTMENU => unsafe { show_menu(hwnd) },
            _ => {}
        },
        // Some notification-area implementations deliver the context-menu request directly to
        // the owner window instead of through the callback message.
        WM_CONTEXTMENU => unsafe { show_menu(hwnd) },
        WM_COMMAND => match (wparam & 0xffff) as usize {
            OPEN_COMMAND => unsafe { open_koda() },
            NEW_SESSION_COMMAND => unsafe { open_koda_link("new-session") },
            EXIT_COMMAND => unsafe { exit_koda() },
            command if command >= RECENT_COMMAND_BASE => {
                let item = RECENT
                    .get()
                    .and_then(|items| items.lock().ok())
                    .and_then(|items| items.get(command - RECENT_COMMAND_BASE).cloned());
                if let Some(item) = item {
                    unsafe { open_koda_link(&item.link) };
                }
            }
            _ => {}
        },
        TRAY_STOP => _ = DestroyWindow(hwnd),
        WM_DESTROY => {
            let data = notify_data(hwnd, null_mut());
            _ = Shell_NotifyIconW(NIM_DELETE, &data);
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    0
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn show_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let recent = ['最' as u16, '近' as u16, 0];
    let open = [
        '打' as u16,
        '开' as u16,
        ' ' as u16,
        'K' as u16,
        'o' as u16,
        'd' as u16,
        'a' as u16,
        0,
    ];
    let new_session = ['新' as u16, '建' as u16, '会' as u16, '话' as u16, 0];
    let exit = [
        '退' as u16,
        '出' as u16,
        'K' as u16,
        'o' as u16,
        'd' as u16,
        'a' as u16,
        0,
    ];
    _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, recent.as_ptr());
    let recent_items = RECENT
        .get()
        .and_then(|items| items.lock().ok())
        .map(|items| items.clone())
        .unwrap_or_default();
    for (index, item) in recent_items.iter().enumerate() {
        let label: Vec<u16> = item
            .label
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        _ = AppendMenuW(menu, MF_STRING, RECENT_COMMAND_BASE + index, label.as_ptr());
    }
    if recent_items.is_empty() {
        let empty = [
            '暂' as u16,
            '无' as u16,
            '最' as u16,
            '近' as u16,
            '会' as u16,
            '话' as u16,
            0,
        ];
        _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, empty.as_ptr());
    }
    _ = AppendMenuW(menu, MF_SEPARATOR, 0, null());
    _ = AppendMenuW(menu, MF_STRING, OPEN_COMMAND, open.as_ptr());
    _ = AppendMenuW(menu, MF_STRING, NEW_SESSION_COMMAND, new_session.as_ptr());
    _ = AppendMenuW(menu, MF_SEPARATOR, 0, null());
    _ = AppendMenuW(menu, MF_STRING, EXIT_COMMAND, exit.as_ptr());
    let mut point = POINT { x: 0, y: 0 };
    GetCursorPos(&mut point);
    SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_BOTTOMALIGN,
        point.x,
        point.y,
        0,
        hwnd,
        null(),
    );
    _ = DestroyMenu(menu);
    _ = PostMessageW(hwnd, WM_NULL, 0, 0);
    if command != 0 {
        _ = PostMessageW(hwnd, WM_COMMAND, command as WPARAM, 0);
    }
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn open_koda() {
    open_koda_link("");
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn open_koda_link(path: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let mut command = std::process::Command::new(exe);
        if !path.is_empty() {
            let product = crate::launch::product();
            let scheme = product.scheme();
            command.arg(format!("{scheme}://{path}"));
        }
        let _ = command.spawn();
    }
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn exit_koda() {
    if let Ok(exe) = std::env::current_exe()
        && let Some(root) = exe.parent()
    {
        let _ = win_install::close_running(root, std::time::Duration::from_secs(3));
    }
    stop();
}
