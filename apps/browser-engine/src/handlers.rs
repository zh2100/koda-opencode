//! CEF display, load, DevTools observer, and Mach `IOSurface` frame sender.

mod request;
pub use request::{TabExtPolicy, TabRequestHandler};
mod input;
pub use input::*;

use crate::output::{Output, Paint};
#[cfg(target_os = "macos")]
use std::ffi::{CString, c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cef::rc::Rc as _;
use cef::{
    AcceleratedPaintInfo, AuthCallback, Browser, Callback, CefString, CefStringList, CursorInfo, CursorType,
    DisplayHandler, Errorcode, Frame, ImplAuthCallback, ImplBrowser, ImplBrowserHost, ImplDisplayHandler, ImplFrame,
    ImplLoadHandler, ImplRenderHandler, ImplRequest, ImplRequestHandler, ImplResourceRequestHandler,
    ImplSelectClientCertificateCallback, LoadHandler, PaintElementType, Rect, RenderHandler, Request, RequestHandler,
    ResourceRequestHandler, Response, ReturnValue, ScreenInfo, SelectClientCertificateCallback, TerminationStatus,
    TransitionType, WindowOpenDisposition, WrapDisplayHandler, WrapLoadHandler, WrapRenderHandler, WrapRequestHandler,
    WrapResourceRequestHandler, X509Certificate, sys, wrap_display_handler, wrap_load_handler, wrap_render_handler,
    wrap_request_handler, wrap_resource_request_handler,
};

use crate::wire::{CursorKind, EngineMsg, MOD_ALT, MOD_CMD, MOD_CTRL, MOD_SHIFT, TabSnapshot};

#[cfg(target_os = "macos")]
mod mach_tx {
    use super::*;

    type MachPort = u32;
    type KernReturn = i32;

    const MACH_MSGH_BITS_COMPLEX: u32 = 0x8000_0000;
    const MACH_MSG_TYPE_MOVE_SEND: u8 = 17;
    const MACH_MSG_TYPE_COPY_SEND: u32 = 19;
    const MACH_MSG_PORT_DESCRIPTOR: u8 = 0;
    const MACH_SEND_MSG: i32 = 0x0000_0001;
    const TASK_BOOTSTRAP_PORT: i32 = 4;

    unsafe extern "C" {
        fn mach_task_self() -> MachPort;
        fn task_get_special_port(task: MachPort, which: i32, port: *mut MachPort) -> KernReturn;
        fn mach_port_deallocate(task: MachPort, name: MachPort) -> KernReturn;
        fn bootstrap_look_up(bp: MachPort, service_name: *const c_char, sp: *mut MachPort) -> KernReturn;
        fn mach_msg(
            msg: *mut MachMsgHeader,
            option: i32,
            send_size: u32,
            rcv_size: u32,
            rcv_name: MachPort,
            timeout: u32,
            notify: MachPort,
        ) -> KernReturn;
    }

    #[link(name = "IOSurface", kind = "framework")]
    unsafe extern "C" {
        fn IOSurfaceCreateMachPort(buffer: *const c_void) -> MachPort;
    }

    #[repr(C)]
    #[derive(Copy, Clone, Default)]
    struct MachMsgHeader {
        msgh_bits: u32,
        msgh_size: u32,
        msgh_remote_port: MachPort,
        msgh_local_port: MachPort,
        msgh_voucher_port: MachPort,
        msgh_id: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone, Default)]
    struct MachMsgBody {
        msgh_descriptor_count: u32,
    }

    #[repr(C)]
    #[derive(Copy, Clone, Default)]
    struct MachMsgPortDescriptor {
        name: MachPort,
        pad1: u32,
        pad2: u16,
        disposition: u8,
        type_: u8,
    }

    #[repr(C)]
    #[derive(Copy, Clone, Default)]
    struct FrameSendMsg {
        header: MachMsgHeader,
        body: MachMsgBody,
        port_desc: MachMsgPortDescriptor,
        tab_id: u64,
        frame_id: u64,
        width: u32,
        height: u32,
    }

    pub fn lookup(name: &str) -> u32 {
        let Ok(c_name) = CString::new(name) else { return 0 };
        let mut bp: MachPort = 0;
        if unsafe { task_get_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, &mut bp) } != 0 {
            return 0;
        }
        let mut port: MachPort = 0;
        if unsafe { bootstrap_look_up(bp, c_name.as_ptr(), &mut port) } == 0 { port } else { 0 }
    }

    pub unsafe fn send_surface(
        remote_port: u32,
        tab_id: u64,
        frame_id: u64,
        width: u32,
        height: u32,
        raw: *const c_void,
    ) -> bool {
        if remote_port == 0 || raw.is_null() {
            return false;
        }
        let surface_port = unsafe { IOSurfaceCreateMachPort(raw) };
        if surface_port == 0 {
            return false;
        }
        let mut msg = FrameSendMsg {
            header: MachMsgHeader {
                msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
                msgh_size: std::mem::size_of::<FrameSendMsg>() as u32,
                msgh_remote_port: remote_port,
                msgh_local_port: 0,
                msgh_voucher_port: 0,
                msgh_id: 0x4345_4632,
            },
            body: MachMsgBody { msgh_descriptor_count: 1 },
            port_desc: MachMsgPortDescriptor {
                name: surface_port,
                pad1: 0,
                pad2: 0,
                disposition: MACH_MSG_TYPE_MOVE_SEND,
                type_: MACH_MSG_PORT_DESCRIPTOR,
            },
            tab_id,
            frame_id,
            width,
            height,
        };
        let kr = unsafe { mach_msg(&mut msg.header, MACH_SEND_MSG, msg.header.msgh_size, 0, 0, 0, 0) };
        if kr != 0 {
            unsafe {
                let _ = mach_port_deallocate(mach_task_self(), surface_port);
            }
            false
        } else {
            true
        }
    }
}

#[cfg(target_os = "macos")]
pub use mach_tx::lookup as lookup_mach_port;

/// Windows: the tab's D3D11 frame ring; None when the engine has no D3D11 device (CPU frames).
#[cfg(windows)]
pub type FrameRing = Option<Arc<Mutex<crate::d3d_frames::TabFrames>>>;
/// Linux: the tab's dmabufs; None when frames come as BGRA paints.
#[cfg(target_os = "linux")]
pub type FrameRing = Option<Arc<Mutex<crate::dmabuf_frames::TabFrames>>>;
/// macOS: fallback repaint tracker for skipped transient resize `IOSurface`s.
#[cfg(target_os = "macos")]
pub type FrameRing = Arc<Mutex<crate::frame_crop::RepaintNeed>>;

/// Linux: where a tab reports frames that can't come the way they do.
#[cfg(target_os = "linux")]
pub type Failures = std::sync::mpsc::Sender<crate::Event>;
#[cfg(not(target_os = "linux"))]
pub type Failures = ();

/// The native cursor CEF hands `OnCursorChange` (unused: the app draws its own cursor).
#[cfg(windows)]
type NativeCursor = sys::HCURSOR;
#[cfg(target_os = "linux")]
type NativeCursor = sys::cef_cursor_handle_t;
#[cfg(target_os = "macos")]
type NativeCursor = *mut u8;

#[derive(Clone, Debug)]
pub struct ViewRectState {
    pub width_pt: f32,
    pub height_pt: f32,
    pub scale: f32,
}

wrap_render_handler! {
    pub struct TabRenderHandler {
        tab_id: u64,
        view_state: Arc<Mutex<ViewRectState>>,
        mach_port: Arc<AtomicU32>,
        out_tx: Output,
        frame_seq: Arc<AtomicU64>,
        awake: Arc<AtomicBool>,
        frames: FrameRing,
        failures: Failures,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            let Some(rect) = rect else { return };
            let v = self.view_state.lock().unwrap();
            rect.x = 0;
            rect.y = 0;
            rect.width = v.width_pt.round().max(1.0) as i32;
            rect.height = v.height_pt.round().max(1.0) as i32;
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> i32 {
            let Some(info) = info else { return 0 };
            let v = self.view_state.lock().unwrap();
            let r = Rect {
                x: 0,
                y: 0,
                width: v.width_pt.round().max(1.0) as i32,
                height: v.height_pt.round().max(1.0) as i32,
            };
            info.device_scale_factor = v.scale;
            info.depth = 32;
            info.depth_per_component = 8;
            info.is_monochrome = 0;
            info.rect = r.clone();
            info.available_rect = r;
            1
        }

        fn on_accelerated_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            if type_ != PaintElementType::default() || !self.awake.load(Ordering::Acquire) {
                return;
            }
            let Some(info) = info else { return };
            let id = self.frame_seq.fetch_add(1, Ordering::Relaxed) + 1;
            #[cfg(target_os = "macos")]
            {
                let tex_w = info.extra.coded_size.width.max(0) as u32;
                let tex_h = info.extra.coded_size.height.max(0) as u32;
                let kind = crate::frame_crop::classify(info, tex_w, tex_h);
                if crate::frame_crop::trace_enabled() && kind != crate::frame_crop::PaintFrame::Full {
                    eprintln!(
                        "browser-frame tab={} id={} kind={kind:?} coded={}x{} content=({},{},{}x{})",
                        self.tab_id, id, tex_w, tex_h,
                        info.extra.content_rect.x, info.extra.content_rect.y,
                        info.extra.content_rect.width, info.extra.content_rect.height,
                    );
                }
                let present = if kind == crate::frame_crop::PaintFrame::Full {
                    crate::frame_crop::step_repaint(&mut self.frames.lock().unwrap(), crate::frame_crop::RepaintEvent::Delivered);
                    true
                } else {
                    // macOS forwards IOSurfaces zero-copy without a crop pass: skip transient
                    // padded/scaled frames until Chromium reallocates, failing open after retries.
                    crate::frame_crop::step_repaint(
                        &mut self.frames.lock().unwrap(),
                        crate::frame_crop::RepaintEvent::SkippedTransient { now: std::time::Instant::now() },
                    ) == crate::frame_crop::RepaintEffect::PresentFallback
                };
                if present {
                    let port = self.mach_port.load(Ordering::Relaxed);
                    unsafe {
                        let _ = mach_tx::send_surface(
                            port, self.tab_id, id, tex_w, tex_h, info.shared_texture_io_surface,
                        );
                    }
                }
            }
            #[cfg(windows)]
            if let Some(ring) = &self.frames {
                let handle = windows::Win32::Foundation::HANDLE(info.shared_texture_handle);
                let copied = ring.lock().unwrap().copy(handle, info, id);
                if let Some(f) = copied {
                    let _ = self.out_tx.send(EngineMsg::SharedFrame {
                        tab_id: self.tab_id,
                        frame_id: id,
                        width: f.width,
                        height: f.height,
                        texture: f.texture,
                        release_fence: f.release_fence,
                    });
                }
            }
            #[cfg(target_os = "linux")]
            if let Some(ring) = &self.frames {
                let effects = ring.lock().unwrap().paint(info, id);
                let host = _browser.and_then(|b| cef::ImplBrowser::host(b));
                let failures = self.failures.clone();
                crate::dmabuf_frames::run(effects, self.tab_id, &self.out_tx, host.as_ref(), &move |f| {
                    let _ = failures.send(crate::Event::FramesFailed(f));
                });
            }
            #[cfg(not(target_os = "linux"))]
            let _ = &self.failures;
            #[cfg(target_os = "linux")]
            let _ = &self.mach_port;
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty: Option<&[Rect]>,
            buffer: *const u8,
            width: i32,
            height: i32,
        ) {
            if type_ != PaintElementType::default()
                || !self.awake.load(Ordering::Acquire)
                || buffer.is_null()
                || width <= 0
                || height <= 0
            {
                return;
            }
            let id = self.frame_seq.fetch_add(1, Ordering::Relaxed) + 1;
            let len = (width as usize) * (height as usize) * 4;
            let slice = unsafe { std::slice::from_raw_parts(buffer, len) };
            // OnPaint owns the full buffer only for this call. A replacement must contain all
            // pixels: the app may never have seen the paints preceding this dirty rectangle.
            self.out_tx.paint(self.tab_id, Paint {
                frame_id: id,
                width: width as u32,
                height: height as u32,
                bgra: slice.to_vec(),
            });
        }
    }
}

fn emit_web_nav(
    events: &std::sync::mpsc::Sender<crate::Event>,
    tab_id: u64,
    frame: Option<&Frame>,
    url: String,
    kind: crate::extensions::web_nav::WebNavKind,
) {
    let Some(f) = frame else { return };
    let is_main = f.is_main() == 1;
    let cef_frame_id = CefString::from(&f.identifier()).to_string();
    let parent_cef_id = (!is_main).then(|| f.parent().map(|p| CefString::from(&p.identifier()).to_string())).flatten();
    let _ = events.send(crate::Event::WebNav(crate::extensions::web_nav::WebNavSignal {
        tab_id,
        cef_frame_id,
        parent_cef_id,
        is_main,
        url,
        kind,
    }));
}

wrap_display_handler! {
    pub struct TabDisplayHandler {
        tab_id: u64,
        preview: Option<Arc<crate::preview::PreviewGrant>>,
        snap: Arc<Mutex<TabSnapshot>>,
        prompts: Arc<crate::prompts::TabPrompts>,
        media_gate: Arc<crate::media_gate::TabMediaGate>,
        permissions: Arc<crate::permissions::PermissionTracker>,
        context_scope_id: Option<String>,
        favicon: Arc<crate::favicon::TabFavicon>,
        out_tx: Output,
        events: std::sync::mpsc::Sender<crate::Event>,
    }

    impl DisplayHandler {
        fn on_address_change(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if let Some(f) = frame.as_deref()
                && f.is_main() != 1
            {
                if let Some(u) = url {
                    emit_web_nav(&self.events, self.tab_id, Some(f), u.to_string(), crate::extensions::web_nav::WebNavKind::AddressChanged);
                }
                return;
            }
            if let Some(url) = url {
                let raw = url.to_string();
                let url = self.preview.as_ref().map_or(raw.clone(), |g| g.sanitize_reported_url(&raw));
                // Guard 2 (commit-side eviction): run BEFORE locking `self.snap` so `stop_load()` /
                // `load_url("about:blank")` can never re-enter `on_loading_state_change` under lock,
                // and `snap.url` never reports the refused granted URL.
                if self.context_scope_id.is_none()
                    && self.preview.is_none()
                    && self.prompts.agent_driven.load(Ordering::Acquire)
                    && self.permissions.has_inherited_default_grant(&url)
                {
                    if let Some(b) = browser.as_deref() {
                        b.stop_load();
                        if let Some(f) = b.main_frame() {
                            f.load_url(Some(&CefString::from("about:blank")));
                        }
                    }
                    let _ = self.out_tx.send(EngineMsg::ControlledPermissionRefused {
                        tab_id: self.tab_id,
                        url: Some(url),
                    });
                    return;
                }
                let mut s = self.snap.lock().unwrap();
                // Chromium's error page commits the failed address; another address is another document.
                if s.url != url {
                    let old_origin = crate::prompts::origin_of(&s.url);
                    let new_origin = crate::prompts::origin_of(&url);
                    let origin_changed = old_origin != new_origin;
                    s.load_error = None;
                    self.favicon.on_navigation(&mut s, origin_changed);
                    self.prompts.clear_auth_on_nav(self.tab_id, &self.out_tx);
                    if origin_changed {
                        self.prompts.clear_permissions_on_origin_change(
                            self.tab_id,
                            new_origin.as_deref(),
                            &self.out_tx,
                        );
                        self.permissions.on_origin_changed(
                            self.context_scope_id.as_deref(),
                            self.tab_id,
                            new_origin.as_deref(),
                        );
                    }
                    if self.context_scope_id.is_some()
                        && let Some(orig) = new_origin.as_deref()
                        && let Some(ctx) = browser.as_ref().and_then(|b| b.host()).and_then(|h| h.request_context())
                    {
                        crate::permissions::block_device_permission_guards_for_origin(&ctx, orig);
                    }
                }
                self.prompts.set_pending_top_url(None);
                s.url = url.clone();
                let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
                let _ = self.events.send(crate::Event::TabMeta {
                    tab_id: self.tab_id,
                    url: Some(url.clone()),
                    title: None,
                    loading: None,
                    audible: None,
                });
                emit_web_nav(&self.events, self.tab_id, frame.as_deref(), url, crate::extensions::web_nav::WebNavKind::AddressChanged);
            }
        }

        fn on_favicon_urlchange(
            &self,
            browser: Option<&mut Browser>,
            icon_urls: Option<&mut CefStringList>,
        ) {
            let (Some(browser), Some(list)) = (browser, icon_urls) else { return };
            let candidates = crate::menu::read_cef_string_list(list);
            self.favicon.fetch_candidates(
                browser,
                candidates,
                self.preview.as_ref(),
                self.snap.clone(),
                self.out_tx.clone(),
            );
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(title) = title {
                let mut s = self.snap.lock().unwrap();
                // Chromium's error page names itself by host alone; the failed page keeps its address's name.
                if s.load_error.as_deref().is_some_and(|e| e != "page_crashed") {
                    return;
                }
                let raw = title.to_string();
                // Never leak the internal `oc-preview://<uuid>` origin when a preview document has no <title>.
                let display = if browser_policy::preview::is_preview_scheme(&raw) {
                    s.url.clone()
                } else {
                    raw
                };
                s.title = display.clone();
                let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
                let _ = self.events.send(crate::Event::TabMeta {
                    tab_id: self.tab_id,
                    url: None,
                    title: Some(display),
                    loading: None,
                    audible: None,
                });
            }
        }

        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: NativeCursor,
            type_: CursorType,
            _custom: Option<&CursorInfo>,
        ) -> i32 {
            use sys::cef_cursor_type_t as C;
            let kind = match *type_.as_ref() {
                C::CT_HAND => CursorKind::Pointer,
                C::CT_IBEAM | C::CT_VERTICALTEXT => CursorKind::Text,
                C::CT_CROSS => CursorKind::Crosshair,
                C::CT_COLUMNRESIZE | C::CT_EASTWESTRESIZE | C::CT_EASTRESIZE | C::CT_WESTRESIZE => {
                    CursorKind::ResizeColumn
                }
                C::CT_ROWRESIZE | C::CT_NORTHSOUTHRESIZE | C::CT_NORTHRESIZE | C::CT_SOUTHRESIZE => {
                    CursorKind::ResizeRow
                }
                C::CT_GRAB => CursorKind::Grab,
                C::CT_GRABBING => CursorKind::Grabbing,
                C::CT_NOTALLOWED => CursorKind::NotAllowed,
                C::CT_MOVE => CursorKind::Move,
                _ => CursorKind::Default,
            };
            let mut s = self.snap.lock().unwrap();
            if s.cursor != kind {
                s.cursor = kind;
                let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
            }
            1
        }

        fn on_media_access_change(
            &self,
            _browser: Option<&mut Browser>,
            has_video_access: ::std::os::raw::c_int,
            has_audio_access: ::std::os::raw::c_int,
        ) {
            let active = has_video_access != 0 || has_audio_access != 0;
            if let Some(audible) = self.media_gate.set_capture(active) {
                let mut s = self.snap.lock().unwrap();
                if s.audible != audible {
                    s.audible = audible;
                    let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
                }
            }
        }
    }
}

wrap_load_handler! {
    pub struct TabLoadHandler {
        tab_id: u64,
        file_roots: Arc<Mutex<Vec<String>>>,
        preview: Option<Arc<crate::preview::PreviewGrant>>,
        snap: Arc<Mutex<TabSnapshot>>,
        prompts: Arc<crate::prompts::TabPrompts>,
        media_gate: Arc<crate::media_gate::TabMediaGate>,
        diagnostics: Arc<crate::diagnostics::TabDiagnostics>,
        deferred_initial: Arc<AtomicBool>,
        out_tx: Output,
        events: std::sync::mpsc::Sender<crate::Event>,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: i32,
            can_go_back: i32,
            can_go_forward: i32,
        ) {
            let loading = is_loading != 0;
            if !loading {
                self.prompts.set_pending_top_url(None);
            }
            let mut s = self.snap.lock().unwrap();
            let waiting_deferred = !loading && self.deferred_initial.load(Ordering::Acquire);
            let effective_loading = loading || waiting_deferred;
            s.loading = effective_loading;
            s.can_go_back = can_go_back != 0;
            s.can_go_forward = can_go_forward != 0;
            let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
            let _ = self.events.send(crate::Event::TabMeta {
                tab_id: self.tab_id,
                url: None,
                title: None,
                loading: Some(effective_loading),
                audible: None,
            });
        }

        fn on_load_start(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _transition_type: TransitionType,
        ) {
            let Some(frame) = frame else { return };
            let url = CefString::from(&frame.url()).to_string();
            emit_web_nav(&self.events, self.tab_id, Some(frame), url.clone(), crate::extensions::web_nav::WebNavKind::Committed);
            if frame.is_main() == 1 {
                self.prompts.clear_all_ext_frame_tracking();
                let (_, was_playback) = self.media_gate.reset_audible();
                let mut s = self.snap.lock().unwrap();
                s.document += 1;
                s.audible = false;
                let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
                if was_playback {
                    let _ = self.events.send(crate::Event::TabMeta {
                        tab_id: self.tab_id,
                        url: None,
                        title: None,
                        loading: None,
                        audible: Some(false),
                    });
                }
            } else if crate::extensions::manifest::is_extension_scheme(&url) {
                let fid = CefString::from(&frame.identifier()).to_string();
                self.prompts.mark_pending_ext_subframe(fid);
            }
        }

        // A document from the network (any HTTP status) replaces a failed or crashed page; Chromium's
        // own error page ends with no status.
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: i32) {
            if let Some(f) = frame.as_deref() {
                let url = CefString::from(&f.url()).to_string();
                emit_web_nav(&self.events, self.tab_id, Some(f), url.clone(), crate::extensions::web_nav::WebNavKind::Completed);
                if f.is_main() != 1 {
                    if crate::extensions::manifest::is_extension_scheme(&url) {
                        let fid = CefString::from(&f.identifier()).to_string();
                        self.prompts.clear_pending_ext_subframe(&fid);
                    }
                    return;
                }
            }
            self.prompts.set_pending_top_url(None);
            if http_status_code <= 0 {
                return;
            }
            let mut s = self.snap.lock().unwrap();
            if s.load_error.take().is_some() {
                let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
            }
        }

        // A main-frame load that failed, as Desktop's did-fail-load: a cancelled one (a newer
        // navigation, a download) keeps the page.
        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            use sys::cef_errorcode_t as E;
            let code = *error_code.as_ref();
            let err_desc = error_text.map(CefString::to_string).unwrap_or_default();
            if code != E::ERR_ABORTED {
                let fail_u = failed_url.map(CefString::to_string).unwrap_or_default();
                emit_web_nav(
                    &self.events,
                    self.tab_id,
                    frame.as_deref(),
                    fail_u,
                    crate::extensions::web_nav::WebNavKind::ErrorOccurred { error: err_desc.clone() },
                );
            }
            if let Some(f) = frame
                && f.is_main() != 1
            {
                if failed_url
                    .map(CefString::to_string)
                    .is_some_and(|u| crate::extensions::manifest::is_extension_scheme(&u))
                {
                    let fid = CefString::from(&f.identifier()).to_string();
                    self.prompts.clear_pending_ext_subframe(&fid);
                }
                return;
            }
            self.prompts.set_pending_top_url(None);
            if code == E::ERR_ABORTED {
                return;
            }
            // Chromium blocks unsafe cross-scheme redirects (`302 -> file://` or `302 -> data:`)
            // and disallowed schemes in the network layer before `on_before_browse`: keep the
            // open page and report the policy refusal, matching Desktop's `will-redirect`.
            // Skip for a preview tab's own canceled `oc-preview://<grant>` URL (e.g. artifact 404).
            let own_preview_fail = self.preview.as_ref().is_some_and(|g| {
                failed_url
                    .map(CefString::to_string)
                    .is_some_and(|u| g.compute_display_url(&u).is_some())
            });
            if !own_preview_fail
                && matches!(code, E::ERR_UNSAFE_REDIRECT | E::ERR_DISALLOWED_URL_SCHEME | E::ERR_UNKNOWN_URL_SCHEME)
            {
                let roots = self.file_roots.lock().unwrap().clone();
                let why = if roots.is_empty() {
                    browser_policy::Refusal::Web
                } else {
                    browser_policy::Refusal::Workspace
                };
                let _ = self.out_tx.send(EngineMsg::Refused {
                    tab_id: self.tab_id,
                    reason: why.code().to_owned(),
                });
                return;
            }
            let mut s = self.snap.lock().unwrap();
            if let Some(raw) = failed_url.map(CefString::to_string).filter(|u| !u.is_empty()) {
                let url = self.preview.as_ref().map_or(raw.clone(), |g| g.sanitize_reported_url(&raw));
                // As Desktop's tab names a failed page: its host and port.
                let rest = url.split_once("://").map_or(url.as_str(), |(_, r)| r);
                s.title = rest.split(['/', '?', '#']).next().unwrap_or(rest).to_owned();
                s.url = url;
            }
            let text = error_text.map(CefString::to_string).unwrap_or_default();
            let err_code = *error_code.as_ref() as i32;
            let url_for_log = s.url.clone();
            let loading_now = s.loading;
            s.load_error = Some(if text.is_empty() { format!("net error {err_code}") } else { text.clone() });
            let _ = self.out_tx.send(EngineMsg::TabUpdate { tab: s.clone() });
            drop(s);
            self.diagnostics.report_load_failed(
                self.tab_id,
                err_code,
                &text,
                &url_for_log,
                loading_now,
                self.prompts.agent_driven.load(std::sync::atomic::Ordering::Relaxed),
                &self.out_tx,
            );
        }
    }
}

pub use crate::cdp_ledger::{CdpPending, PendingClear, TabCdpObserver};
