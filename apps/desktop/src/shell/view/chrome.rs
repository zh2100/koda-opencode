//! Window controls for the Inbox (`titlebar.tsx`, `shell.tsx`). Wide Windows windows use a
//! 44pt caption row; macOS places its traffic lights in the sidebar header. Narrow windows
//! keep a row for the Inbox drawer trigger on every platform.
//!
//! Linux takes Windows' row where the window has no frame but Rune's (a Wayland compositor that
//! draws none, GNOME's: `Cx::chrome_insets` then has a height): the window's controls sit in the
//! row, in place of a second bar above it. Desktop itself keeps the system's frame on Linux, so
//! this row is ours alone (#1146). Under X11 and compositors that draw the frame, Linux is as
//! before.

use std::cell::Cell;

use rune::{ChromeInsets, Color, Titlebar};

/// The titlebar the window declares at launch (`App::titlebar`): Desktop's 44pt on Windows
/// (`defaults.ts`'s `titlebarHeight`) and on Linux, where it is the row Rune's own frame puts the
/// window's controls in and nothing under a native frame; the session header's 48pt line on macOS.
pub(crate) const TITLEBAR_H: f32 = if cfg!(any(target_os = "windows", target_os = "linux")) { 44.0 } else { 48.0 };

/// Windows keeps a titlebar row of its own above the sidebar and panels in every layout.
const WINDOWS: bool = cfg!(target_os = "windows");

/// Narrow titlebar off Windows (`titlebarHeight`): 36pt, its 28pt controls 8pt down.
const TOP_ROW_H: f32 = 36.0;
const TOP_ROW_PAD: f32 = 8.0;

/// The shell's inset above the sidebar and panels (`--shell-top-inset`).
const TOP_INSET: f32 = 8.0;
/// Below a Windows row, Desktop keeps only the panels' outline clear.
const TOP_INSET_UNDER_ROW: f32 = 1.0;

/// The window's chrome as this frame's view sees it: plain data read once per frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowChrome {
    /// Where the traffic lights end, from the window's leading edge; 0 without them (full
    /// screen, Windows, Linux). Under Rune's own frame on a desktop that puts the window's
    /// buttons at the left, where they end.
    pub lights_end: f32,
    /// The titlebar row's height; 0 where the shell has none.
    pub row_h: f32,
    /// Points above the row's controls: 8 in a 36pt row, 0 in Windows' 44pt one.
    pub row_pad: f32,
    /// What the caption buttons take of the row's trailing end; 0 without them (full screen,
    /// macOS, Linux under a native frame).
    pub caption_w: f32,
    /// One device pixel in shell points, as Chromium draws a 1px CSS rule at this scale and zoom.
    pub hairline: f32,
    /// The window is below Desktop's 768 px breakpoint (`narrow`).
    pub narrow: bool,
    /// A narrow window keeps its titlebar row along its foot (Settings › Bottom navigation).
    pub bottom: bool,
    /// The window's own controls sit in a titlebar row every layout keeps: Windows, and Linux
    /// where the window's frame is Rune's.
    pub caption_row: bool,
}

thread_local! {
    static CHROME: Cell<WindowChrome> = const {
        Cell::new(WindowChrome { lights_end: 0.0, row_h: 0.0, row_pad: 0.0, caption_w: 0.0, hairline: 1.0, narrow: false, bottom: false, caption_row: WINDOWS })
    };
}

/// The titlebar's height in window points at the app's `zoom`, for `Cx::titlebar_height`.
/// Desktop's 44 grows with a zoom in and holds zoomed out, as its caption buttons do
/// (`titleBarOverlay`).
pub(crate) fn titlebar_height(zoom: f32) -> f32 {
    TITLEBAR_H * zoom.max(1.0)
}

/// The narrow drawer trigger and the wide Inbox header use different traffic-light insets
/// (packages/app/src/shell/titlebar/titlebar.tsx, macVerticalTrafficLights).
pub(crate) fn mac_titlebar(narrow: bool, zoom: f32, bottom: bool) -> Titlebar {
    match narrow {
        true if bottom => Titlebar::new((TOP_ROW_H * zoom).round()).traffic_lights(14.0, 14.0),
        true => Titlebar::new((TOP_ROW_H * zoom).round()).traffic_lights(14.0, (22.0 * zoom - 7.0).round()),
        false => Titlebar::new(TITLEBAR_H).traffic_lights((27.0 * zoom - 7.0).round(), (32.0 * zoom - 7.0).round()),
    }
}

/// The titlebar macOS declares for the dedicated popped-out Settings window (`shell.tsx`,
/// `opencode#67759`): 42 pt band with traffic lights at `(14, 14)`.
pub(crate) fn settings_mac_titlebar() -> Titlebar {
    Titlebar::new(42.0).traffic_lights(14.0, 14.0)
}

/// Set the initial Inbox header insets at the saved zoom before the first frame.
#[cfg(target_os = "macos")]
pub(crate) fn saved_mac_titlebar() -> Titlebar {
    let zoom = crate::tabs::load_zoom().or_else(|| crate::arg("--zoom").and_then(|z| z.parse::<f32>().ok())).unwrap_or(1.0);
    mac_titlebar(false, zoom.clamp(crate::shortcuts::ZOOM_MIN, crate::shortcuts::ZOOM_MAX), false)
}

/// Notes the window's chrome for this frame's view (`view::app`), drawn at the app's `zoom`.
/// The insets and `scale` are the view's (`Cx::chrome_insets`, `Cx::env`), at the zoom. On Windows the row
/// is the titlebar's height (`titlebar_height`), so it lines up with the caption buttons at
/// every zoom: 44pt zoomed out (`44 / min(zoom, 1)` in the shell, as Desktop's), and 44 shell
/// points zoomed in.
/// `notch`: the browser reports a top safe area (a phone's status bar or camera housing).
pub(crate) fn set_chrome(insets: ChromeInsets, zoom: f32, scale: f32, narrow: bool, bottom: bool, notch: bool) {
    // Rune's own frame on Linux reports the titlebar's height, as Windows' does; a native frame
    // reports none.
    let caption_row = WINDOWS || (cfg!(target_os = "linux") && insets.height > 0.0);
    let (row_h, row_pad) = match () {
        // Full screen hides the caption buttons, not the row.
        _ if caption_row => (titlebar_height(zoom) / zoom, 0.0),
        // A narrow page's top row keeps 16 under a top safe area, 8 without one (`titlebar.tsx`'s
        // `mobileTopClearance`: `max(8px, min(16px, env(safe-area-inset-top) * 1000))`).
        _ if narrow && !bottom && notch => (TOP_ROW_H + 8.0, TOP_ROW_PAD + 8.0),
        _ if narrow => (TOP_ROW_H, TOP_ROW_PAD),
        _ => (0.0, 0.0),
    };
    let hairline = scale.floor().max(1.0) / scale;
    // Linux's controls are in the row, so it stays at the window's top: along the foot they
    // would sit over the panels with nothing to move the window by.
    let bottom = narrow && bottom && (WINDOWS || !caption_row);
    let chrome = WindowChrome { lights_end: insets.leading, row_h, row_pad, caption_w: insets.trailing, hairline, narrow, bottom, caption_row };
    CHROME.with(|c| c.set(chrome));
}

impl std::hash::Hash for WindowChrome {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        [
            self.lights_end.to_bits(),
            self.row_h.to_bits(),
            self.row_pad.to_bits(),
            self.caption_w.to_bits(),
            self.hairline.to_bits(),
        ]
        .hash(state);
        [self.narrow, self.bottom, self.caption_row].hash(state);
    }
}

/// The window's chrome for the view being built.
pub(crate) fn chrome() -> WindowChrome {
    CHROME.with(Cell::get)
}

impl WindowChrome {
    /// Where the sidebar and panels start: under the titlebar row, or the shell's inset.
    pub fn top(&self) -> f32 {
        match () {
            // A titlebar along the foot leaves the panels' top edge to the window's (`shell.tsx:221`).
            _ if self.bottom => 0.0,
            _ if self.row_h > 0.0 && self.row_pad == 0.0 => self.row_h + TOP_INSET_UNDER_ROW,
            _ => self.row_h + TOP_INSET,
        }
    }

    /// Where the main area starts (`<main>`, `shell.tsx`): right under the titlebar row, above
    /// the inset the panels keep in it. A plugin's server cover fills it from there.
    pub fn main_top(&self) -> f32 {
        if self.bottom { 0.0 } else { self.row_h }
    }

    /// Room the shell keeps along its foot for a titlebar there.
    pub fn foot(&self) -> f32 {
        if self.bottom { self.row_h } else { 0.0 }
    }

    /// Whether the sidebar opens with its own header line (traffic lights, the toggle's slot).
    pub fn sidebar_header(&self) -> bool {
        self.row_h == 0.0
    }

    /// The room a header at the panel's top-left keeps for the collapsed sidebar toggle,
    /// counted from the shell inset plus the header's padding (18): past the traffic lights and
    /// their 10pt gap (`macTrafficLightsGap`), or just the toggle and its gap (32). None while
    /// the toggle stays in the titlebar row.
    pub fn collapsed_slot(&self) -> f32 {
        if !self.sidebar_header() {
            return 0.0;
        }
        if self.lights_end > 0.0 { self.lights_end + 10.0 - 18.0 + 32.0 } else { 32.0 }
    }

    /// What a header's `toggle-space` takes: the collapsed slot less the toggle's 4pt gap
    /// while the sidebar is closed.
    pub fn toggle_space(&self, sidebar_open: bool) -> f32 {
        let slot = self.collapsed_slot();
        if sidebar_open || slot == 0.0 { 0.0 } else { slot - 4.0 }
    }

    /// The header line's sidebar toggle's resting spot, top-left in window points, with the
    /// sidebar open `w` wide or closed.
    pub fn toggle_at(&self, open: bool, w: f32) -> (f32, f32) {
        let x = if open { w - super::INSET_END - 28.0 } else { 18.0 + self.collapsed_slot() - 4.0 - 28.0 };
        (x, 18.0)
    }
}

/// The caption buttons' symbols: white over a dark titlebar, black over a light one, as
/// Electron's `symbolColor` follows Desktop's tone. It's judged from the theme's own
/// background, so every theme reads in both modes: whichever of the two contrasts more
/// (relative luminance 0.179 is where they tie).
pub(crate) fn caption_color(bg: Color) -> Color {
    if bg.luminance() < 0.179 { Color::WHITE } else { Color::BLACK }
}
