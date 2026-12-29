//! Shared actions for Desktop's native menu entries. The titlebar's former drawn app menu was
//! replaced by the Koda brand mark; the action types remain here for the native menu bar.

use std::sync::OnceLock;

use rune::{Key, KeyEvent, Mods, SurfaceFit, Tx};

use crate::App;

/// What an item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    NewSession,
    Settings,
    NewWindow,
    CloseTab,
    CloseWindow,
    /// macOS's File › Close All, Close Window's Option alternate.
    CloseAll,
    /// An Edit item: the key it sends to the focused field.
    Edit(EditKey),
    ToggleSidebar,
    ToggleTerminal,
    Reload,
    DevTools,
    ActualSize,
    ZoomIn,
    ZoomOut,
    FullScreen,
    Back,
    Forward,
    PreviousSession,
    NextSession,
    Minimize,
    Maximize,
    ExportLogs,
    Open(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKey {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

static BRAND_PIXELS: OnceLock<rune::Pixels> = OnceLock::new();

/// The Koda brand mark in the former app-menu slot. It is deliberately inert so this area no
/// longer opens a drawn menu or consumes menu interaction.
pub fn brand() -> rune::El {
    rune::row()
        .key("app-brand-slot")
        .size(36.0, 28.0)
        .center()
        .child(rune::el().key("app-brand").size(24.0, 24.0).pixels_fit(brand_pixels(), SurfaceFit::Fit))
}

pub(crate) fn brand_pixels() -> &'static rune::Pixels {
    BRAND_PIXELS.get_or_init(|| {
        let image = image::load_from_memory(include_bytes!("../../../assets/icon/koda-brand-icon.png"))
            .expect("embedded Koda brand icon must decode")
            .to_rgba8();
        rune::Pixels::from_rgba(image.width(), image.height(), image.into_raw())
    })
}

pub(crate) fn run(s: &mut App, act: Act, tx: &mut Tx) {
    // An item that acts in the window brings back the last window Close Window hid.
    let revealed = !matches!(act, Act::CloseWindow | Act::CloseAll | Act::Open(_) | Act::ExportLogs) && s.reveal();
    match act {
        Act::NewSession => s.new_session(tx),
        Act::Settings => {
            tx.instant();
            s.open_settings();
        }
        Act::NewWindow => {
            // A hidden last window came back instead.
            if !revealed {
                crate::windows::new_window(s);
            }
        }
        Act::CloseTab if s.window.is_settings() => s.close_tab_key(tx),
        Act::CloseTab => {
            crate::panels::keys::close_panel_tab(s, tx);
        }
        Act::CloseWindow => s.close_window(tx),
        Act::CloseAll => s.close_all_windows(tx),
        Act::Edit(key) => {
            // Back to the field focused as the menu opened, then the key (`windows-menu.tsx:69`).
            if let Some(field) = s.popup.remembered().map(str::to_owned) {
                tx.focus(field, false);
            }
            tx.send_key(edit_key(key));
        }
        Act::ToggleSidebar => {
            s.toggle_sidebar(tx);
        }
        Act::ToggleTerminal => s.toggle_terminal(tx),
        Act::Reload => {
            s.resync_shared();
            s.resync_view();
        }
        Act::DevTools => {
            tx.instant();
            s.diag.knobs.toggle();
        }
        Act::ActualSize => s.zoom_by(0, tx),
        Act::ZoomIn => s.zoom_by(1, tx),
        Act::ZoomOut => s.zoom_by(-1, tx),
        Act::FullScreen => tx.toggle_full_screen(),
        Act::Back => {
            s.navigate(false, tx);
        }
        Act::Forward => {
            s.navigate(true, tx);
        }
        Act::PreviousSession => s.select_adjacent(-1, tx),
        Act::NextSession => s.select_adjacent(1, tx),
        Act::Minimize => tx.minimize(),
        Act::Maximize => tx.toggle_maximized(),
        Act::ExportLogs => s.export_logs(),
        Act::Open(url) => {
            crate::open_in::open_external(tx, url);
        }
    }
}

/// The key an Edit item sends, as Electron's `webContents` edit commands act on the focused
/// field: Rune's text fields take the primary modifier's letters, and Delete.
fn edit_key(key: EditKey) -> KeyEvent {
    let primary = Mods { cmd: true, ctrl: !cfg!(target_os = "macos"), ..Mods::default() };
    let (key, mods) = match key {
        EditKey::Undo => (Key::Command('z'), primary),
        EditKey::Redo => (Key::Command('z'), Mods { shift: true, ..primary }),
        EditKey::Cut => (Key::Command('x'), primary),
        EditKey::Copy => (Key::Command('c'), primary),
        EditKey::Paste => (Key::Command('v'), primary),
        EditKey::Delete => (Key::Delete, Mods::default()),
        EditKey::SelectAll => (Key::Command('a'), primary),
    };
    KeyEvent { key, mods }
}
