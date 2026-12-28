use std::rc::Rc;

use opencode_i18n::t;
use opencode_ui::tab::TabExt;
use rune::{El, Tx, col, el};
use rune_kit::shell::{TabItem, TabItemStatus, TabOrientation, TabStrip};

use super::super::{pins, rows};
use super::{
    App, GroupHeader, Pal, ROW_GAP, ROW_H, RecentLine, SessionInfo, UI_MED, VISIBLE, group_header,
    ic, is_selected_session, key, partition, project_or_dir, recent_status, recent_view,
    section_title,
};
use crate::popup::{self, Item, Menu};
use crate::session_menu::preferences::{self, Kind};
use crate::session_menu::{Spot, Target};

/// Virtualized session list inside `recent-scroll` (using Rune's native `.virtual_rows`, matching
/// `inbox.rs`): windows against `recent-scroll` directly using real measured row heights and
/// scroll anchoring, avoiding nested `TabStrip` scrollers and their viewport-offset band bug.
pub(super) fn virtual_list(
    p: &Pal,
    list_key: &'static str,
    here: opencode_kit::servers::ServerKey,
    lines: Vec<RecentLine<GroupHeader>>,
    consolidated: bool,
    hide_avatars: bool,
    estimate: f32,
) -> El {
    let n = lines.len();
    let version = rows::recent_lines_version(&lines);
    let lines = Rc::new(lines);
    let (keys, built, pal) = (lines.clone(), lines.clone(), *p);
    col()
        .key(list_key)
        .role("tablist")
        .label(t!("sidebar.recent.section.recent"))
        .focus_group()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            n,
            estimate,
            move |_: &App, i| keys[i].key().into(),
            move |s: &App, i| {
                let above = rows::recent_space_above(&built, i);
                let child = match &built[i] {
                    RecentLine::Header { key, data } => group_header(s, &pal, key, data),
                    RecentLine::Session {
                        id,
                        pos,
                        size,
                        shortcut,
                    } => session_row(
                        s,
                        &pal,
                        &here,
                        id,
                        *pos,
                        *size,
                        *shortcut,
                        consolidated,
                        hide_avatars,
                    ),
                    RecentLine::More => {
                        rows::ghost_button(&pal, "recent-more", t!("sidebar.inbox.showMore"), false)
                            .on_press_tx(|s: &mut App, tx: &mut Tx| {
                                tx.instant();
                                s.project_state.recent.revealed += VISIBLE;
                            })
                    }
                };
                el().w_full().pt(above).child(child)
            },
        )
        .virtual_rows_version(version)
}

#[allow(clippy::too_many_arguments)]
fn session_row(
    s: &App,
    p: &Pal,
    here: &opencode_kit::servers::ServerKey,
    id: &str,
    pos: usize,
    size: usize,
    shortcut: Option<usize>,
    consolidated: bool,
    hide_avatars: bool,
) -> El {
    let Some(info) = s.session(id) else {
        return el().key(format!("t-{id}")).w_full().h(ROW_H);
    };
    let target = Target::on(here, id, Spot::Row);
    let muted = preferences::muted(here, id);
    let view = recent_view::current(s);
    let subtitle = (consolidated && !muted)
        .then(|| {
            recent_view::meta_label(
                view,
                recent_status(s, here, id),
                info.created,
                s.recent_page.time(info),
                s.now_minute_ms(),
            )
        })
        .flatten();
    let row_data = rows::RecentTabRow {
        info,
        pos,
        size,
        shortcut,
        active: is_selected_session(s, id),
        marked: s.kernel.slots.get(&crate::session_menu::MENUS).on.as_ref() == Some(&target),
        muted,
        raw_mark: status(s, id, false),
        mark: status(s, id, muted),
        subtitle,
        editor: crate::session_menu_view::field(s, p, &target, UI_MED),
        hide_avatar: hide_avatars,
        show_hints: crate::tab_hints::shown(s),
    };
    let (server, menu_id) = (here.clone(), id.to_owned());
    rows::recent_tab_row(
        s,
        p,
        row_data,
        move |s: &mut App, press: rune::PointerPress, tx: &mut Tx| {
            open_menu(s, &server, &menu_id, None, consolidated, press, tx)
        },
    )
}

/// Reorderable pinned rows in `Organize::Recent` (`TabStrip` handles drag reorder).
pub(super) fn pinned_strip(
    s: &App,
    p: &Pal,
    strip_key: &str,
    sessions: &[&SessionInfo],
    pins: Vec<String>,
    nav_order: &[String],
) -> El {
    let here = crate::servers::runtime::active(s).clone();
    let selected = match &*s.route {
        crate::Route::Session { id, server } if *server == here && !s.settings_open() => {
            Some(s.root_of(id).to_owned())
        }
        _ => None,
    };
    let show_hints = crate::tab_hints::shown(s);
    let items = sessions.iter().enumerate().map(|(index, info)| {
        let target = Target::on(&here, &info.id, Spot::Row);
        let muted = preferences::muted(&here, &info.id);
        let raw_mark = status(s, &info.id, false);
        let uid = crate::tabs::session_uid(&here, &info.id);
        let shortcut = nav_order
            .iter()
            .position(|u| u == &uid)
            .filter(|&i| i < 9)
            .map(|i| i + 1);
        let mut item = TabItem::new(info.id.as_str(), crate::tabs::tab_title(&info.title))
            .status(status(s, &info.id, muted))
            .closable(false)
            .marked(s.kernel.slots.get(&crate::session_menu::MENUS).on.as_ref() == Some(&target))
            .avatar(crate::icons::tab_badge(
                s,
                p,
                s.project_for_session(info),
                &info.title,
                shortcut,
                show_hints,
            ));
        if let Some(field) = crate::session_menu_view::field(s, p, &target, UI_MED) {
            item = item.editor(field);
        }
        let (id, server, count) = (info.id.clone(), here.clone(), sessions.len());
        item.decorate(move |slot, _| {
            let slot = if muted {
                pins::marked_slot(slot, pins::muted_mark(p), raw_mark)
            } else {
                slot
            };
            slot.non_closable_tab::<App>().on_secondary_press(
                move |s: &mut App, press: rune::PointerPress, tx: &mut Tx| {
                    open_menu(s, &server, &id, Some((index, count)), false, press, tx)
                },
            )
        })
    });
    let server = here.as_str().to_owned();
    let strip = TabStrip::new(strip_key, TabOrientation::Vertical)
        .words(crate::view::tab_strip::tab_words())
        .tabs(items)
        .active(selected.as_deref())
        .fill(p.bg_deep)
        .close_icon(&ic::XMARK_SMALL)
        .busy_indicator(|k| session_view::style::tab_busy_glyph(k, 14.0))
        .label(t!("sidebar.recent.pinned"))
        .on_select(|s: &mut App, id, tx| s.open(id, tx))
        .on_hover(|s: &mut App, id, inside, _| {
            if inside {
                s.prefetch_session(id);
            }
        })
        .select_on_drag_start(!session_view::style::touch_controls())
        .drag_state(&s.gestures.tab_drag, |s: &mut App| &mut s.gestures.tab_drag)
        .on_reorder(move |s: &mut App, r, _| {
            let visible: Vec<String> = pins.iter().map(|id| key(&server, id)).collect();
            s.project_state.recent.reorder(&visible, r.from, r.to);
        });
    let h = rune::memo::layout_with(&format!("{strip_key}-list"), |r| r[3])
        .unwrap_or(sessions.len() as f32 * (ROW_H + ROW_GAP));
    col()
        .key(format!("{strip_key}-box"))
        .w_full()
        .h(h)
        .child(strip.build(crate::palette::kit(p)))
}

/// A row's mark, as a side tab's (`useSessionTabAvatarState`); a muted session shows no unread
/// dot (`recentRowUnread`).
fn status(s: &App, id: &str, muted: bool) -> Option<TabItemStatus> {
    Some(match s.tab_status(id)? {
        crate::TabStatus::Busy => TabItemStatus::Busy,
        crate::TabStatus::Attention => TabItemStatus::Attention,
        crate::TabStatus::Unread if muted => return None,
        crate::TabStatus::Unread => TabItemStatus::Unread,
        crate::TabStatus::Failed => TabItemStatus::Failed,
    })
}

/// A row's menu (`RecentSessionTab`'s `menu`).
fn open_menu(
    s: &mut App,
    server: &opencode_kit::servers::ServerKey,
    id: &str,
    pinned: Option<(usize, usize)>,
    consolidated: bool,
    press: rune::PointerPress,
    tx: &mut Tx,
) {
    // `recent-sessions.tsx:1339-1372` (opencode#66576): Rename, Pin/Unpin, Mark read/unread, Mute,
    // Hide, (Move up/down when pinned), ---, Copy >, Export…, ---, Archive, Delete….
    crate::session_menu::hydrate(s);
    let target = Target::on(server, id, Spot::Row);
    let read = crate::session_menu::lines(s, &target)
        .into_iter()
        .find_map(|line| match line {
            crate::session_menu::Line::Item(i) if matches!(i.id, "read" | "unread") => {
                Some(Item::new(i.id, i.title))
            }
            _ => None,
        });
    let regenerating = s
        .kernel
        .slots
        .get(&crate::session_menu::MENUS)
        .generating(server, id);
    let subagent = crate::servers::runtime::with_server(s, server, |s| {
        s.session(id).is_some_and(|i| i.parent.is_some())
    })
    .unwrap_or(false);
    let copy_sub = crate::session_menu::copy::submenu(s, server, id);
    let mut menu = Menu::new(t!("command.category.session"))
        .item(Item::new("rename", t!("common.rename")).enabled(!regenerating))
        .item(
            Item::new("regenerate-title", t!("common.regenerateTitle"))
                .enabled(!subagent && !regenerating),
        );
    if consolidated {
        for line in crate::tabs::pins::menu_lines(s, server, id) {
            menu = match line {
                crate::session_menu::Line::Extra(i) => menu.item(i),
                crate::session_menu::Line::Sub {
                    id,
                    title,
                    menu: sub,
                } => menu.submenu(id, title, sub),
                crate::session_menu::Line::Sep => menu.separator(),
                crate::session_menu::Line::Item(i) => {
                    menu.item(Item::new(i.id, i.title).enabled(i.enabled).danger(i.danger))
                }
            };
        }
    } else {
        menu = match pinned {
            None => menu.item(Item::new("pin", t!("sidebar.recent.pin"))),
            Some(_) => menu.item(Item::new("unpin", t!("sidebar.recent.unpin"))),
        };
    }
    let muted = preferences::muted(server, id);
    menu = menu
        .items(read)
        .item(Item::new(
            "mute",
            if muted {
                t!("sidebar.recent.unmute")
            } else {
                t!("sidebar.recent.mute")
            },
        ))
        .item(Item::new("hide", t!("sidebar.recent.hide")));
    if !consolidated && let Some((at, count)) = pinned {
        menu = menu
            .separator()
            .item(Item::new("up", t!("sidebar.recent.moveUp")).enabled(at > 0))
            .item(Item::new("down", t!("sidebar.recent.moveDown")).enabled(at + 1 < count));
    }
    menu = menu.separator();
    if let Some(crate::session_menu::Line::Sub {
        id: sub_id,
        title,
        menu: sub,
    }) = copy_sub
    {
        menu = menu.submenu(sub_id, title, sub);
    }
    menu = menu
        .item(
            Item::new("export", format!("{}\u{2026}", t!("common.export")))
                .enabled(!s.exporting(server, id)),
        )
        .separator()
        .item(Item::new("archive", t!("common.archive")))
        .item(Item::new("delete", format!("{}\u{2026}", t!("common.delete"))).danger(true));
    s.finish_rename(true);
    s.kernel.slots.get_mut(&crate::session_menu::MENUS).on = Some(target.clone());
    tx.instant();
    let pin = key(server.as_str(), id);
    let (srv, sid) = (server.clone(), id.to_owned());
    popup::open(s, menu, press, tx, move |s: &mut App, picked, tx| {
        s.kernel.slots.get_mut(&crate::session_menu::MENUS).on = None;
        tx.instant();
        let Some(picked) = picked else { return };
        if consolidated && crate::tabs::pins::run_menu(s, &srv, &sid, picked) {
            return;
        }
        let visible = || pinned_keys(s);
        match picked {
            "pin" => s.project_state.recent.pin(pin),
            "unpin" => s.project_state.recent.unpin(&pin),
            dir @ ("up" | "down") => {
                let visible = visible();
                s.project_state.recent.shift(&visible, &pin, dir == "up");
            }
            "mute" => preferences::update(s, Kind::Muted, &target.server, &target.id, !muted),
            "hide" => preferences::update(s, Kind::Hidden, &target.server, &target.id, true),
            "archive" => {
                let id = target.id.clone();
                s.archive_session(&id, tx);
            }
            other => crate::session_menu::run(s, &target, other, tx),
        }
    });
}

/// The open draft and every other draft tab still holding content, newest first — matching
/// Inbox's `draft_ids` (`inbox.tsx` `drafts`, `opencode#65525`).
///
/// Official `packages/app/src/shell/titlebar/recent-sessions.tsx` has no drafts section because its
/// tab strip keeps draft tabs visible; in Rune's Recent / Consolidated List sidebar there is no tab
/// strip, so unsent drafts would otherwise be unreachable without blind `Ctrl+Tab` cycling.
pub(super) fn draft_tabs(s: &App) -> Vec<&crate::tabs::Tab> {
    crate::view::inbox::draft_ids(s)
        .into_iter()
        .filter_map(|id| s.tabs.iter().find(|t| t.is_draft() && t.id == id))
        .collect()
}

/// The Drafts group shown above Pinned and Recent while any draft is open or holds content.
pub(super) fn drafts_section(
    s: &App,
    p: &Pal,
    drafts: &[&crate::tabs::Tab],
    consolidated: bool,
    nav_order: &[String],
) -> El {
    col()
        .key("recent-drafts")
        .role("group")
        .label(t!("sidebar.inbox.section.drafts"))
        .w_full()
        .gap(8.0)
        .pb(10.0)
        .child(section_title(
            p,
            "recent-drafts-title",
            t!("sidebar.inbox.section.drafts"),
        ))
        .child(drafts_strip(s, p, drafts, consolidated, nav_order))
}

/// Vertical side-tab strip for unsent drafts: first non-empty line (or "New session") as title,
/// pencil/shortcut leading face, hover close button, and right-click Discard draft menu.
fn drafts_strip(
    s: &App,
    p: &Pal,
    drafts: &[&crate::tabs::Tab],
    consolidated: bool,
    nav_order: &[String],
) -> El {
    let here = crate::servers::runtime::active(s);
    let selected = match &*s.route {
        crate::Route::Draft(id) if !s.settings_open() => Some(id.as_str()),
        _ => None,
    };
    let show_hints = crate::tab_hints::shown(s);
    let view = recent_view::current(s);
    let items = drafts.iter().map(|tab| {
        let uid = tab.uid();
        let active_tab = selected == Some(uid.as_str());
        let shortcut = nav_order
            .iter()
            .position(|u| u == &uid)
            .filter(|&i| i < 9)
            .map(|i| i + 1);
        let title = crate::tabs::draft_title(s.draft_text(&tab.id).as_deref());
        let mut item = TabItem::new(uid.clone(), title).closable(true);
        item = match shortcut {
            Some(n) => item.avatar(crate::view::tab_strip::draft_avatar(
                p, active_tab, n, show_hints,
            )),
            None => item.icon(&crate::view::tab_strip::DRAFT_PENCIL),
        };
        if consolidated && view.metadata {
            let project = if tab.server == *here {
                s.project_at(&tab.directory)
            } else {
                s.checkout.project(&tab.server, &tab.id)
            };
            let name = project_or_dir(project, &tab.directory);
            if !name.is_empty() {
                item = item.subtitle(name);
            }
        }
        let menu_uid = uid;
        item.decorate(move |slot, _| {
            slot.on_secondary_press(move |s: &mut App, press: rune::PointerPress, tx: &mut Tx| {
                open_draft_menu(s, &menu_uid, press, tx)
            })
        })
    });
    let strip_key = "recent-draft-tabs";
    let strip = TabStrip::new(strip_key, TabOrientation::Vertical)
        .words(crate::view::tab_strip::tab_words())
        .tabs(items)
        .active(selected)
        .fill(p.bg_deep)
        .close_icon(&ic::XMARK_SMALL)
        .busy_indicator(|k| session_view::style::tab_busy_glyph(k, 14.0))
        .label(t!("sidebar.inbox.section.drafts"))
        .on_select(|s: &mut App, id, tx| s.select_tab(id, tx))
        .on_close(|s: &mut App, id, tx| s.close_tab(id, tx))
        .select_on_drag_start(!session_view::style::touch_controls());
    let row_h = if consolidated && view.metadata {
        48.0
    } else {
        31.0
    };
    let h = rune::memo::layout_with(&format!("{strip_key}-list"), |r| r[3])
        .unwrap_or(drafts.len() as f32 * row_h);
    col()
        .key(format!("{strip_key}-box"))
        .w_full()
        .h(h)
        .child(strip.build(crate::palette::kit(p)))
}

fn open_draft_menu(s: &mut App, uid: &str, press: rune::PointerPress, tx: &mut Tx) {
    let uid = uid.to_owned();
    tx.instant();
    popup::open(
        s,
        Menu::new(t!("sidebar.inbox.section.drafts"))
            .item(Item::new("discard", t!("sidebar.inbox.discardDraft"))),
        press,
        tx,
        move |s: &mut App, picked, tx| {
            if picked == Some("discard") {
                tx.instant();
                s.close_tab(&uid, tx);
            }
        },
    );
}

/// The pins the list shows, in order: the server's, unarchived.
fn pinned_keys(s: &App) -> Vec<String> {
    let here = crate::servers::runtime::active(s).as_str().to_owned();
    partition(s).0.iter().map(|i| key(&here, &i.id)).collect()
}
