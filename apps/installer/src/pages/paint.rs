//! GDI painting in 96-DPI design coordinates. Use real HWNDs for every interaction.
use super::{BACK, CANCEL, FULL, NEXT, State, Ui, wide};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Accessibility::*, Controls::*, WindowsAndMessaging::*},
};

pub const WHITE: u32 = 0xffffff;
pub const TEXT: u32 = 0x151d31;
pub const MUTED: u32 = 0x596477;
pub const PANEL: u32 = 0xf8faff;
const EDGE: u32 = 0xd6dce7;
const FOOT: u32 = 0xf8f9fc;
const BLUE: u32 = 0x4053cf;
pub fn rgb(c: u32) -> u32 {
    c.swap_bytes() >> 8
}

pub fn high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    // SAFETY: hc has the requested layout and size.
    unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0);
    }
    hc.dwFlags & HCF_HIGHCONTRASTON != 0
}

struct Image {
    width: i32,
    height: i32,
    pixels: Vec<u32>,
}
impl Image {
    fn read(bytes: &[u8]) -> Option<Self> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut buf).ok()?;
        let channels = match info.color_type {
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            _ => return None,
        };
        let pixels = buf[..info.buffer_size()]
            .chunks_exact(channels)
            .map(|px| {
                let a = u32::from(*px.get(3).unwrap_or(&255));
                let blend = |i: usize| (u32::from(px[i]) * a + 255 * (255 - a) + 127) / 255;
                (blend(0) << 16) | (blend(1) << 8) | blend(2)
            })
            .collect();
        Some(Self { width: info.width as i32, height: info.height as i32, pixels })
    }
}
pub struct Art {
    header: Option<Image>,
    finish: Option<Image>,
    folder: Option<Image>,
    info: Option<Image>,
    error: Option<Image>,
}
impl Art {
    pub fn load() -> Self {
        Self {
            header: Image::read(include_bytes!("../../assets/header-light-300.png")),
            finish: Image::read(include_bytes!("../../assets/complete-light-300.png")),
            folder: Image::read(include_bytes!("../../assets/folder-light.png")),
            info: Image::read(include_bytes!("../../assets/info-light.png")),
            error: Image::read(include_bytes!("../../assets/error-light.png")),
        }
    }
}

pub fn font(height: i32, bold: bool) -> HFONT {
    // SAFETY: the face string lives through CreateFontW. The caller owns the returned font.
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            0,
            0,
            CLEARTYPE_QUALITY.into(),
            0,
            wide("Microsoft YaHei UI").as_ptr(),
        )
    }
}

struct Canvas {
    dc: HDC,
    scale: f64,
    hc: bool,
}
impl Canvas {
    fn s(&self, v: i32) -> i32 {
        (f64::from(v) * self.scale).round() as i32
    }
    fn rect(&self, [x, y, w, h]: [i32; 4]) -> RECT {
        RECT { left: self.s(x), top: self.s(y), right: self.s(x + w), bottom: self.s(y + h) }
    }
    fn color(&self, c: u32) -> u32 {
        if !self.hc {
            return rgb(c);
        }
        // SAFETY: system palette indexes only.
        unsafe {
            GetSysColor(match c {
                WHITE | PANEL | FOOT | 0xe8ecf3 => COLOR_WINDOW,
                BLUE => COLOR_HOTLIGHT,
                _ => COLOR_WINDOWTEXT,
            })
        }
    }
    fn fill(&self, r: RECT, color: u32) {
        // SAFETY: FillRect borrows the live DC and brush; the stock brush is not owned.
        unsafe {
            SetDCBrushColor(self.dc, self.color(color));
            FillRect(self.dc, &r, GetStockObject(DC_BRUSH));
        }
    }
    fn rounded(&self, rect: RECT, radius: i32, color: u32, border: u32) {
        // SAFETY: stock objects are restored before returning.
        unsafe {
            let brush = SelectObject(self.dc, GetStockObject(DC_BRUSH));
            let pen = SelectObject(self.dc, GetStockObject(DC_PEN));
            SetDCBrushColor(self.dc, self.color(color));
            SetDCPenColor(self.dc, self.color(border));
            RoundRect(self.dc, rect.left, rect.top, rect.right, rect.bottom, self.s(radius * 2), self.s(radius * 2));
            SelectObject(self.dc, pen);
            SelectObject(self.dc, brush);
        }
    }
    fn gradient(&self, r: RECT, radius: i32, colors: &[u32]) {
        let w = r.right - r.left;
        if w <= 0 {
            return;
        }
        if self.hc {
            self.fill(r, TEXT);
            return;
        }
        // SAFETY: clip is copied by GDI; restore the caller's clip on completion.
        unsafe {
            let saved = SaveDC(self.dc);
            let d = self.s(radius * 2).min(w);
            let region = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, d, d);
            ExtSelectClipRgn(self.dc, region, RGN_AND);
            DeleteObject(region);
            for x in 0..w {
                let t = f64::from(x) / f64::from(w) * (colors.len() - 1) as f64;
                let i = t as usize;
                let ch = |shift: u32| {
                    let a = ((colors[i] >> shift) & 255) as f64;
                    let b = ((colors[i + 1] >> shift) & 255) as f64;
                    (a + (b - a) * t.fract()).round() as u32
                };
                self.fill(RECT { left: r.left + x, right: r.left + x + 1, ..r }, (ch(16) << 16) | (ch(8) << 8) | ch(0));
            }
            RestoreDC(self.dc, saved);
        }
    }
    fn text(&self, text: &str, mut r: RECT, size: i32, bold: bool, color: u32, align: u32) {
        let f = font(self.s(size), bold);
        // SAFETY: temporary font and terminated text outlive the draw. Restore before deletion.
        unsafe {
            let old = SelectObject(self.dc, f);
            SetTextColor(self.dc, self.color(color));
            SetBkMode(self.dc, TRANSPARENT as i32);
            DrawTextW(self.dc, wide(text).as_ptr(), -1, &mut r, align | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER | DT_SINGLELINE);
            SelectObject(self.dc, old);
            DeleteObject(f);
        }
    }
    fn image(&self, image: &Option<Image>, bounds: [i32; 4]) {
        let Some(img) = image else { return };
        if self.hc {
            return;
        }
        let r = self.rect(bounds);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: img.width,
                biHeight: -img.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: tightly packed, top-down BGRX buffer matches the header, and stays live.
        unsafe {
            SetStretchBltMode(self.dc, HALFTONE);
            SetBrushOrgEx(self.dc, 0, 0, null_mut());
            StretchDIBits(
                self.dc,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                0,
                0,
                img.width,
                img.height,
                img.pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }
    fn page(&self, ui: &Ui) {
        let art = &ui.art;
        let state = ui.state.get();
        self.fill(self.rect([0, 0, 720, 440]), WHITE);
        self.image(&art.header, [0, 0, 720, 88]);
        self.fill(self.rect([0, 372, 720, 68]), FOOT);
        self.fill(self.rect([0, 372, 720, 1]), EDGE);
        let name = ui.product.name();
        let title = match state {
            State::Notice(_) => {
                self.rounded(self.rect([32, 116, 656, 190]), 9, PANEL, EDGE);
                "软件声明".to_owned()
            }
            State::Location => {
                self.text("安装目录", self.rect([32, 148, 300, 24]), 15, true, TEXT, 0);
                self.rounded(self.rect([32, 183, 552, 42]), 7, WHITE, EDGE);
                self.image(&art.folder, [45, 195, 19, 19]);
                let hint = ui.hint.borrow();
                let (icon, msg, c) = match hint.as_deref() {
                    None => (&art.info, "请选择空文件夹，或在原 Koda 安装目录中更新。", MUTED),
                    Some(e) => (&art.error, e, 0xb42318),
                };
                self.image(icon, [32, 241, 17, 17]);
                self.text(msg, self.rect([56, 236, 630, 26]), 14, false, c, 0);
                "选择安装位置".into()
            }
            State::Done | State::Launching => {
                self.image(&art.finish, [304, 124, 112, 112]);
                self.text(&format!("{name} 已成功安装到你的电脑。"), self.rect([32, 241, 656, 32]), 20, true, TEXT, DT_CENTER);
                self.text(&format!("{name} {}", ui.product.version()), self.rect([32, 274, 656, 24]), 14, false, MUTED, DT_CENTER);
                "安装完成".into()
            }
            State::Failed => {
                self.image(&art.error, [336, 147, 48, 48]);
                self.text("安装未能完成", self.rect([32, 214, 656, 30]), 20, true, TEXT, DT_CENTER);
                self.text("请检查安装位置、文件占用和磁盘空间后重试。", self.rect([32, 254, 656, 28]), 14, false, MUTED, DT_CENTER);
                "安装遇到问题".into()
            }
            _ => {
                let (status, n) = state.status();
                self.text(status, self.rect([32, 182, 535, 30]), 16, true, TEXT, 0);
                self.rounded(self.rect([32, 229, 656, 12]), 6, 0xe8ecf3, 0xe8ecf3);
                if let Some(n) = n {
                    self.text(&format!("{n}%"), self.rect([597, 181, 91, 32]), 20, false, BLUE, DT_RIGHT);
                    self.gradient(self.rect([32, 229, (656 * n / 100) as i32, 12]), 6, &[0x00b8f1, 0x3561ff, 0x7937f1]);
                }
                let hint = match state {
                    State::Committing(_) => "正在写入安装信息，请稍候。",
                    State::Cleaning => "清理完成后安装程序将自动退出。",
                    _ => "文件解压完成后，安装程序将更新应用并创建快捷方式。",
                };
                self.text(hint, self.rect([32, 255, 656, 26]), 14, false, MUTED, 0);
                "正在安装 Koda".into()
            }
        };
        self.text(&title, self.rect([32, 0, 368, 88]), 26, true, TEXT, 0);
    }
}

pub fn page(ui: &Ui) {
    // SAFETY: BeginPaint/EndPaint are paired during WM_PAINT. The backing bitmap
    // belongs to this paint and the destination DC clips all native child controls.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let screen = BeginPaint(ui.hwnd, &mut ps);
        let (w, h) = (ui.px(720), ui.px(440));
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp);
        Canvas { dc, scale: ui.scale.get(), hc: ui.hc.get() }.page(ui);
        BitBlt(screen, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        EndPaint(ui.hwnd, &ps);
    }
}

pub fn button(ui: &Ui, item: &DRAWITEMSTRUCT) {
    let c = Canvas { dc: item.hDC, scale: ui.scale.get(), hc: ui.hc.get() };
    let id = item.CtlID as i32;
    let r = item.rcItem;
    let disabled = item.itemState & ODS_DISABLED != 0;
    let down = item.itemState & ODS_SELECTED != 0;
    let primary = id == NEXT && !disabled;
    let label = super::text(item.hwndItem);
    c.fill(r, if matches!(id, NEXT | BACK | CANCEL) { FOOT } else { WHITE });
    let color = if primary {
        c.gradient(r, 7, if down { &[0x1844c9, 0x3c20b9] } else { &[0x2359e4, 0x5636de] });
        WHITE
    } else if id == FULL {
        BLUE
    } else if disabled {
        c.rounded(r, 7, 0xe8ecf3, 0xe8ecf3);
        0x8590a3
    } else {
        c.rounded(r, 7, if down { PANEL } else { WHITE }, EDGE);
        TEXT
    };
    c.text(&label, r, 14, primary, color, DT_CENTER);
    if item.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS {
        let mut focus = r;
        // SAFETY: item supplies the live DC for this owner-draw notification.
        unsafe {
            InflateRect(&mut focus, -3, -3);
            DrawFocusRect(c.dc, &focus);
        }
    }
}
