use rune::{Key, KeyEvent, Tx};

use super::MAC;
use crate::dock::DockHost;
use crate::dock::question::{
    Enter, Form, asking, busy, count, dismiss, dock, editing, enter, focus_in_dock,
    focus_in_options, focused_option, has_custom, insert_typed_newline, jump, next, place, rows,
    select, stop_typing, toggle_custom,
};

/// Back: ⌘[ on a Mac, Alt+← elsewhere.
pub(in super::super) fn back(ev: &KeyEvent) -> bool {
    let m = ev.mods;
    if MAC {
        return matches!(ev.key, Key::Command('[')) && !m.ctrl && !m.alt;
    }
    ev.key == Key::Left && m.alt && !m.ctrl && !m.cmd
}

pub(in super::super) fn advance(ev: &KeyEvent) -> bool {
    ev.key == Key::Enter && (ev.mods.cmd || ev.mods.ctrl) && !ev.mods.alt
}

/// A key while the Classic dock shows (its `nav`); false when it isn't the dock's.
pub fn key<S: DockHost>(s: &mut S, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(f) = asking(s) else { return false };
    if !focus_in_dock(tx.focused()) {
        return false;
    }
    let (tab, focus) = place(s, &f);
    let field = &f.fields[tab];
    let n = rows(field).len();
    let focus = focused_option(tx.focused(), n, has_custom(field)).unwrap_or(focus);
    let count = count(field);
    let minimized = s.dock().minimized;
    // A reply on its way: Esc, Back and the advance key do nothing, and the rest aren't the dock's.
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
    let m = ev.mods;
    if editing(s, &f, tab)
        || tx.focused() == Some("q-input")
        || m.alt
        || m.ctrl
        || m.cmd
        || matches!(ev.key, Key::Command(_))
    {
        return false;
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
    if let Some(i) = digit {
        if minimized || i >= count {
            return false;
        }
        dock(s, &f).keyboard = true;
        // A pick's mark fades in, and opening the typed answer's field moves its words in by the
        // field's padding, on the springs rather than at once.
        if i == n {
            toggle_custom(s, &f, tab);
        } else {
            select(s, &f, tab, i);
            dock(s, &f).focus = i;
        }
        reveal(s, tx);
        return true;
    }
    // The rest move and pick among the answers, which a folded dock hides; header and footer
    // buttons keep their own Space/Enter/arrows (`session-question-dock-classic.tsx:354-396`).
    if minimized || !focus_in_options(tx.focused()) {
        return false;
    }
    let rtl = opencode_i18n::direction() == opencode_i18n::Direction::Rtl;
    let to = match &ev.key {
        Key::Left if rtl => Some((focus + 1).min(count - 1)),
        Key::Right if rtl => Some(focus.saturating_sub(1)),
        Key::Down | Key::Right => Some((focus + 1).min(count - 1)),
        Key::Up | Key::Left => Some(focus.saturating_sub(1)),
        Key::Home => Some(0),
        Key::End => Some(count - 1),
        _ => None,
    };
    if let Some(to) = to {
        tx.instant();
        let d = dock(s, &f);
        (d.focus, d.keyboard) = (to, true);
        // The arrows and End land in the typed answer's field rather than on its mark, so the
        // answer is typed at once (`session-question-dock-classic.tsx:235-247`, `:335`, `:421`).
        if to >= n && ev.key != Key::Home {
            enter_field(s, &f, tab);
        }
        reveal(s, tx);
        return true;
    }
    let space = matches!(&ev.key, Key::Text(t) if t == " ");
    let enter = enter(ev, s.dock_question_submit());
    if !space && enter.is_none() {
        return false;
    }
    if tx.key_repeat() {
        return true;
    }
    dock(s, &f).keyboard = true;
    match enter {
        // The submit key on an answer picks it first on a single choice; on many, it moves on
        // with the answers already marked (`session-question-dock-classic.tsx:440-445`).
        Some(Enter::Submit) if focus < n => {
            if !f.multi(tab) {
                select(s, &f, tab, focus);
            }
            next(s, &f, tx);
        }
        // On the typed answer's mark it opens the field while that is still empty on a single
        // choice, since there is nothing to pick yet (`:449-457`).
        Some(Enter::Submit) if f.multi(tab) => next(s, &f, tx),
        Some(Enter::Submit)
            if s.dock()
                .typed
                .get(&f.key(tab))
                .is_none_or(|t| t.text.trim().is_empty()) =>
        {
            toggle_custom(s, &f, tab)
        }
        Some(Enter::Submit) => {
            let k = f.key(tab);
            let d = s.dock_mut();
            d.custom.insert(k.clone());
            d.picks.remove(&k);
            next(s, &f, tx);
        }
        // Space and the other Enter only pick.
        _ if focus >= n => toggle_custom(s, &f, tab),
        _ => select(s, &f, tab, focus),
    }
    true
}

/// Puts the caret in the typed answer's field without picking that answer: typing in it does
/// (`session-question-dock-classic.tsx:730-735`).
pub(in super::super) fn enter_field<S: DockHost>(s: &mut S, f: &Form, tab: usize) {
    s.composer_edit_mut().focused = false;
    s.dock_mut().typed_mut(&f.id, &f.fields[tab].key).focused = true;
}

/// Keys in the open "Type your own answer" (`session-question-dock-classic.tsx:738-771`): Esc
/// leaves the field for its card, ⌘↵ and Back as anywhere, ↑ at the field's start goes back to
/// the answers above it, the submit key moves on; everything else types, the other Enter a new
/// line.
pub(super) fn typed_key<S: DockHost>(s: &mut S, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(f) = asking(s) else { return false };
    let (tab, _) = place(s, &f);
    if busy(s, &f) {
        return ev.key == Key::Escape || back(ev) || advance(ev);
    }
    let n = rows(&f.fields[tab]).len();
    let m = ev.mods;
    if ev.key == Key::Escape {
        stop_typing(s, &f, tab);
        let d = dock(s, &f);
        (d.focus, d.keyboard) = (n, true);
        reveal(s, tx);
        return true;
    }
    if advance(ev) || back(ev) {
        stop_typing(s, &f, tab);
        return key(s, ev, tx);
    }
    let at_start = s
        .dock()
        .typed
        .get(&f.key(tab))
        .is_none_or(|t| !t.is_composing() && t.focus == 0 && t.anchor == 0);
    if ev.key == Key::Up && n > 0 && at_start && !m.shift && !m.alt && !m.cmd && !m.ctrl {
        tx.instant();
        stop_typing(s, &f, tab);
        let d = dock(s, &f);
        (d.focus, d.keyboard) = (n - 1, true);
        reveal(s, tx);
        return true;
    }
    if !m.cmd && !m.ctrl {
        match enter(ev, s.dock_question_submit()) {
            Some(Enter::Submit) => {
                if !tx.key_repeat() {
                    dock(s, &f).keyboard = true;
                    next(s, &f, tx);
                }
                return true;
            }
            Some(Enter::Select) if !m.shift => {
                insert_typed_newline(s, &f, tab);
                return true;
            }
            _ => {}
        }
    }
    s.dock_shortcut(ev, tx)
}

/// Brings the highlighted answer into sight in the answers' scroller.
fn reveal<S: DockHost>(s: &S, tx: &mut Tx) {
    let Some(f) = asking(s) else { return };
    let (tab, focus) = place(s, &f);
    let field = &f.fields[tab];
    let key = if focus >= rows(field).len() && has_custom(field) {
        "q-custom".to_owned()
    } else {
        format!("q-opt-{focus}")
    };
    // Keyboard focus goes with the dock's own, so a reader says the answer moved to.
    tx.focus(key.clone(), true);
    tx.scroll_into_view_in(format!("q-scroll-{tab}"), key);
}
