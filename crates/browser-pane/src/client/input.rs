use super::*;

impl BrowserHost {
    pub fn ime(&mut self, ime: &Ime) -> bool {
        let Some(tab_id) = self.popup_tab_id().filter(|_| self.popup_focused()).or(self.focused_tab) else {
            return false;
        };
        match ime {
            Ime::Commit(s) => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    t.prompts.record_document_input();
                }
                self.send(HostMsg::Ime { tab_id, commit: Some(s.clone()), preedit: None });
                true
            }
            Ime::Preedit(s, ..) => {
                self.send(HostMsg::Ime { tab_id, commit: None, preedit: Some(s.clone()) });
                true
            }
            _ => false,
        }
    }

    pub(crate) fn forward_key(&mut self, tab_id: u64, ev: &KeyEvent, down: bool) -> KeyForward {
        if self.tab(tab_id).is_some_and(|t| t.prompts.has_blocking_modal()) {
            return KeyForward::Ignored;
        }
        if ev.key == Key::Escape
            && !(ev.mods.ctrl || ev.mods.cmd || ev.mods.alt || ev.mods.shift)
            && self.tab(tab_id).is_some_and(|t| t.inspecting)
        {
            if down {
                self.toggle_inspect(tab_id);
                return KeyForward::StateChanged;
            }
            return KeyForward::Forwarded;
        }
        if self.shell_shortcut.map_or_else(|| is_shell_shortcut(ev), |f| f(ev)) {
            return KeyForward::Ignored;
        }
        if let Some(dir) = page_zoom_dir(ev) {
            if down {
                self.step_zoom(tab_id, dir);
                return KeyForward::StateChanged;
            }
            return KeyForward::Forwarded;
        }
        if self.uses_host_clipboard() {
            if ev.key == Key::Delete && ev.mods.shift && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt {
                if down {
                    self.send(HostMsg::CopySelection { tab_id, cut: true });
                }
                return KeyForward::Forwarded;
            }
            if down
                && let Key::Command(c) = ev.key
                && !ev.mods.alt
            {
                match c {
                    'c' if !ev.mods.shift => {
                        self.send(HostMsg::CopySelection { tab_id, cut: false });
                        return KeyForward::Forwarded;
                    }
                    'x' if !ev.mods.shift => {
                        self.send(HostMsg::CopySelection { tab_id, cut: true });
                        return KeyForward::Forwarded;
                    }
                    'v' => return KeyForward::PasteHost,
                    _ => {}
                }
            }
        }
        if down && let Key::Command(c) = ev.key {
            let cmd = match c {
                'a' => Some("select_all"),
                'c' => Some("copy"),
                'v' if ev.mods.shift && self.caps.host_clipboard() => Some("paste_plain"),
                'v' => Some("paste"),
                'x' => Some("cut"),
                'z' if ev.mods.shift => Some("redo"),
                'z' => Some("undo"),
                'r' if ev.mods.shift => {
                    self.reload_ignore_cache(tab_id);
                    return KeyForward::StateChanged;
                }
                'r' => {
                    self.reload(tab_id);
                    return KeyForward::StateChanged;
                }
                _ => None,
            };
            if let Some(cmd) = cmd {
                self.send(HostMsg::EditCmd { tab_id, cmd: cmd.into() });
                return KeyForward::Forwarded;
            }
        }
        if down
            && !cfg!(target_os = "macos")
            && ev.mods.ctrl
            && !ev.mods.alt
            && !ev.mods.cmd
            && ev.key == Key::Function(5)
        {
            self.reload_ignore_cache(tab_id);
            return KeyForward::StateChanged;
        }
        // Every other chord and the function keys go to the page, as official leaves them there
        // (`keys.ts` `pageShortcut` forwards only the shell's own): Ctrl+P / S / U, Ctrl+Shift+I,
        // F1-F12. The engine refuses Chrome's own command for each (#767), so only the page sees
        // them. Alt+F4 still closes the window.
        let (text, named) = match &ev.key {
            Key::Text(s) => (Some(s.clone()), None),
            Key::Command(c) => (Some(c.to_string()), None),
            Key::Function(n @ 1..=12) if !ev.mods.alt => (None, Some(format!("F{n}"))),
            other => (None, named_key_str(other).map(str::to_owned)),
        };
        if text.is_none() && named.is_none() {
            return KeyForward::Ignored;
        }
        self.send(HostMsg::Key { tab_id, down, text, named, mods: pack_mods(ev.mods) });
        KeyForward::Forwarded
    }
}
