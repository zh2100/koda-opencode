use rune::{Key, KeyEvent, Tx};

use super::{active_option, resting_option};
use crate::dock::DockHost;
use crate::dock::question::classic::{advance, back, enter_field};
use crate::dock::question::{
    Enter, Form, SubmitKey, asking, busy, dismiss, dock, editing, enter, focus_in_dock,
    focus_in_options, has_custom, insert_typed_newline, jump, next, place, rows, select,
    stop_typing,
};

/// Keys while the composer-integrated question dock shows (`listKeys` + `nav`,
/// `session-question-dock-classic.tsx:346-465`).
pub fn key<S: DockHost>(s: &mut S, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(f) = asking(s) else { return false };
    let (tab, _) = place(s, &f);
    let editing_here = editing(s, &f, tab) || tx.focused() == Some("q-input");
    if !editing_here && !focus_in_dock(tx.focused()) {
        return false;
    }
    if busy(s, &f) {
        return ev.key == Key::Escape || back(ev) || advance(ev);
    }
    if ev.key == Key::Escape {
        dock(s, &f).keyboard = true;
        dismiss(s, &f, tx);
        return true;
    }
    if back(ev) {
        dock(s, &f).keyboard = true;
        if tab > 0 {
            jump(s, &f, tab - 1, tx);
        }
        return true;
    }
    if advance(ev) {
        dock(s, &f).keyboard = true;
        enter_answer(s, &f, tab, tx);
        return true;
    }
    if editing_here
        || ev.mods.alt
        || ev.mods.ctrl
        || ev.mods.cmd
        || matches!(ev.key, Key::Command(_))
    {
        return false;
    }
    let field = &f.fields[tab];
    let n = rows(field).len();
    if n == 0 || !focus_in_options(tx.focused()) {
        return false;
    }
    let active = active_option(s, &f, tab, n, false);
    match &ev.key {
        Key::Down => {
            tx.instant();
            match active {
                None => {
                    let d = dock(s, &f);
                    (d.focus, d.active_option, d.keyboard) = (0, Some(0), true);
                    reveal_option(tab, 0, tx);
                }
                Some(i) if i + 1 >= n => {
                    if !has_custom(field) {
                        // Without a custom field, Down from the last answer wraps to the first (`opencode#67999`).
                        let d = dock(s, &f);
                        (d.focus, d.active_option, d.keyboard) = (0, Some(0), true);
                        reveal_option(tab, 0, tx);
                    } else {
                        // Down from the last answer moves into the composer field (`session-question-dock-classic.tsx:422-427`).
                        let d = dock(s, &f);
                        (d.active_option, d.keyboard) = (None, true);
                        enter_field(s, &f, tab);
                        tx.focus("q-input", false);
                    }
                }
                Some(i) => {
                    let d = dock(s, &f);
                    (d.focus, d.active_option, d.keyboard) = (i + 1, Some(i + 1), true);
                    reveal_option(tab, i + 1, tx);
                }
            }
            return true;
        }
        Key::Up => {
            tx.instant();
            let to = match active {
                None | Some(0) => n - 1,
                Some(i) => i - 1,
            };
            let d = dock(s, &f);
            (d.focus, d.active_option, d.keyboard) = (to, Some(to), true);
            reveal_option(tab, to, tx);
            return true;
        }
        Key::Home => {
            tx.instant();
            let d = dock(s, &f);
            (d.focus, d.active_option, d.keyboard) = (0, Some(0), true);
            reveal_option(tab, 0, tx);
            return true;
        }
        Key::End => {
            tx.instant();
            let d = dock(s, &f);
            (d.focus, d.active_option, d.keyboard) = (n - 1, Some(n - 1), true);
            reveal_option(tab, n - 1, tx);
            return true;
        }
        _ => {}
    }
    let enter_kind = enter(ev, SubmitKey::Enter);
    if enter_kind == Some(Enter::Submit) {
        if !tx.key_repeat() {
            dock(s, &f).keyboard = true;
            enter_answer(s, &f, tab, tx);
        }
        return true;
    }
    // Typing starts the custom answer, as typing anywhere starts the chat draft. Numbers and Space still pick
    // (`packages/app/src/session/requests/session-question-dock-classic.tsx:451-457`, `opencode#67989`).
    if let Key::Text(t) = &ev.key
        && has_custom(field)
        && t.chars().count() == 1
        && !t.chars().any(char::is_control)
        && !matches!(
            t.as_str(),
            " " | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
        )
    {
        tx.instant();
        let k = f.key(tab);
        let multi = f.multi(tab);
        let d = dock(s, &f);
        (d.active_option, d.keyboard) = (None, true);
        d.custom.insert(k.clone());
        if !multi {
            d.picks.remove(&k);
        }
        enter_field(s, &f, tab);
        let edit = s.dock_mut().typed_mut(&f.id, &f.fields[tab].key);
        let end = edit.text.len();
        edit.set_selection(end, end);
        edit.key(ev, None);
        edit.mark_edited();
        tx.focus("q-input", false);
        return true;
    }
    let digit = match &ev.key {
        Key::Text(t) if t.chars().count() == 1 => t
            .chars()
            .next()
            .and_then(|c| c.to_digit(10))
            .filter(|d| *d >= 1)
            .map(|d| d as usize - 1),
        _ => None,
    };
    let is_digit = digit.is_some();
    let pick_idx =
        if matches!(&ev.key, Key::Text(t) if t == " ") || enter_kind == Some(Enter::Select) {
            active
        } else {
            digit
        };
    let Some(i) = pick_idx.filter(|&i| i < n) else {
        return false;
    };
    if !tx.key_repeat() {
        select(s, &f, tab, i);
        let d = dock(s, &f);
        (d.focus, d.active_option, d.keyboard) = (i, Some(i), true);
        // A number key answers a single-choice question and advances (`opencode#68047`).
        if is_digit && !f.multi(tab) {
            next(s, &f, tx);
        } else {
            reveal_option(tab, i, tx);
        }
    }
    true
}

fn enter_answer<S: DockHost>(s: &mut S, f: &Form, tab: usize, tx: &mut Tx) {
    let k = f.key(tab);
    let has_typed = s.dock().custom_on(&k)
        && s.dock()
            .typed
            .get(&k)
            .is_some_and(|t| !t.text.trim().is_empty());
    let editing_here = editing(s, f, tab) || tx.focused() == Some("q-input");
    let in_list = tx
        .focused()
        .is_some_and(|key| key.starts_with("q-options-") || key.starts_with("q-opt-"))
        || (tx.focused().is_none() && !has_typed);
    let n = rows(&f.fields[tab]).len();
    if in_list
        && let Some(i) = active_option(s, f, tab, n, editing_here)
        && !f.multi(tab)
    {
        select(s, f, tab, i);
    }
    next(s, f, tx);
}

/// Where a question lands after switching tabs in composer mode (`land()`,
/// `session-question-dock-classic.tsx:299-305,631`): in the composer field when there are no
/// preset options or a typed answer is already active, else on the options listbox.
pub(in super::super) fn land<S: DockHost>(s: &mut S, f: &Form, tab: usize, tx: &mut Tx) {
    let n = rows(&f.fields[tab]).len();
    let k = f.key(tab);
    let has_typed =
        s.dock().custom_on(&k) && s.dock().typed.get(&k).is_some_and(|t| !t.text.is_empty());
    if has_custom(&f.fields[tab]) && (n == 0 || has_typed) {
        dock(s, f).active_option = None;
        enter_field(s, f, tab);
        tx.focus("q-input", false);
    } else {
        let rest = resting_option(s, f, tab).min(n - 1);
        let d = dock(s, f);
        d.focus = rest;
        d.active_option = Some(rest);
        reveal_option(tab, rest, tx);
    }
}

/// Keys in the composer custom-answer field (`session-question-dock-classic.tsx:594-644`):
/// Esc dismisses the question, Back/Advance work as anywhere, Up on the first line returns to
/// the last preset answer, the submit key advances, and everything else edits text.
pub(super) fn typed_key<S: DockHost>(s: &mut S, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(f) = asking(s) else { return false };
    let (tab, _) = place(s, &f);
    if busy(s, &f) {
        return ev.key == Key::Escape || back(ev) || advance(ev);
    }
    if ev.key == Key::Escape {
        dock(s, &f).keyboard = true;
        dismiss(s, &f, tx);
        return true;
    }
    if back(ev) {
        dock(s, &f).keyboard = true;
        if tab > 0 {
            jump(s, &f, tab - 1, tx);
        }
        return true;
    }
    if advance(ev) {
        dock(s, &f).keyboard = true;
        next(s, &f, tx);
        return true;
    }
    if ev.mods.cmd || ev.mods.ctrl {
        return s.dock_shortcut(ev, tx);
    }
    let n = rows(&f.fields[tab]).len();
    if ev.key == Key::Up && !ev.mods.shift && !ev.mods.alt && n > 0 {
        let k = f.key(tab);
        let at_top = s.dock().typed.get(&k).is_none_or(|t| {
            !t.is_composing() && t.anchor == t.focus && t.text[..t.focus].rfind('\n').is_none()
        });
        if at_top {
            stop_typing(s, &f, tab);
            let d = dock(s, &f);
            (d.focus, d.active_option, d.keyboard) = (n - 1, Some(n - 1), true);
            reveal_option(tab, n - 1, tx);
            return true;
        }
    }
    match enter(ev, SubmitKey::Enter) {
        Some(Enter::Submit) => {
            if !tx.key_repeat() {
                dock(s, &f).keyboard = true;
                next(s, &f, tx);
            }
            return true;
        }
        Some(Enter::Select) if !ev.mods.shift => {
            insert_typed_newline(s, &f, tab);
            return true;
        }
        _ => {}
    }
    false
}

/// Keeps the highlighted preset row visible inside the options scroller and moves keyboard focus
/// onto the listbox (`session-question-dock-classic.tsx:274-284`).
fn reveal_option(tab: usize, i: usize, tx: &mut Tx) {
    tx.focus(format!("q-options-{tab}"), false);
    tx.scroll_into_view_in(format!("q-scroll-{tab}"), format!("q-opt-{i}"));
}
