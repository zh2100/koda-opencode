//! The Recent sidebar (Settings › Experimental › Organize vertical sidebar, Recent & Consolidated
//! List; local and dev builds only; `recent-sessions.tsx`, #64668):
//! - Both views surface open/non-empty unsent drafts in a Drafts section above sessions (as Inbox
//!   does via `inbox::draft_ids`, `opencode#65525`) because neither view has a tab strip.
//! - Under `Organize::Recent`: drafts, pinned sessions from `sidebar.recent`, then root sessions
//!   active in the last 7 days by recency (at most 30 until Show more reveals 30 more).
//! - Under `Organize::Consolidated` + `Navigation::List`: drafts, `PinnedArea` (`navigation.pins`)
//!   above, then Recent organized by `recent_view` (Group by, Sort by, Direction, Show
//!   Metadata/Empty groups, collapsible group headers with attention/unread dots, and View all ->
//!   Sessions).

mod list;
use list::{draft_tabs, drafts_section, pinned_strip, virtual_list};

use std::collections::HashSet;

use super::recent_view::{self, GroupBy, RecentStatus, ViewGroup, ViewRow};
use super::rows::{
    RECENT_ROW_GAP as ROW_GAP, RECENT_ROW_H as ROW_H, RECENT_TWO_LINE_H as TWO_LINE_H, RecentLine,
    section_title,
};
use super::state::key;
use super::*;
use crate::popup::MenuButton as _;
use crate::session_menu::preferences;
use opencode_i18n::t;

/// `RECENT_WINDOW_MS` and `RECENT_VISIBLE_LIMIT`.
const WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub(crate) const VISIBLE: usize = 30;

/// The pinned and recent sessions (`partitionRecentSessions`, `windowRecentSessions`), and
/// whether Show more has more to show.
fn partition(s: &App) -> (Vec<&SessionInfo>, Vec<&SessionInfo>, bool) {
    let here = crate::servers::runtime::active(s);
    if crate::servers::registry::is_hidden(s, here) {
        return (Vec::new(), Vec::new(), false);
    }
    let st = &s.project_state.recent;
    let shown = |i: &&SessionInfo| !preferences::hidden(here, &i.id);
    let pinned: Vec<&SessionInfo> = st
        .pins
        .iter()
        .filter_map(|k| super::state::split(k))
        .filter(|(server, _)| *server == here.as_str())
        .filter_map(|(_, id)| s.session(id))
        .filter(|i| i.archived.is_none())
        .filter(shown)
        .collect();
    let mut recent: Vec<&SessionInfo> = s
        .sessions
        .iter()
        .filter(|i| {
            i.parent.is_none()
                && i.archived.is_none()
                && !crate::view::is_automation(&i.title)
                && !pinned.iter().any(|p| p.id == i.id)
        })
        .filter(shown)
        .collect();
    recent.sort_by_key(|sesh| (std::cmp::Reverse(s.recent_page.time(sesh)), &sesh.id));
    let (visible, more) = window_recent(s, recent);
    (pinned, visible, more)
}

fn window_recent<'a>(s: &App, mut recent: Vec<&'a SessionInfo>) -> (Vec<&'a SessionInfo>, bool) {
    let cutoff = s.now_minute_ms() - WINDOW_MS;
    let in_window = recent
        .iter()
        .position(|i| s.recent_page.time(i) < cutoff)
        .unwrap_or(recent.len());
    let limit = in_window.min(VISIBLE) + s.project_state.recent.revealed;
    let more = recent.len() > limit;
    recent.truncate(limit);
    (recent, more)
}

/// Visible UIDs for `Organize::Recent` in exact top-to-bottom order (Drafts -> Pinned -> Recent),
/// shared between `recent()` rendering and `App::nav_order()`.
fn recent_uids_from(
    here: &opencode_kit::servers::ServerKey,
    drafts: &[&crate::tabs::Tab],
    pinned: &[&SessionInfo],
    recent: &[&SessionInfo],
) -> Vec<String> {
    let mut out = Vec::with_capacity(drafts.len() + pinned.len() + recent.len());
    out.extend(drafts.iter().map(|t| t.uid()));
    out.extend(pinned.iter().map(|i| crate::tabs::session_uid(here, &i.id)));
    out.extend(recent.iter().map(|i| crate::tabs::session_uid(here, &i.id)));
    out
}

/// Visible session and draft UIDs for `Organize::Recent` (`App::nav_order()`).
pub(crate) fn recent_visible_uids(s: &App) -> Vec<String> {
    let here = crate::servers::runtime::active(s);
    let drafts = draft_tabs(s);
    let (pinned, recent, _) = partition(s);
    recent_uids_from(here, &drafts, &pinned, &recent)
}

/// The Recent list in `Organize::Recent`.
pub(crate) fn recent(s: &App, p: &Pal) -> El {
    let here = crate::servers::runtime::active(s);
    let drafts = draft_tabs(s);
    let (pinned, recent, more) = partition(s);
    let nav_order = recent_uids_from(here, &drafts, &pinned, &recent);
    let mut list = col().key("recent-content").w_full().pb(4.0);
    if !drafts.is_empty() {
        list = list.child(drafts_section(s, p, &drafts, false, &nav_order));
    }
    if !pinned.is_empty() {
        let ids: Vec<String> = pinned.iter().map(|i| i.id.clone()).collect();
        list = list.child(
            col()
                .key("recent-pinned")
                .role("group")
                .label(t!("sidebar.recent.pinned"))
                .w_full()
                .gap(8.0)
                .pb(10.0)
                .child(section_title(
                    p,
                    "recent-pinned-title",
                    t!("sidebar.recent.pinned"),
                ))
                .child(pinned_strip(
                    s,
                    p,
                    "recent-pinned-tabs",
                    &pinned,
                    ids,
                    &nav_order,
                )),
        );
    }
    if !recent.is_empty() || more {
        let mut lines = Vec::with_capacity(recent.len() + usize::from(more));
        let size = recent.len();
        for (i, info) in recent.iter().enumerate() {
            let uid = crate::tabs::session_uid(here, &info.id);
            let shortcut = nav_order
                .iter()
                .position(|u| u == &uid)
                .filter(|&k| k < 9)
                .map(|k| k + 1);
            lines.push(RecentLine::Session {
                id: info.id.clone(),
                pos: i + 1,
                size,
                shortcut,
            });
        }
        if more {
            lines.push(RecentLine::More);
        }
        let group = col()
            .key("recent-list")
            .role("group")
            .label(t!("sidebar.recent.section.recent"))
            .w_full()
            .gap(8.0)
            .pb(10.0)
            .child(section_title(
                p,
                "recent-list-title",
                t!("sidebar.recent.section.recent"),
            ))
            .child(virtual_list(
                p,
                "recent-tabs",
                here.clone(),
                lines,
                false,
                false,
                ROW_H + ROW_GAP,
            ));
        list = list.child(group);
    }
    if drafts.is_empty() && pinned.is_empty() && recent.is_empty() && !more {
        list = list.child(
            text(t!("sidebar.recent.empty"))
                .key("recent-empty")
                .font(UI)
                .color(p.faint)
                .px(6.0)
                .py(8.0),
        );
    }
    let viewport = col().grow(1.0).shrink().min_h(0.0);
    let scroll = session_view::scroller::scroller("recent-scroll").build::<App>(p, viewport, list);
    col()
        .key("sidebar-recent")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(scroll)
}

/// The Recent group header button currently under the pointer (not its Group and sort button),
/// so only hovering the heading button brightens the label (`recent-sessions.tsx:1201`, `opencode#66265`).
pub(crate) static HOVERED_HEADER: opencode_kernel::Slot<Option<String>> =
    opencode_kernel::Slot::new();

/// Visible UIDs for Consolidated List in exact top-to-bottom order
/// (Drafts -> PinnedArea -> Recent groups), shared between `recent_consolidated()` and `App::nav_order()`.
fn consolidated_uids_from(
    s: &App,
    drafts: &[&crate::tabs::Tab],
    groups: &[ViewGroup<&SessionInfo>],
) -> Vec<String> {
    let here = crate::servers::runtime::active(s);
    let view = recent_view::current(s);
    let mut out: Vec<String> = drafts.iter().map(|t| t.uid()).collect();
    for uid in crate::tabs::pins::visible_uids(s) {
        if !out.contains(&uid) {
            out.push(uid);
        }
    }
    for g in groups {
        for ses in shown_rows(s, view, g) {
            let uid = crate::tabs::session_uid(here, &ses.id);
            if !out.contains(&uid) {
                out.push(uid);
            }
        }
    }
    out
}

/// Visible session and draft UIDs for Consolidated List (`App::nav_order()`).
pub(crate) fn consolidated_list_visible_uids(s: &App) -> Vec<String> {
    let drafts = draft_tabs(s);
    let (groups, _) = consolidated_groups(s);
    consolidated_uids_from(s, &drafts, &groups)
}

fn recent_status(s: &App, here: &opencode_kit::servers::ServerKey, id: &str) -> RecentStatus {
    let muted = preferences::muted(here, id);
    match s.tab_status(id) {
        Some(crate::TabStatus::Attention) => RecentStatus::Attention,
        Some(crate::TabStatus::Busy) => RecentStatus::Working,
        Some(crate::TabStatus::Unread | crate::TabStatus::Failed) if !muted => RecentStatus::Unread,
        _ => RecentStatus::Read,
    }
}

fn consolidated_groups(s: &App) -> (Vec<ViewGroup<&SessionInfo>>, bool) {
    let here = crate::servers::runtime::active(s);
    if crate::servers::registry::is_hidden(s, here) {
        return (Vec::new(), false);
    }
    let view = recent_view::current(s);
    let mut all: Vec<&SessionInfo> = s
        .sessions
        .iter()
        .filter(|i| {
            i.parent.is_none()
                && i.archived.is_none()
                && !crate::view::is_automation(&i.title)
                && !preferences::hidden(here, &i.id)
                && !crate::tabs::pins::holds_session(s, here, &i.id)
        })
        .collect();
    all.sort_by_key(|sesh| (std::cmp::Reverse(s.recent_page.time(sesh)), &sesh.id));
    let (mut visible, more) = window_recent(s, all.clone());
    // Status grouping includes older sessions that need attention or are running (the old Inbox).
    if view.group_by == GroupBy::Status {
        let shown: HashSet<&str> = visible.iter().map(|i| i.id.as_str()).collect();
        for ses in all {
            if shown.contains(ses.id.as_str()) {
                continue;
            }
            if matches!(
                recent_status(s, here, &ses.id),
                RecentStatus::Attention | RecentStatus::Working
            ) {
                visible.push(ses);
            }
        }
    }
    let servers: Vec<(String, String)> = crate::servers::registry::visible(s)
        .into_iter()
        .map(|e| {
            (
                e.key().as_str().to_owned(),
                crate::servers::registry::label(&e.conn),
            )
        })
        .collect();
    let rows: Vec<ViewRow<&SessionInfo>> = visible
        .into_iter()
        .map(|ses| {
            let project = s.project_for_session(ses).map(|p| {
                (
                    format!("{}\0{}", here.as_str(), p.directory),
                    p.name.clone(),
                )
            });
            ViewRow {
                key: key(here.as_str(), &ses.id),
                title: crate::tabs::tab_title(&ses.title),
                updated: s.recent_page.time(ses),
                created: ses.created,
                status: recent_status(s, here, &ses.id),
                project,
                server: here.as_str().to_owned(),
                item: ses,
            }
        })
        .collect();
    (
        recent_view::build_groups(rows, view, s.now_minute_ms(), &servers),
        more,
    )
}

fn is_selected_session(s: &App, id: &str) -> bool {
    if s.settings_open() {
        return false;
    }
    let here = crate::servers::runtime::active(s);
    matches!(&*s.route, crate::Route::Session { id: cur, server } if server == here && s.root_of(cur) == id)
}

/// Collapsed group still keeps the currently viewed session visible (`shownRows`).
fn shown_rows<'a>(
    s: &App,
    view: &recent_view::RecentView,
    group: &ViewGroup<&'a SessionInfo>,
) -> Vec<&'a SessionInfo> {
    if !view.is_collapsed(&group.key) {
        return group.rows.iter().map(|r| r.item).collect();
    }
    group
        .rows
        .iter()
        .filter(|r| is_selected_session(s, &r.item.id))
        .map(|r| r.item)
        .collect()
}

fn hidden_group_mark(
    s: &App,
    view: &recent_view::RecentView,
    group: &ViewGroup<&SessionInfo>,
) -> Option<RecentStatus> {
    if !view.is_collapsed(&group.key) {
        return None;
    }
    let mut unread = false;
    for r in &group.rows {
        if is_selected_session(s, &r.item.id) {
            continue;
        }
        match r.status {
            RecentStatus::Attention => return Some(RecentStatus::Attention),
            RecentStatus::Unread => unread = true,
            _ => {}
        }
    }
    unread.then_some(RecentStatus::Unread)
}

/// Consolidated navigation's List view (Drafts + `PinnedArea` + grouped/sorted Recent with
/// `RecentViewMenu`).
pub(crate) fn recent_consolidated(s: &App, p: &Pal) -> El {
    let drafts = draft_tabs(s);
    let view = recent_view::current(s);
    let (groups, more) = consolidated_groups(s);
    let nav_order = consolidated_uids_from(s, &drafts, &groups);
    let pinned_el = super::pinned_area::vertical_with_nav(s, p, false, &nav_order);
    let has_groups = groups
        .iter()
        .any(|g| !g.rows.is_empty() || view.empty_groups)
        || more;
    let hide_avatars = view.group_by == GroupBy::Project;

    let mut list = col().key("recent-content").w_full().pb(4.0);
    if !drafts.is_empty() {
        list = list.child(drafts_section(s, p, &drafts, true, &nav_order));
    }
    if let Some(pins) = pinned_el {
        list = list.child(pins);
    }
    if has_groups {
        let here = crate::servers::runtime::active(s).clone();
        let mut lines = Vec::new();
        for g in &groups {
            let rows = shown_rows(s, view, g);
            let collapsible = view.group_by != GroupBy::None;
            let collapsed = view.is_collapsed(&g.key);
            let count = (view.metadata && collapsible).then_some(g.rows.len());
            let mark = hidden_group_mark(s, view, g);
            lines.push(RecentLine::Header {
                key: g.key.clone(),
                data: GroupHeader {
                    label: g.label.clone(),
                    count,
                    collapsible,
                    collapsed,
                    mark,
                },
            });
            let size = rows.len();
            for (i, info) in rows.iter().enumerate() {
                let uid = crate::tabs::session_uid(&here, &info.id);
                let shortcut = nav_order
                    .iter()
                    .position(|u| u == &uid)
                    .filter(|&k| k < 9)
                    .map(|k| k + 1);
                lines.push(RecentLine::Session {
                    id: info.id.clone(),
                    pos: i + 1,
                    size,
                    shortcut,
                });
            }
        }
        if more {
            lines.push(RecentLine::More);
        }
        let est = if view.metadata {
            TWO_LINE_H + ROW_GAP
        } else {
            ROW_H + ROW_GAP
        };
        list = list.child(
            virtual_list(
                p,
                "sidebar-recent-groups",
                here,
                lines,
                true,
                hide_avatars,
                est,
            )
            .pb(10.0),
        );
    } else if drafts.is_empty() && crate::tabs::pins::state(s).doc.items.is_empty() {
        list = list.child(
            text(t!("sidebar.recent.empty"))
                .key("recent-empty")
                .font(UI)
                .color(p.faint)
                .px(6.0)
                .py(8.0),
        );
    }
    let viewport = col().grow(1.0).shrink().min_h(0.0);
    let scroll = session_view::scroller::scroller("recent-scroll").build::<App>(p, viewport, list);
    col()
        .key("sidebar-recent")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(scroll)
}

fn group_header(s: &App, p: &Pal, group_key: &str, g: &GroupHeader) -> El {
    let (label, count, collapsible, collapsed, mark) = (
        g.label.as_str(),
        g.count,
        g.collapsible,
        g.collapsed,
        g.mark,
    );
    let trigger_key = format!("recent-view-trigger-{group_key}");
    let menu_open = s.popup.open_at(&trigger_key);
    let open_key = trigger_key.clone();
    let sliders = super::super::home::projects::icon_button(
        p,
        &trigger_key,
        t!("sidebar.recent.view.options"),
        &ic::OUTLINE_SLIDERS,
        menu_open,
    )
    .focus_inset(p)
    .menu_button(trigger_key.clone(), move |s: &mut App, tx: &mut Tx| {
        recent_view::open_menu(s, open_key.clone(), tx)
    });
    let sliders = if menu_open {
        sliders
    } else {
        sliders.help(t!("sidebar.recent.view.options"))
    };
    let sliders = el()
        .pin(None, Some(2.0), Some(4.0), None)
        .child(if menu_open {
            sliders
        } else {
            session_view::style::hover_reveal(sliders)
        });

    let heading = if collapsible {
        let toggle_key = group_key.to_owned();
        let button_key = format!("recent-header-{group_key}");
        let mut btn = row()
            .key(button_key.clone())
            .role("button")
            .label(label.to_owned())
            .expanded(!collapsed)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(24.0)
            .pl(8.0)
            .pr(32.0)
            .gap(4.0)
            .center_y()
            .radius(6.0)
            .focus_inset(p)
            // Commit without `tx.instant()` so the chevron rotates smoothly over 150 ms (`CHEVRON`,
            // `recent-sessions.tsx:1222-1225`, `opencode#66265`).
            .on_press_tx(move |s: &mut App, _tx: &mut Tx| {
                recent_view::toggle_collapsed(s, &toggle_key);
            })
            // Track pointer hover on the heading button itself so hovering the sibling Group and
            // sort button keeps the heading label muted while keeping the chevron visible
            // (`packages/app/src/shell/titlebar/recent-sessions.tsx:1201`, `opencode#66265`).
            .on_hover_change({
                let key = button_key.clone();
                move |s: &mut App, inside: bool, tx: &mut Tx| {
                    tx.instant();
                    let slot = s.kernel.slots.get_mut(&HOVERED_HEADER);
                    if inside {
                        *slot = Some(key.clone());
                    } else if slot.as_deref() == Some(key.as_str()) {
                        *slot = None;
                    }
                }
            })
            .child(
                text(label.to_owned())
                    .font(UI_MED)
                    .color(
                        if s.kernel.slots.get(&HOVERED_HEADER).as_deref()
                            == Some(button_key.as_str())
                        {
                            p.text
                        } else {
                            p.muted
                        },
                    )
                    .shrink()
                    .truncate(),
            );
        if let Some(n) = count {
            btn = btn.child(text(n.to_string()).font(UI_SMALL).color(p.faint));
        }
        if let Some(m) = mark {
            let dot_color = if m == RecentStatus::Attention {
                p.warning
            } else {
                p.accent
            };
            btn = btn.child(
                el().key("group-dot")
                    .size(6.0, 6.0)
                    .radius(3.0)
                    .fill(dot_color)
                    .a11y_hidden(),
            );
        }
        // Under Consolidated the chevron shows with the pointer over the header or the keyboard's
        // focus on the header's button, on a 150 ms fade (`recent-sessions.tsx:1222-1225`,
        // `GroupHeader`'s `hoverReveal`, opencode#66265); otherwise it always shows.
        btn.child(if s.settings.navigation_prototype() {
            super::pinned_area::group_chevron(p, !collapsed, &button_key)
        } else {
            icon(&ic::FILL_TRIANGLE_DOWN, 14.0)
                .color(p.icon_muted)
                .rotate(if collapsed {
                    -std::f32::consts::FRAC_PI_2
                } else {
                    0.0
                })
                .mirror_in_rtl()
        })
    } else {
        row()
            .key(format!("recent-header-{group_key}"))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(24.0)
            .pl(8.0)
            .pr(32.0)
            .center_y()
            .child(
                text(label.to_owned())
                    .font(UI_MED)
                    .color(p.muted)
                    .shrink()
                    .truncate(),
            )
    };
    // Only the pointer lights the header (`group-hover/header`): the Group and sort button shows
    // for the header's hover or its own focus (`recent-sessions.tsx:1231`), not for focus on
    // the header's button.
    row()
        .key(format!("recent-head-row-{group_key}"))
        .w_full()
        .h(24.0)
        .center_y()
        .hover_group_pointer()
        .child(heading)
        .child(sliders)
}

struct GroupHeader {
    label: String,
    count: Option<usize>,
    collapsible: bool,
    collapsed: bool,
    mark: Option<RecentStatus>,
}
