use opencode_i18n::t;
use opencode_ui::focus::FocusExt;
use opencode_ui::tab::TabExt;
use rune::{Color, Drag, El, Phase, Tx, el, icon, row, text};
use rune_kit::shell::TabItemStatus;

use super::{App, INSTANT, Pal, UI, UI_MED, color_label, ic, project_or_dir, tint};
use crate::popup::{self, Item, Menu};
use crate::tabs::groups::{self as tg, Group, Kind, Mode, RenameEvent, drag};

pub(super) fn tab_row(
    s: &App,
    p: &Pal,
    g: &Group,
    t: &crate::tabs::Tab,
    tab_index: usize,
    nav_order: &[String],
    show_hints: bool,
) -> El {
    let uid = t.uid();
    let tkey = tg::tab_key(t);
    let draft = t.is_draft();
    let face = crate::view::tab_strip::face(s, t);
    let target = crate::view::tab_strip::target(s, t);
    let marked = s.kernel.slots.get(&crate::session_menu::MENUS).on.as_ref() == Some(&target);
    let active = !s.settings_open() && s.current_tab().as_deref() == Some(uid.as_str());
    let mark = crate::view::tab_strip::status(s, t);
    let shortcut = nav_order
        .iter()
        .position(|u| u == &uid)
        .filter(|&i| i < 9)
        .map(|i| i + 1);
    let avatar = match (draft, shortcut) {
        (true, Some(n)) => crate::view::tab_strip::draft_avatar(p, active, n, show_hints),
        (true, None) => icon(&crate::view::tab_strip::DRAFT_PENCIL, 16.0).color(if active {
            p.icon
        } else {
            p.icon_muted
        }),
        (false, _) => crate::icons::tab_badge(
            s,
            p,
            face.project,
            &project_or_dir(face.project, face.dir),
            shortcut,
            show_hints,
        ),
    };
    let title_el = match crate::session_menu_view::field(s, p, &target, UI_MED) {
        Some(field) => field,
        None => text(face.title.clone())
            .font(UI)
            .color(if active || mark.is_some() {
                p.text
            } else {
                p.muted
            })
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate_fade()
            .dir(rune::Direction::Auto),
    };
    let status_el = match mark {
        Some(TabItemStatus::Busy) => Some(session_view::style::tab_busy_glyph(
            crate::palette::kit(p),
            14.0,
        )),
        Some(TabItemStatus::Attention) => Some(
            el().key("attention")
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(p.warning)
                .a11y_hidden(),
        ),
        Some(TabItemStatus::Unread) if !active => Some(
            el().key("unread")
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(p.accent)
                .a11y_hidden(),
        ),
        Some(TabItemStatus::Failed) if !active => Some(
            el().key("failed")
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(p.danger)
                .a11y_hidden(),
        ),
        _ => None,
    };
    let close_uid = uid.clone();
    let close_btn = row()
        .key(format!("tg-close-{uid}"))
        .role("button")
        .label_static(t!("common.closeTab"))
        .focusable(true)
        .absolute(0.0, 0.0)
        .size(20.0, 20.0)
        .center()
        .radius(4.0)
        .focus_inset(p)
        .hover(p.hover)
        .press(p.pressed)
        .on_press_tx(move |s: &mut App, tx: &mut Tx| s.close_tab(&close_uid, tx))
        .child(icon(&ic::XMARK_SMALL, 14.0).color(p.icon_muted));
    // Status mark and close button share the same 20×20 slot (`tab-nav.css:1-8, 40-50`),
    // both positioned at (0, 0) so the hover close button never pushes the spinner aside.
    let mark_el = status_el.map(|m| {
        row()
            .key("mark")
            .absolute(0.0, 0.0)
            .size(20.0, 20.0)
            .center()
            .a11y_hidden()
            .group_opacity(1.0, 0.0)
            .child(m)
    });
    let tail = el()
        .key("tail")
        .size(20.0, 20.0)
        .children(mark_el)
        .child(session_view::style::hover_reveal(close_btn));

    let press_uid = uid.clone();
    let middle_uid = uid.clone();
    let dbl_target = target.clone();
    let hover_uid = uid.clone();
    let anchor_key = format!("tg-tab-{uid}");
    let hover_anchor = anchor_key.clone();
    let layout_key = format!("tab:{tkey}");
    let drag_tkey = tkey.clone();
    let drag_uid = uid.clone();
    let drag_gk = (g.kind != Kind::Ungrouped).then(|| g.key.clone());
    let drag_mid = g.manual_id().map(str::to_owned);

    let drag_st = &tg::state(s).drag;
    let combine = drag_st.combine_tab(&tkey);
    let dragging = drag_st.dragging_tab(&tkey);

    let mut slot = row()
        .key(anchor_key)
        .role("tab")
        .label(face.title.clone())
        .focus_selected(active)
        .w_full()
        .h(28.0)
        .pl(8.0)
        .pr(4.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .focus_inset(p)
        .fill(if active || dragging.is_some() {
            p.pressed
        } else if marked {
            p.hover
        } else {
            Color::TRANSPARENT
        })
        .hover(if active || dragging.is_some() || marked {
            Color::TRANSPARENT
        } else {
            p.hover
        })
        .hover_group()
        .hover_motion(INSTANT, INSTANT)
        .matched(format!("{}-{uid}", crate::view::tab_strip::MATCHED))
        .on_layout_tx(move |s: &mut App, r: [f32; 4], tx: &mut Tx| {
            tx.live_only();
            s.kernel
                .slots
                .untracked(&tg::LAYOUT)
                .rects
                .borrow_mut()
                .insert(layout_key.clone(), r);
        })
        .on_press_tx(move |s: &mut App, tx: &mut Tx| tg::tab_press(s, &press_uid, tx))
        .closable_tab(move |s: &mut App, tx: &mut Tx| s.close_tab(&middle_uid, tx))
        .on_double_press_tx(move |s: &mut App, tx: &mut Tx| {
            tx.instant();
            s.begin_rename(&dbl_target);
        })
        .on_hover_change(move |s: &mut App, inside, tx: &mut Tx| {
            if inside {
                s.prefetch_session(&hover_uid);
            }
            s.preview_hover_at(&hover_uid, &hover_anchor, inside, tx);
        })
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            tab_drag(
                s,
                &drag_tkey,
                &drag_uid,
                tab_index,
                drag_gk.clone(),
                drag_mid.clone(),
                d,
                tx,
            );
        })
        .child(el().size(16.0, 16.0).center().child(avatar))
        .child(title_el)
        .child(tail);

    if let Some((color, _)) = combine {
        let c = tint(color, p.dark);
        slot = slot.fill(c.bg).box_shadow(Pal::ring_in(c.rail));
    }
    if let Some((dy, lane)) = dragging {
        let dx = match lane {
            Some(drag::LaneShift::In) => 16.0,
            Some(drag::LaneShift::Out) => -16.0,
            None => 0.0,
        };
        slot = slot
            .raise()
            .opacity(0.92)
            .offset(dx, dy)
            .offset_motion(rune::Anim::INSTANT);
    } else {
        let shift = drag_st.tab_shift(&tkey);
        if shift != 0.0 {
            slot = slot.offset(0.0, shift);
        }
    }
    crate::session_menu::on(slot, target)
}

pub(super) fn open_group_menu(s: &mut App, key: &str, at: rune::PopupAnchor, tx: &mut Tx) {
    let items = tg::metas(s);
    let Some(g) = tg::groups(s, &items)
        .into_iter()
        .flatten()
        .find(|g| g.key == key)
    else {
        return;
    };
    let colors =
        tg::model::AUTO_COLORS
            .into_iter()
            .fold(Menu::new(t!("tabs.groups.color")), |m, c| {
                m.item(
                    Item::new(format!("color:{}", c.name()), color_label(c)).checked(c == g.color),
                )
            });
    let mut menu = Menu::new(g.name.clone())
        .min_width(192.0)
        .item(Item::new("rename", t!("common.rename")))
        .submenu("color", t!("tabs.groups.color"), colors);
    if g.manual_id().is_some() || !g.all.is_empty() {
        menu = menu.separator();
    }
    if g.manual_id().is_some() {
        menu = menu.item(Item::new("ungroup", t!("tabs.groups.ungroup")));
    }
    if !g.all.is_empty() {
        menu = menu.item(Item::new("close", t!("tabs.groups.closeGroup")));
    }
    tx.instant();
    let (key, name, manual) = (
        g.key.clone(),
        g.name.clone(),
        g.manual_id().map(str::to_owned),
    );
    popup::open(s, menu, at, tx, move |s: &mut App, picked, tx| {
        tx.instant();
        match picked {
            Some("rename") => tg::rename_step(
                s,
                RenameEvent::Start {
                    group: &key,
                    name: &name,
                },
                tx,
            ),
            Some("ungroup") => {
                if let Some(id) = &manual {
                    tg::ungroup(s, id);
                }
            }
            Some("close") => tg::close(s, &key, tx),
            Some(id) => {
                if let Some(c) = id
                    .strip_prefix("color:")
                    .and_then(|c| tg::model::Color::parse(Some(c)))
                {
                    tg::recolor(s, &key, c);
                }
            }
            None => {}
        }
    });
}

/// Builds a `drag::Event::Move` in the list's zoomed view-point coordinate space
/// (`packages/app/src/shell/titlebar/tab-groups-ui.tsx`: `moveEvent.clientY - listRect.top`).
/// `d.start_y` is element-local (`0..h`), whereas `on_layout_tx` rects and `d.window_point()`
/// share zoomed view points; `drag::step` computes `content_y = y - list_top` and compensates
/// `offset_y` for pre-slop and mid-drag scrolls via `press_top - list_top`.
fn drag_move(s: &App, d: &Drag, now: f64) -> drag::Event {
    let pt = d.window_point();
    let (geometry, list_top) = if tg::state(s).drag.needs_geometry(d.dx, d.dy) {
        let geom = measure_geometry(s);
        let top = geom.as_ref().map(|g| g.list_top);
        (geom, top)
    } else {
        (None, current_list_top(s))
    };
    drag::Event::Move {
        x: pt[0],
        y: pt[1],
        dx: d.dx,
        dy: d.dy,
        list_top,
        geometry,
        now,
    }
}

fn current_list_top(s: &App) -> Option<f32> {
    s.kernel
        .slots
        .untracked(&tg::LAYOUT)
        .rects
        .borrow()
        .get("list")
        .map(|r| r[1])
}

pub(super) fn header_drag(s: &mut App, key: &str, d: &mut Drag, tx: &mut Tx) {
    if !tg::state(s).filter.text.trim().is_empty() {
        return;
    }
    let now = *s.clock;
    let event = match d.phase {
        Phase::Down => drag::Event::Down {
            source: drag::Source::Group {
                group_key: key.to_owned(),
            },
            touch: session_view::style::touch_controls(),
            list_top: current_list_top(s),
        },
        Phase::Move => drag_move(s, d, now),
        Phase::Up if d.cancelled() => drag::Event::Cancel,
        Phase::Up => drag::Event::Up,
    };
    tg::drag_step(s, event, tx);
}

#[allow(clippy::too_many_arguments)]
fn tab_drag(
    s: &mut App,
    tkey: &str,
    uid: &str,
    tab_index: usize,
    group_key: Option<String>,
    manual_id: Option<String>,
    d: &mut Drag,
    tx: &mut Tx,
) {
    // Mouse-down selects tabs immediately on desktop (`ours.md` §5.8), before any drag starts.
    if d.phase == Phase::Down
        && !session_view::style::touch_controls()
        && s.current_tab().as_deref() != Some(uid)
    {
        s.select_tab(uid, tx);
    }
    if tg::handle_tab_tear(s, uid, tab_index, d, tx) {
        return;
    }
    if !tg::state(s).filter.text.trim().is_empty() {
        return;
    }
    let now = *s.clock;
    let event = match d.phase {
        Phase::Down => drag::Event::Down {
            source: drag::Source::Tab {
                tab_key: tkey.to_owned(),
                group_key,
                manual_id,
            },
            touch: session_view::style::touch_controls(),
            list_top: current_list_top(s),
        },
        Phase::Move => drag_move(s, d, now),
        Phase::Up if d.cancelled() => drag::Event::Cancel,
        Phase::Up => drag::Event::Up,
    };
    tg::drag_step(s, event, tx);
}

fn measure_geometry(s: &App) -> Option<drag::Geometry> {
    let items = tg::metas(s);
    let Some(groups) = tg::groups(s, &items) else {
        return None;
    };
    let rects = s.kernel.slots.untracked(&tg::LAYOUT).rects.borrow();
    let list_rect = rects.get("list").copied()?;
    let top = list_rect[1];
    let mut blocks = Vec::new();
    let mut rows = Vec::new();
    for g in &groups {
        let grouped = g.kind != Kind::Ungrouped;
        let mid = g.manual_id().map(str::to_owned);
        if let Some(sr) = rects.get(&format!("section:{}", g.key)) {
            if grouped {
                blocks.push(drag::Block::Group {
                    key: g.key.clone(),
                    manual_id: mid.clone(),
                    tabs: g.all.iter().map(|&i| items[i].key.clone()).collect(),
                    top: sr[1] - top,
                    bottom: sr[1] - top + sr[3],
                });
            } else {
                for &i in &g.visible {
                    let tk = &items[i].key;
                    if let Some(tr) = rects.get(&format!("tab:{tk}")) {
                        blocks.push(drag::Block::Tab {
                            key: tk.clone(),
                            top: tr[1] - top,
                            bottom: tr[1] - top + tr[3],
                        });
                    }
                }
            }
        }
        if grouped && let Some(hr) = rects.get(&format!("header:{}", g.key)) {
            rows.push(drag::StripRow::Header {
                group_key: g.key.clone(),
                manual_id: mid.clone(),
                color: g.color,
                collapsed: g.collapsed,
                first_tab: g.all.first().map(|&i| items[i].key.clone()),
                last_tab: g.all.last().map(|&i| items[i].key.clone()),
                top: hr[1] - top,
                bottom: hr[1] - top + hr[3],
            });
        }
        let vis_len = g.visible.len();
        for (pos, &i) in g.visible.iter().enumerate() {
            let tk = &items[i].key;
            if let Some(tr) = rects.get(&format!("tab:{tk}")) {
                rows.push(drag::StripRow::Tab {
                    tab_key: tk.clone(),
                    group_key: grouped.then(|| g.key.clone()),
                    manual_id: mid.clone(),
                    color: grouped.then_some(g.color),
                    is_last: pos + 1 == vis_len,
                    top: tr[1] - top,
                    bottom: tr[1] - top + tr[3],
                });
            }
        }
    }
    let next_color = tg::model::next_manual_color(&tg::state(s).doc.manual_groups);
    Some(drag::Geometry {
        list_left: list_rect[0],
        list_top: top,
        freeform: tg::effective_mode(s) == Mode::None,
        next_color: Some(next_color),
        blocks,
        rows,
    })
}
