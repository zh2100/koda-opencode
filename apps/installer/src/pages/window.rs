use super::*;
use windows::Win32::{
    System::Com::*,
    UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    },
};
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::HiDpi::*};

pub(super) fn browse(ui: &Ui) {
    let result = (|| -> windows::core::Result<String> {
        // SAFETY: invoked on the owning STA. Shell strings are copied then freed with COM.
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(windows::core::w!("选择 Koda 安装目录"))?;
            let root = ui.root();
            if let Some(dir) = root.ancestors().find(|d| d.is_dir()) {
                let path = windows::core::HSTRING::from(dir.as_os_str());
                if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&path, None) {
                    dialog.SetFolder(&folder).ok();
                }
            }
            dialog.Show(Some(windows::Win32::Foundation::HWND(ui.hwnd)))?;
            let ptr = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let result = ptr.to_string();
            CoTaskMemFree(Some(ptr.0.cast()));
            Ok(result?)
        }
    })();
    match result {
        Ok(s) => {
            // SAFETY: the edit control copies this terminated path before return.
            unsafe {
                SetWindowTextW(ui.child(PATH), wide(&s).as_ptr());
            }
            ui.check_location();
        }
        Err(e) if e.code() == windows::core::HRESULT::from_win32(ERROR_CANCELLED) => (),
        Err(e) => {
            ui.message(&format!("无法打开文件夹选择器，请直接输入路径。\n{e}"), MB_ICONWARNING);
        }
    }
}

const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
fn resize(ui: &Ui, dpi: u32, recommended: Option<RECT>) {
    // SAFETY: monitor/rectangle buffers are caller-owned and remain live through each call.
    unsafe {
        let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mon = if let Some(r) = recommended {
            MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(ui.hwnd, MONITOR_DEFAULTTOPRIMARY)
        };
        GetMonitorInfoW(mon, &mut monitor);
        let area = monitor.rcWork;
        let mut frame = RECT::default();
        AdjustWindowRectExForDpi(&mut frame, STYLE, 0, 0, dpi);
        let fw = frame.right - frame.left;
        let fh = frame.bottom - frame.top;
        let avail_w = area.right - area.left - fw;
        let avail_h = area.bottom - area.top - fh;
        ui.scale.set((dpi as f64 / 96.).min(avail_w as f64 / 720.).min(avail_h as f64 / 440.).max(0.5));
        let width = ui.px(720) + fw;
        let height = ui.px(440) + fh;
        let x = recommended.map_or((area.left + area.right - width) / 2, |r| r.left);
        let y = recommended.map_or((area.top + area.bottom - height) / 2, |r| r.top);
        SetWindowPos(
            ui.hwnd,
            null_mut(),
            x.min(area.right - width).max(area.left),
            y.min(area.bottom - height).max(area.top),
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        ui.layout();
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: run sets USERDATA only after construction, to an immutable Ui that outlives
    // DestroyWindow. All interior mutation is on this thread; no unique reference is held
    // during a reentrant callback. lParam layouts are guaranteed by the matching messages.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Ui;
        let Some(ui) = ptr.as_ref() else { return DefWindowProcW(hwnd, msg, w, l) };
        match msg {
            WM_CLOSE => ui.dispatch(Event::Cancel),
            WM_COMMAND => ui.command((w & 65535) as i32, (w >> 16) as u32),
            WM_TIMER if w == WORK => ui.poll(),
            WM_TIMER if w == CHECK => {
                KillTimer(hwnd, CHECK);
                ui.check_location();
            }
            WM_DPICHANGED => resize(ui, (w & 65535) as u32, Some(*(l as *const RECT))),
            WM_THEMECHANGED | WM_SETTINGCHANGE => {
                ui.hc.set(paint::high_contrast());
                notice::format(ui);
                InvalidateRect(hwnd, null(), 1);
            }
            WM_PAINT => paint::page(ui),
            WM_ERASEBKGND => return 1,
            WM_DRAWITEM => {
                paint::button(ui, &*(l as *const DRAWITEMSTRUCT));
                return 1;
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN if !ui.hc.get() => {
                let body = GetDlgCtrlID(l as HWND) == BODY;
                SetTextColor(w as HDC, paint::rgb(if body { paint::MUTED } else { paint::TEXT }));
                SetBkColor(w as HDC, paint::rgb(if body { paint::PANEL } else { paint::WHITE }));
                return if body { ui.panel as isize } else { GetStockObject(WHITE_BRUSH) as isize };
            }
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
        0
    }
}

pub fn run(p: &Product, root: &Path, args: &Args) -> i32 {
    // SAFETY: the message loop and children live entirely on this STA. Window class
    // resources come from the running module and shared system cursor table.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return 1;
        }
        use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        let rich = LoadLibraryExW(wide("Msftedit.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        let instance = GetModuleHandleW(null());
        let class = wide("KodaSetupWizard");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hIcon: LoadIconW(instance, std::ptr::without_provenance(1)),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return 1;
        }
        let title = wide(&format!("{} 安装程序", p.name()));
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            720,
            480,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return 1;
        }
        let ui = Ui {
            hwnd,
            product: p.clone(),
            args: args.clone(),
            state: Cell::new(State::Notice(Consent::Unchecked)),
            scale: Cell::new(1.),
            hc: Cell::new(paint::high_contrast()),
            font: Cell::new(null_mut()),
            panel: CreateSolidBrush(paint::rgb(paint::PANEL)),
            art: paint::Art::load(),
            hint: RefCell::new(None),
            job: RefCell::new(None),
        };
        if !ui.create(root) {
            ui.message("无法创建安装向导。", MB_ICONERROR);
            return 1;
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&ui as *const Ui) as isize);
        resize(&ui, GetDpiForWindow(hwnd), None);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetFocus(ui.child(BODY));
        let mut m = MSG::default();
        let code = loop {
            match GetMessageW(&mut m, null_mut(), 0, 0) {
                0 => break m.wParam as i32,
                -1 => break 1,
                _ => (),
            }
            if m.message == WM_KEYDOWN {
                match m.wParam as u16 {
                    VK_ESCAPE => {
                        ui.dispatch(Event::Cancel);
                        continue;
                    }
                    VK_RETURN => {
                        let id = GetDlgCtrlID(GetFocus());
                        let target = if matches!(id, BROWSE | FULL | BACK | CANCEL) { id } else { NEXT };
                        if IsWindowEnabled(ui.child(target)) != 0 && IsWindowVisible(ui.child(target)) != 0 {
                            ui.command(target, BN_CLICKED);
                        }
                        continue;
                    }
                    _ => (),
                }
            }
            if IsDialogMessageW(hwnd, &m) == 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
        DeleteObject(ui.font.get());
        DeleteObject(ui.panel);
        if !rich.is_null() {
            FreeLibrary(rich);
        }
        CoUninitialize();
        code
    }
}
