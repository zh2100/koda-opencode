//! Close Window and the Settings window shortcut. Inbox sessions have no tab to close.

use rune::Tx;

use super::OPEN;
use crate::App;

/// What Close Window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseWindow {
    Close,
    /// The last window on macOS: it goes from the screen, and the app keeps running.
    Hide,
}

/// ⇧⌘W: the window closes, except the last one on macOS, which hides.
pub fn close_window(other_windows: bool, mac: bool) -> CloseWindow {
    if mac && !other_windows && !rune::quitting() { CloseWindow::Hide } else { CloseWindow::Close }
}

impl App {
    /// Whether another saved app window is open.
    pub(crate) fn other_windows(&self) -> bool {
        let id = &rune::Tracked::untracked(&self.window).id;
        OPEN.with(|o| o.borrow().iter().any(|w| w.id != *id && w.life.saved()))
    }

    /// ⌘W and File › Close Tab.
    pub(crate) fn close_tab_key(&mut self, tx: &mut Tx) {
        // Popped-out Settings window: ⌘W closes the window (`shell.tsx` `settings.window.close`, `opencode#67759`).
        if self.window.is_settings() {
            tx.close_window();
        }
    }

    /// ⇧⌘W and Close Window.
    pub(crate) fn close_window(&mut self, tx: &mut Tx) {
        if self.window.is_settings() {
            tx.close_window();
            return;
        }
        let others = self.other_windows();
        match close_window(others, cfg!(target_os = "macos")) {
            CloseWindow::Close => {
                #[cfg(not(target_arch = "wasm32"))]
                if !cfg!(target_os = "macos") && !others && crate::background_notice::holds_quit(self, tx) {
                    return;
                }
                tx.close_window();
            }
            // A run without the window list (headless) has nothing to hide with.
            CloseWindow::Hide => match self.app_handle() {
                Some(app) => {
                    self.window.hidden = true;
                    self.window.focused = false;
                    if crate::plugin_host::services::app_meta::step_visibility(
                        self,
                        crate::plugin_host::services::app_meta::VisibilityEvent::Hidden(true),
                    ) {
                        crate::plugin_host::bump();
                    }
                    super::set_focused(&self.window.id, false);
                    crate::plugin_host::aux_windows::hide_all(self);
                    self.sync_visible_browser_tabs();
                    app.hide();
                }
                None => tx.close_window(),
            },
        }
    }

    /// ⌥⇧⌘W and File › Close All (AppKit's alternate of Close Window): every other window closes,
    /// and this one goes as Close Window takes the last (on macOS it hides; the app keeps running).
    pub(crate) fn close_all_windows(&mut self, tx: &mut Tx) {
        let id = self.window.id.clone();
        let others: Vec<_> = OPEN.with(|o| o.borrow().iter().filter(|w| w.id != id && (w.life.saved() || w.life.is_settings())).map(|w| w.app.clone()).collect());
        for app in others {
            app.close();
        }
        match self.app_handle() {
            Some(app) if cfg!(target_os = "macos") && !rune::quitting() => {
                self.window.hidden = true;
                self.window.focused = false;
                if crate::plugin_host::services::app_meta::step_visibility(
                    self,
                    crate::plugin_host::services::app_meta::VisibilityEvent::Hidden(true),
                ) {
                    crate::plugin_host::bump();
                }
                super::set_focused(&self.window.id, false);
                crate::plugin_host::aux_windows::hide_all(self);
                self.sync_visible_browser_tabs();
                app.hide();
            }
            _ => tx.close_window(),
        }
    }
    /// A menu item acts in this window: one the last ⇧⌘W hid comes back first. True when it did.
    pub(crate) fn reveal(&mut self) -> bool {
        if !std::mem::take(&mut self.window.hidden) {
            return false;
        }
        if crate::plugin_host::services::app_meta::step_visibility(
            self,
            crate::plugin_host::services::app_meta::VisibilityEvent::Hidden(false),
        ) {
            crate::plugin_host::bump();
        }
        if let Some(app) = self.app_handle() {
            app.open();
        }
        crate::plugin_host::aux_windows::show_all(self);
        true
    }

    pub(crate) fn app_handle(&self) -> Option<rune::AppHandle<App>> {
        let id = &self.window.id;
        OPEN.with(|o| o.borrow().iter().find(|w| &w.id == id).map(|w| w.app.clone()))
    }
}
