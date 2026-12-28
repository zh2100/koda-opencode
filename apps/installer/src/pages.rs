//! Per-user, assisted installation with a selectable folder, as in the NSIS settings
//! in packages/desktop/electron-builder.config.ts. The notice and artwork are Koda's.
#![allow(unsafe_code)]
mod machine;
mod notice;
mod paint;
mod window;

use crate::install::{self, Args, Control, Permit, Update};
use machine::{Consent, Effect, Event, State};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver, Sender};
use win_install::Product;
pub use window::run;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const NOTICE: &str = include_str!("../assets/notice.zh-CN.txt");
const BODY: i32 = 101;
const ACCEPT: i32 = 102;
const FULL: i32 = 103;
const PATH: i32 = 104;
const BROWSE: i32 = 105;
const DESKTOP: i32 = 106;
const LAUNCH: i32 = 107;
const BACK: i32 = 108;
const CANCEL: i32 = 109;
const NEXT: i32 = 110;
const WORK: usize = 1;
const CHECK: usize = 2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn text(hwnd: HWND) -> String {
    // SAFETY: allocated space includes the terminator, GetWindowTextW bounds the copy.
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(hwnd) as usize + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
struct Job {
    tx: Sender<Permit>,
    rx: Receiver<Update>,
}
struct Ui {
    hwnd: HWND,
    product: Product,
    args: Args,
    state: Cell<State>,
    scale: Cell<f64>,
    hc: Cell<bool>,
    font: Cell<HFONT>,
    panel: HBRUSH,
    art: paint::Art,
    hint: RefCell<Option<String>>,
    job: RefCell<Option<Job>>,
}

impl Ui {
    fn px(&self, n: i32) -> i32 {
        (f64::from(n) * self.scale.get()).round() as i32
    }
    fn child(&self, id: i32) -> HWND {
        // SAFETY: the child IDs are fixed for the lifetime of this top-level window.
        unsafe { GetDlgItem(self.hwnd, id) }
    }
    fn checked(&self, id: i32) -> bool {
        // SAFETY: a synchronous button query, with no pointer arguments.
        unsafe { SendMessageW(self.child(id), BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
    }
    fn root(&self) -> PathBuf {
        PathBuf::from(text(self.child(PATH)).replace('/', "\\"))
    }
    fn message(&self, msg: &str, flags: u32) -> i32 {
        // SAFETY: owner and both UTF-16 strings remain valid for the whole modal call.
        unsafe { MessageBoxW(self.hwnd, wide(msg).as_ptr(), wide(&format!("{} 安装程序", self.product.name())).as_ptr(), flags) }
    }
    fn create(&self, root: &Path) -> bool {
        let body = notice::body();
        let edit = ES_AUTOHSCROLL as u32;
        let check = BS_AUTOCHECKBOX as u32;
        let button = BS_OWNERDRAW as u32;
        let controls = [
            (BODY, "RICHEDIT50W", body.replace('\n', "\r\n"), WS_VSCROLL | (ES_READONLY | ES_MULTILINE | ES_AUTOVSCROLL) as u32),
            (ACCEPT, "BUTTON", "我已阅读并同意软件声明".into(), check),
            (FULL, "BUTTON", "查看完整声明".into(), button),
            (PATH, "EDIT", root.display().to_string(), edit),
            (BROWSE, "BUTTON", "浏览…".into(), button),
            (DESKTOP, "BUTTON", "创建桌面快捷方式".into(), check),
            (LAUNCH, "BUTTON", format!("完成后启动 {}", self.product.name()), check),
            (BACK, "BUTTON", "上一步".into(), button),
            (CANCEL, "BUTTON", "取消".into(), button),
            (NEXT, "BUTTON", "下一步".into(), button),
        ];
        // SAFETY: the child classes copy their text. The parent owns all created controls.
        unsafe {
            for (id, class, label, style) in controls {
                let c = CreateWindowExW(
                    0,
                    wide(class).as_ptr(),
                    wide(&label).as_ptr(),
                    WS_CHILD | WS_TABSTOP | style,
                    0,
                    0,
                    0,
                    0,
                    self.hwnd,
                    id as usize as HMENU,
                    null_mut(),
                    null(),
                );
                if c.is_null() {
                    return false;
                }
            }
            SendMessageW(self.child(PATH), EM_LIMITTEXT, 1024, 0);
            let desktop = self.args.desktop_shortcut
                || win_install::installed_root(&self.product).is_none()
                || win_install::desktop_shortcut_exists(&self.product);
            SendMessageW(self.child(DESKTOP), BM_SETCHECK, desktop as usize, 0);
            SendMessageW(self.child(LAUNCH), BM_SETCHECK, 1, 0);
        }
        true
    }
    fn layout(&self) {
        let f = paint::font(self.px(15), false);
        let positions = [
            (BODY, 48, 128, 632, 166),
            (ACCEPT, 32, 318, 264, 30),
            (FULL, 586, 318, 110, 30),
            (PATH, 75, 193, 496, 24),
            (BROWSE, 596, 183, 92, 42),
            (DESKTOP, 32, 284, 286, 30),
            (LAUNCH, 288, 311, 210, 30),
            (BACK, 24, 389, 92, 36),
            (CANCEL, 480, 389, 92, 36),
            (NEXT, 584, 389, 112, 36),
        ];
        // SAFETY: synchronous positioning/font updates on this UI thread. The old font is
        // released only after every child has stopped using it.
        unsafe {
            for (id, x, y, w, h) in positions {
                let c = self.child(id);
                SendMessageW(c, WM_SETFONT, f as usize, 0);
                MoveWindow(c, self.px(x), self.px(y), self.px(w), self.px(h), 0);
            }
            DeleteObject(self.font.replace(f));
        }
        notice::format(self);
        self.show();
    }
    fn show(&self) {
        let state = self.state.get();
        let (visible, label, focus): (&[i32], &str, i32) = match state {
            State::Notice(_) => (&[BODY, ACCEPT, FULL, CANCEL, NEXT], "下一步", BODY),
            State::Location => (&[PATH, BROWSE, DESKTOP, BACK, CANCEL, NEXT], "开始安装", PATH),
            State::Done | State::Launching => (&[LAUNCH, NEXT], "完成", NEXT),
            State::Failed => (&[BACK, CANCEL, NEXT], "重试", BACK),
            _ => (&[CANCEL], "", CANCEL),
        };
        // SAFETY: all control handles belong to the same window thread. No mutable borrow
        // of the UI extends across these synchronous Windows messages.
        unsafe {
            for id in BODY..=NEXT {
                ShowWindow(self.child(id), if visible.contains(&id) { SW_SHOWNA } else { SW_HIDE });
            }
            SetWindowTextW(self.child(NEXT), wide(label).as_ptr());
            let busy = visible.len() == 1;
            MoveWindow(self.child(CANCEL), self.px(if busy { 604 } else { 480 }), self.px(389), self.px(92), self.px(36), 1);
            EnableWindow(self.child(CANCEL), (!busy || matches!(state, State::Preparing(_))) as i32);
            EnableWindow(self.child(NEXT), (!matches!(state, State::Notice(Consent::Unchecked) | State::Launching)) as i32);
            if state == State::Location {
                self.check_location();
                SendMessageW(self.child(PATH), EM_SETSEL, usize::MAX, -1);
            }
            SetFocus(self.child(focus));
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    fn check_location(&self) -> bool {
        if self.state.get() != State::Location {
            return false;
        }
        let error = install::validate(&self.product, &self.root()).err();
        let valid = error.is_none();
        self.hint.replace(error);
        // SAFETY: live child and parent on the UI thread.
        unsafe {
            EnableWindow(self.child(NEXT), valid as i32);
            InvalidateRect(self.hwnd, null(), 0);
        }
        valid
    }
    fn start(&self) {
        let (tx, updates) = mpsc::channel();
        let (permits, rx) = mpsc::channel();
        let (p, args, root, desktop) = (self.product.clone(), self.args.clone(), self.root(), self.checked(DESKTOP));
        self.job.replace(Some(Job { tx: permits, rx: updates }));
        std::thread::spawn(move || {
            let result = install::install(&p, &root, desktop, &|line| args.log(line), &Control::Wizard(tx.clone(), rx));
            if let Err(e) = &result {
                args.log(e);
            }
            tx.send(Update::Finished(result)).ok();
        });
        // SAFETY: window-owned timer; UI drains only this job until completion.
        unsafe {
            SetTimer(self.hwnd, WORK, 40, None);
        }
    }
    fn poll(&self) {
        if matches!(self.state.get(), State::ConfirmClose | State::ConfirmCancel(_)) {
            return;
        }
        loop {
            let update = self.job.borrow().as_ref().map(|j| j.rx.try_recv());
            let update = match update {
                Some(Ok(u)) => u,
                Some(Err(mpsc::TryRecvError::Disconnected)) => Update::Finished(Err("安装任务意外中断。".into())),
                _ => break,
            };
            if matches!(update, Update::Finished(_)) {
                self.job.take();
                // SAFETY: this window registered WORK.
                unsafe {
                    KillTimer(self.hwnd, WORK);
                }
            }
            self.dispatch(Event::Worker(update));
        }
    }
    fn dispatch(&self, event: Event) {
        let old = self.state.get();
        let mut state = old;
        let effect = machine::step(&mut state, event);
        self.state.set(state);
        // SAFETY: called only by the owning UI thread; synchronous Win32 callbacks see
        // the new state, including during nested modal loops.
        unsafe {
            match effect {
                Effect::None => (),
                Effect::Render if matches!((old, state), (State::Notice(_), State::Notice(_))) => {
                    EnableWindow(self.child(NEXT), (state == State::Notice(Consent::Accepted)) as i32);
                }
                Effect::Render if matches!(old, State::Preparing(_)) && matches!(state, State::Preparing(_)) => {
                    InvalidateRect(self.hwnd, null(), 0);
                }
                Effect::Render => self.show(),
                Effect::Start => {
                    self.show();
                    self.start();
                }
                Effect::AskCancel => {
                    let yes = self.message("要取消安装吗？已解压的临时文件将被清理。", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES;
                    self.dispatch(Event::Confirm(yes));
                }
                Effect::AskClose => {
                    let yes = self.message(
                        "Koda 正在运行。请先保存工作。\n\n是否请求关闭 Koda 并继续安装？",
                        MB_YESNO | MB_ICONINFORMATION | MB_DEFBUTTON2,
                    ) == IDYES;
                    self.dispatch(Event::Confirm(yes));
                }
                Effect::Send(permit) => {
                    if let Some(job) = self.job.borrow().as_ref() {
                        job.tx.send(permit).ok();
                    }
                    self.show();
                }
                Effect::Error(e) => {
                    self.show();
                    self.message(&e, MB_OK | MB_ICONERROR);
                }
                Effect::Launch => {
                    self.show();
                    self.dispatch(Event::Started(install::launch(&self.root(), &self.args) == 0));
                }
                Effect::LaunchError => {
                    self.show();
                    self.message("安装已完成，但未能启动 Koda。请重试，或取消勾选后从开始菜单启动。", MB_OK | MB_ICONWARNING);
                }
                Effect::Exit(code) => PostQuitMessage(code),
            }
        }
    }
    fn command(&self, id: i32, notification: u32) {
        if id == PATH && notification == EN_CHANGE && self.state.get() == State::Location {
            // SAFETY: debounce edit notifications; validation is repeated by the worker.
            unsafe {
                EnableWindow(self.child(NEXT), 0);
                SetTimer(self.hwnd, CHECK, 180, None);
            }
            return;
        }
        if notification != BN_CLICKED {
            return;
        }
        match id {
            ACCEPT => self.dispatch(Event::Accept(self.checked(ACCEPT))),
            FULL => {
                self.message(NOTICE, MB_OK);
            }
            BROWSE if self.state.get() == State::Location => window::browse(self),
            BACK => self.dispatch(Event::Back),
            CANCEL | IDCANCEL => self.dispatch(Event::Cancel),
            NEXT | IDOK => match self.state.get() {
                State::Done => self.dispatch(Event::Launch(self.checked(LAUNCH))),
                State::Location if !self.check_location() => (),
                _ => self.dispatch(Event::Next),
            },
            _ => (),
        }
    }
}
