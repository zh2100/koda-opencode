//! Settings search ranking and interaction actions.

use super::*;


/// `rankSettings`: entries any of whose words the query names, the pages first, then the
/// best match (the whole title, every word in it, in its keywords, anywhere), then by title.
pub fn rank(query: &str, items: Vec<Entry>) -> Vec<Entry> {
    let value = normalize(query);
    if value.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(Entry, u8)> = items
        .into_iter()
        .filter_map(|item| {
            let tokens: Vec<&str> = value.split(' ').collect();
            let title = normalize(&item.title);
            let primary = normalize(&format!("{} {}", item.title, item.keywords));
            let description = normalize(&item.description);
            let context = normalize(&format!(
                "{} {}",
                item.owner,
                if item.entity { "" } else { &item.where_ }
            ));
            let fuzzy = fuzzy(&value, &title);
            let named = tokens
                .iter()
                .any(|t| format!("{primary} {description}").contains(t));
            if !named && !fuzzy {
                return None;
            }
            let all = |hay: &str| tokens.iter().all(|t| hay.contains(t));
            let score = if title == value {
                5
            } else if all(&title) {
                4
            } else if all(&primary) {
                3
            } else if all(&format!("{primary} {description} {context}")) {
                2
            } else if fuzzy {
                1
            } else {
                0
            };
            (score > 0).then_some((item, score))
        })
        .collect();
    scored.sort_by(|(a, sa), (b, sb)| {
        b.top
            .cmp(&a.top)
            .then(sb.cmp(sa))
            .then_with(|| rune::text::compare_names(&a.title, &b.title))
    });
    scored.into_iter().map(|(e, _)| e).collect()
}

/// A close fuzzy match on the title: its letters in order, mostly in runs (fuzzysort's 0.6).
fn fuzzy(query: &str, title: &str) -> bool {
    let len = query.chars().filter(|c| !c.is_whitespace()).count() as i64;
    opencode_search::model_search::score(query, &[title]).is_some_and(|s| s >= 18 * len)
}

fn normalize(value: &str) -> String {
    value
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A result's group (`category`): Pages, Settings, Projects or Servers.
pub fn category(e: &Entry) -> &'static str {
    if e.top {
        "Pages"
    } else if !e.entity {
        "Settings"
    } else if e.project.is_some() {
        "Projects"
    } else {
        "Servers"
    }
}

/// A group's header (`settings.search.group.*`).
pub fn category_label(group: &str) -> &'static str {
    match group {
        "Pages" => t!("settings.search.group.pages"),
        "Settings" => t!("settings.search.group.settings"),
        "Projects" => t!("settings.search.group.projects"),
        _ => t!("settings.search.group.servers"),
    }
}

/// The results as shown: the first 60, each group's together in the order they first rank.
pub fn shown(s: &dyn SettingsHost) -> (Vec<Entry>, bool) {
    let all = rank(&s.settings_pages().find.query.text, index(s));
    let more = all.len() > SHOWN;
    let top: Vec<Entry> = all.into_iter().take(SHOWN).collect();
    let mut order: Vec<&'static str> = Vec::new();
    for e in &top {
        if !order.contains(&category(e)) {
            order.push(category(e));
        }
    }
    (
        order
            .into_iter()
            .flat_map(|c| top.iter().filter(move |e| category(e) == c).cloned())
            .collect(),
        more,
    )
}

/// Opens result `e`: its page, its row scrolled to the middle and lit.
pub fn open(s: &mut dyn SettingsHost, e: &Entry, tx: &mut Tx) {
    let find = &mut s.settings_pages_mut().find;
    find.selected = Some(e.id.clone());
    find.highlighted = Some(e.id.clone());
    if crate::compact() {
        find.collapsed_narrow = true;
        find.query.focused = false;
    }
    reveal_entry(s, e, tx);
}

/// Opens `e` from the command palette: Settings on its page with its row lit, without a search.
pub fn reveal(s: &mut dyn SettingsHost, e: &Entry, tx: &mut Tx) {
    if !s.settings_open() {
        crate::open_settings_tx(s, e.page.clone(), tx);
    }
    clear(s);
    reveal_entry(s, e, tx);
    let key = e
        .target
        .as_ref()
        .map_or_else(|| "settings".to_owned(), |t| format!("setting-{t}"));
    tx.focus_when_shown(key, tx.focus_visible());
}

fn reveal_entry(s: &mut dyn SettingsHost, e: &Entry, tx: &mut Tx) {
    tx.instant();
    let moved = e
        .server
        .as_ref()
        .is_some_and(|server| *server != s.settings_pages().server.key);
    if let Some(server) = &e.server {
        s.settings_pages_mut().server.key = server.clone();
    }
    if s.settings_pages().page != e.page || moved {
        pages::show_page(s, e.page.clone());
    }
    if let Some(tab) = e.subtab {
        s.settings_pages_mut().tab = tab;
    }
    s.settings_pages_mut().find.revealed_target = e.target.clone();
    match &e.target {
        Some(target) => {
            let now = s.clock();
            let effect = s.settings_pages_mut().find.reveal.step(RevealEvent::Start {
                target: target.clone(),
                now,
            });
            tx.scroll_center(format!("setting-{target}"));
            if let RevealEffect::Changed {
                wake_after: Some(d),
            } = effect
            {
                tx.wake_after(d);
            }
        }
        None => tx.scroll_to_instant("settings", 0.0, 0.0),
    }
}

/// The command palette's Settings results for `query` (VP-09): the same index and ranking as
/// the rail, at most `max`.
pub fn palette(s: &dyn SettingsHost, query: &str, max: usize) -> Vec<Entry> {
    rank(query, index(s)).into_iter().take(max).collect()
}

/// The field's and results' keys: ↑↓ light a result, Enter opens it, Escape clears the query;
/// ⌘F focuses the field from anywhere in Settings.
pub fn key(s: &mut dyn SettingsHost, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if Bind::SettingsSearch.matches_tx(ev, tx) {
        tx.instant();
        let pages = s.settings_pages_mut();
        pages.search.focused = false;
        pages.shortcuts.filter.focused = false;
        pages.projects.filter.focused = false;
        pages.find.collapsed_narrow = false;
        let q = &mut pages.find.query;
        q.focused = true;
        let end = q.text.len();
        q.set_selection(0, end);
        return true;
    }
    let focused = s.settings_pages().find.query.focused;
    if focused && s.settings_pages().find.query.is_composing() {
        return false;
    }
    if ev.key == Key::Escape && active(s) {
        tx.instant();
        clear(s);
        s.settings_pages_mut().find.query.focused = focused;
        return true;
    }
    if !focused || !active(s) {
        return false;
    }
    if s.settings_pages().find.collapsed_narrow
        && matches!(ev.key, Key::Down | Key::Up)
        && !(ev.mods.shift || ev.mods.ctrl || ev.mods.cmd || ev.mods.alt)
    {
        tx.instant();
        s.settings_pages_mut().find.collapsed_narrow = false;
        return true;
    }
    let (list, _) = shown(s);
    let at = active_index(&list, s.settings_pages().find.highlighted.as_deref());
    let next = match ev.key {
        _ if list.is_empty() || ev.mods.shift || ev.mods.ctrl || ev.mods.cmd || ev.mods.alt => None,
        Key::Down => Some((at + 1) % list.len()),
        Key::Up => Some(if at == 0 { list.len() - 1 } else { at - 1 }),
        Key::Home => Some(0),
        Key::End => Some(list.len() - 1),
        _ => None,
    };
    if let Some(next) = next {
        tx.instant();
        s.settings_pages_mut().find.highlighted = Some(list[next].id.clone());
        if next == 0 {
            tx.scroll_to_instant("settings-results-scroll", 0.0, 0.0);
        } else {
            tx.scroll_into_view(format!("settings-result-{next}"));
        }
        return true;
    }
    if ev.key == Key::Enter
        && let Some(e) = list.get(at).cloned()
    {
        open(s, &e, tx);
        return true;
    }
    false
}

pub fn active_index(list: &[Entry], highlighted: Option<&str>) -> usize {
    highlighted
        .and_then(|id| list.iter().position(|e| e.id == id))
        .unwrap_or(0)
}



