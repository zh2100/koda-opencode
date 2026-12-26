//! Shared settings controls and empty states.

use super::*;
/// Desktop's `Select` in a settings row.
pub fn select<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    key: &str,
    label: &str,
    options: Vec<(String, String)>,
    current: &str,
    pick: fn(&mut dyn SettingsHost, &str, &mut Tx),
) -> El {
    select_some(
        s,
        p,
        key,
        label,
        options
            .into_iter()
            .map(|(id, title)| (id, title, true))
            .collect(),
        current,
        pick,
    )
}

/// [`select`] whose choices can be disabled (`(id, title, enabled)`).
pub fn select_some<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    key: &str,
    label: &str,
    options: Vec<(String, String, bool)>,
    current: &str,
    pick: fn(&mut dyn SettingsHost, &str, &mut Tx),
) -> El {
    select_with_highlight(s, p, key, label, options, current, pick, None)
}

/// [`select`] that also calls `highlight` when a choice becomes highlighted in the drawn menu
/// (hover or arrow keys), matching official `Select`'s `onHighlight` (`notifications.tsx:53`).
#[allow(clippy::too_many_arguments)]
pub fn select_preview<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    key: &str,
    label: &str,
    options: Vec<(String, String)>,
    current: &str,
    pick: fn(&mut dyn SettingsHost, &str, &mut Tx),
    highlight: fn(&mut dyn SettingsHost, &str),
) -> El {
    select_with_highlight(
        s,
        p,
        key,
        label,
        options
            .into_iter()
            .map(|(id, title)| (id, title, true))
            .collect(),
        current,
        pick,
        Some(highlight),
    )
}

#[allow(clippy::too_many_arguments)]
fn select_with_highlight<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    key: &str,
    label: &str,
    options: Vec<(String, String, bool)>,
    current: &str,
    pick: fn(&mut dyn SettingsHost, &str, &mut Tx),
    highlight: Option<fn(&mut dyn SettingsHost, &str)>,
) -> El {
    let shown = options
        .iter()
        .find(|(id, _, _)| id == current)
        .map_or_else(String::new, |(_, l, _)| l.clone());
    let anchor = format!("{key}-trigger");
    let label = label.to_owned();
    let current = current.to_owned();
    let open = s.popup().open_at(&anchor);
    let anchor_key = anchor.clone();
    Select::new(key.to_owned(), &[shown.as_str()])
        .current(Some(&shown))
        .label(label.clone())
        .open(open)
        .trigger(kit(p))
        .menu_button(anchor_key, move |s: &mut H, tx: &mut Tx| {
            let menu = Menu::picker_some(label.clone(), options.clone(), &current).gap(6.0);
            popup::open(s, menu, anchor.clone(), tx, move |s: &mut H, picked, tx| {
                if let Some(id) = picked {
                    tx.instant();
                    pick(s, id, tx);
                }
            });
            if let Some(cb) = highlight {
                popup::set_highlight(s, move |s: &mut H, id: &str| cb(s, id));
            }
        })
}

/// A select over a closed choice (`prefs::Choice`).
pub fn choice<H: SettingsHost + PopupHost + 'static, C: crate::Choice>(
    s: &H,
    p: &Pal,
    key: &str,
    label: &str,
    current: C,
    pick: fn(&mut dyn SettingsHost, &str, &mut Tx),
) -> El {
    select(
        s,
        p,
        key,
        label,
        C::ALL
            .iter()
            .map(|c| (c.name().to_owned(), c.label().to_owned()))
            .collect(),
        current.name(),
        pick,
    )
}

pub(super) fn ghost_face(
    p: &Pal,
    key: &str,
    label: &str,
    glyph: Option<&'static Icon>,
    muted: bool,
    enabled: bool,
    open: bool,
) -> El {
    let ink = if muted && !open { p.muted } else { p.text };
    let glyph_ink = if open { p.icon } else { p.icon_muted };
    let b = row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .h(28.0)
        // `button-v2[data-size="normal"]` uses `--button-v2-inset: 11px` with or without a leading icon (`button.css:41-75`).
        .px(11.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .children(glyph.map(|g| icon(g, 16.0).color(glyph_ink)))
        .child(
            text(label.to_owned())
                .font(if muted { UI } else { UI_MED }.features("\"tnum\""))
                .color(ink),
        );
    if !enabled {
        // `[data-component="button-v2"][data-variant="ghost|ghost-muted"]:disabled` (`button.css:256-297`).
        return b
            .disabled(true)
            .opacity(0.5)
            .hit()
            .cursor(rune::Cursor::NotAllowed);
    }
    // `button.css:242-254, 273-287`: `[data-expanded]` suppresses `:hover` so an open menu trigger
    // does not double-composite the hover wash over `simple-overlay-pressed`.
    let b = b.focus_default(p);
    if open {
        b.fill(p.pressed)
    } else {
        b.hover(p.hover).press(p.pressed)
    }
}

/// `SettingsSearchEmpty`: centred "No results for" and the query in quotes (`search.css:62-66`).
pub fn no_results(p: &Pal, key: &str, query: &str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .h(28.0)
        .px(18.0)
        .gap(4.0)
        .center()
        .children(no_results_words(p, query))
}

/// `.settings-tab-search-empty` (`settings.css:1405-1417`): centered empty state for page filters.
pub fn tab_no_results(p: &Pal, key: &str, query: &str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .py(48.0)
        .px(24.0)
        .gap(4.0)
        .center()
        .children(no_results_words(p, query))
}

/// `settings.search.empty`'s words, muted, around the query in quotes, which truncates.
pub fn no_results_words(p: &Pal, query: &str) -> Vec<El> {
    let quoted = t!("settings.search.empty.query", query = query.trim());
    opencode_i18n::parts(t!("settings.search.empty"))
        .filter_map(|part| match part {
            opencode_i18n::Part::Text(words) => (!words.trim().is_empty()).then(|| {
                text(words.trim().to_owned())
                    .font(NAME_REGULAR)
                    .color(p.muted)
            }),
            opencode_i18n::Part::Arg(_) => Some(
                text(quoted.clone())
                    .font(NAME_REGULAR)
                    .color(p.text)
                    .truncate(),
            ),
        })
        .collect()
}



