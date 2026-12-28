use super::{BODY, NOTICE, Ui, paint};
use windows::Win32::{Foundation::COLORREF, UI::Controls::RichEdit::*};
use windows_sys::Win32::{
    Graphics::Gdi::{COLOR_WINDOWTEXT, GetSysColor},
    UI::{Controls::EM_SETSEL, WindowsAndMessaging::SendMessageW},
};

pub fn body() -> String {
    let text = NOTICE.replace("\r\n", "\n");
    text[text.find("1. 安装范围").unwrap_or_default()..].trim_end().to_owned()
}

pub fn format(ui: &Ui) {
    let control = ui.child(BODY);
    let hc = ui.hc.get();
    // SAFETY: all format structures and the control live through these synchronous calls.
    // RichEdit uses one UTF-16 code unit for a paragraph break, even on Windows.
    unsafe {
        let color = |c| COLORREF(if hc { GetSysColor(COLOR_WINDOWTEXT) } else { paint::rgb(c) });
        let body = CHARFORMATW {
            cbSize: size_of::<CHARFORMATW>() as u32,
            dwMask: CFM_COLOR | CFM_BOLD | CFM_SIZE,
            crTextColor: color(paint::MUTED),
            yHeight: 210,
            ..Default::default()
        };
        let heading = CHARFORMATW { dwEffects: CFE_BOLD, crTextColor: color(paint::TEXT), yHeight: 225, ..body };
        let para = PARAFORMAT2 {
            Base: PARAFORMAT { cbSize: size_of::<PARAFORMAT2>() as u32, dwMask: PFM_LINESPACING, ..Default::default() },
            bLineSpacingRule: 4,
            dyLineSpacing: 330,
            ..Default::default()
        };
        SendMessageW(control, EM_SETBKGNDCOLOR, hc as usize, paint::rgb(paint::PANEL) as isize);
        SendMessageW(control, EM_SETSEL, 0, -1);
        SendMessageW(control, EM_SETCHARFORMAT, SCF_ALL as usize, (&raw const body) as isize);
        SendMessageW(control, EM_SETPARAFORMAT, 0, (&raw const para) as isize);
        let mut start = 0;
        for line in self::body().lines() {
            let end = start + line.encode_utf16().count();
            if line.as_bytes().get(1) == Some(&b'.') {
                SendMessageW(control, EM_SETSEL, start, end as isize);
                SendMessageW(control, EM_SETCHARFORMAT, SCF_SELECTION as usize, (&raw const heading) as isize);
            }
            start = end + 1;
        }
        SendMessageW(control, EM_SETSEL, 0, 0);
        SendMessageW(control, windows_sys::Win32::UI::Controls::EM_SCROLLCARET, 0, 0);
    }
}
