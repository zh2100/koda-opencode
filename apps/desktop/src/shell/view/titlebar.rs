//! Inbox sidebar toggle and narrow drawer trigger (packages/app/src/shell/titlebar/titlebar.tsx).

use rune_kit::shell::WindowTitlebar;

use super::*;
/// The width Desktop keeps for the traffic lights before the drawer trigger (`macTrafficLightsBaseWidth`).
const LIGHTS_W: f32 = 74.0;

/// The row, where this layout and platform keep one.
pub(super) fn titlebar(s: &App, p: &Pal, cx: &mut Cx<App>) -> Option<El> {
    let chrome = chrome();
    if chrome.row_h == 0.0 {
        return None;
    }
    let insets = cx.chrome_insets();
    let mut bar = WindowTitlebar::from_insets(insets)
        .key("titlebar")
        .height(chrome.row_h)
        .top_padding(chrome.row_pad)
        .leading_padding(leading_pad(chrome.narrow, chrome.caption_row, insets.leading, *s.zoom))
        .fill(p.bg_deep)
        // Right to left the row runs from the caption buttons, which stay on the right
        // (`titlebar.tsx:192`), as the traffic lights stay on the left.
        .direction(ui_direction());
    // Koda's brand mark occupies the former Windows/Linux app-menu slot; a browser has none.
    if !cfg!(any(target_os = "macos", target_arch = "wasm32")) {
        bar = bar.leading(crate::app_menu::brand().motion(GLIDE));
    }
    // A narrow window's row holds one trigger for the tabs' drawer, `px-2` (`titlebar.tsx:755`),
    // and the titlebar items' row 6 after it (`gap-1.5`).
    if chrome.narrow {
        let items = crate::plugin_host::titlebar_items(s, p);
        let mut built = bar.trailing_padding(if items.is_some() { 8.0 } else { 8.0 + 6.0 }).tabs(crate::narrow::tabs::trigger(s, p));
        if let Some(items) = items {
            built = built.trailing(items);
        }
        // Along the foot, its controls sit in the row's top 36, 8 clear of the window's edge.
        if chrome.bottom {
            let row = built.key("titlebar-foot").height(chrome.row_h - 8.0).top_padding(0.0).build(crate::palette::kit(p));
            return Some(col().key("titlebar").w_full().h(chrome.row_h).child(row));
        }
        return Some(built.build(crate::palette::kit(p)));
    }
    Some(bar.leading(toggle_button(s, p, *s.sidebar_open)).build(crate::palette::kit(p)))
}

/// Points before the row's first control: `ps-3.5` on Windows, `ps-[sidebar-inset - 2]` beside
/// the Inbox (so the menu's glyph lines up with the sidebar's icons), past the traffic lights'
/// 74pt and `pl-2.5` on macOS, and `px-2` elsewhere and in full screen. Linux's row under Rune's
/// own frame (`caption_row`) is Windows'.
fn leading_pad(narrow: bool, caption_row: bool, lights: f32, zoom: f32) -> f32 {
    match () {
        _ if caption_row && narrow => 14.0,
        _ if caption_row => INSET_START - 2.0,
        // `WindowTitlebar` already keeps the lights' own width clear; `lights` is in the
        // view's points, the lights' 74 in the window's.
        _ if lights > 0.0 => (LIGHTS_W / zoom - lights).max(0.0) + 10.0,
        _ => 8.0,
    }
}
