use opencode_i18n::t;
use rune::{Tx, el};

use super::{App, Pal, group_colors, group_square};
use crate::popup::{self, Item, Menu};
use crate::session_menu::{Spot, Target};
use crate::tabs::pins::{self, PinColor, PinRef};

pub(super) fn open_pin_menu(s: &mut App, r: &PinRef, press: rune::PointerPress, tx: &mut Tx) {
    // `pinned-area.tsx:546-562` (opencode#66576, opencode#67499): Rename, PinMenuItems, Mark read/unread, ---, Copy >, Export…, ---, Close tab.
    crate::session_menu::hydrate(s);
    let target = Target::on(&r.server, &r.session_id, Spot::Row);
    let (server, id) = (r.server.clone(), r.session_id.clone());
    let pin = r.clone();
    let read = crate::servers::runtime::with_server(s, &server, |s| {
        crate::session_menu::lines(s, &target).into_iter().find(|line| {
            matches!(line, crate::session_menu::Line::Item(i) if matches!(i.id, "read" | "unread"))
        })
    })
    .flatten();
    let copy_sub = crate::servers::runtime::with_server(s, &server, |s| {
        crate::session_menu::copy::submenu(s, &server, &id)
    })
    .flatten();
    let known = copy_sub.is_some();
    let regenerating = s
        .kernel
        .slots
        .get(&crate::session_menu::MENUS)
        .generating(&server, &id);
    let subagent = crate::servers::runtime::with_server(s, &server, |s| {
        s.session(&id).is_some_and(|i| i.parent.is_some())
    })
    .unwrap_or(false);
    let mut lines = vec![
        crate::session_menu::Line::Extra(
            Item::new("rename", t!("common.rename")).enabled(!regenerating),
        ),
        crate::session_menu::Line::Extra(
            Item::new("regenerate-title", t!("common.regenerateTitle"))
                .enabled(known && !subagent && !regenerating),
        ),
    ];
    lines.extend(pins::menu_lines(s, &server, &id));
    if let Some(read_line) = read {
        lines.push(read_line);
    }
    lines.push(crate::session_menu::Line::Sep);
    if let Some(sub) = copy_sub {
        lines.push(sub);
    }
    lines.push(crate::session_menu::Line::Extra(
        Item::new("export", format!("{}\u{2026}", t!("common.export")))
            .enabled(known && !s.exporting(&server, &id)),
    ));
    lines.push(crate::session_menu::Line::Sep);
    lines.push(crate::session_menu::Line::Extra(Item::new(
        "close",
        t!("common.closeTab"),
    )));
    let menu = crate::session_menu::menu(&lines);
    s.kernel.slots.get_mut(&crate::session_menu::MENUS).on = Some(target.clone());
    tx.instant();
    popup::open(s, menu, press, tx, move |s: &mut App, picked, tx| {
        s.kernel.slots.get_mut(&crate::session_menu::MENUS).on = None;
        tx.instant();
        match picked {
            Some("rename") => crate::session_menu::rename_dialog::open(s, &target),
            Some("close") => pins::close(s, &pin, tx),
            Some(action @ ("regenerate-title" | "export" | "read" | "unread")) => {
                crate::session_menu::run(s, &target, action, tx)
            }
            Some(action) if action.starts_with("copy:") => {
                crate::session_menu::run(s, &target, action, tx)
            }
            Some(menu_id) => {
                pins::run_menu(s, &server, &id, menu_id);
            }
            None => {}
        }
    });
}

pub(super) fn open_group_menu(
    s: &mut App,
    group_id: &str,
    at: rune::PopupAnchor,
    align: rune::Align,
    tx: &mut Tx,
) {
    let Some(g) = pins::state(s)
        .doc
        .groups()
        .find(|g| g.id == group_id)
        .cloned()
    else {
        return;
    };
    // `GroupEditor` (`pinned-area.tsx:449-489`): the group's name in a bare field, its square
    // before it, then its colours as a radio list, then Ungroup and Unpin, 192 wide (`w-48`).
    let (lead_id, edit_id, rows_id, color_id, id) = (
        g.id.clone(),
        g.id.clone(),
        g.id.clone(),
        g.id.clone(),
        g.id.clone(),
    );
    let lead = move |s: &App, p: &Pal| {
        let color = pins::state(s)
            .doc
            .groups()
            .find(|g| g.id == lead_id)
            .map(|g| g.color);
        color.map_or_else(el, |c| group_square(c, p.dark))
    };
    let rename = move |s: &mut App, name: &str, _: &mut Tx| {
        pins::update(s, |d| d.rename_group(&edit_id, name.to_owned()))
    };
    // A colour is a radio row: it recolours the group and the menu stays open.
    let recolor = move |s: &mut App, choice: &str, _: &mut Tx| {
        if let Some(c) = choice
            .strip_prefix("color:")
            .and_then(|c| PinColor::parse(Some(c)))
        {
            pins::update(s, |d| d.recolor_group(&color_id, c));
        }
    };
    let rows = move |s: &App| {
        let current = pins::state(s)
            .doc
            .groups()
            .find(|g| g.id == rows_id)
            .map(|g| g.color);
        let menu = Menu::new(t!("tabs.groups.color"))
            .width(192.0)
            .align(align)
            .separator();
        pins::AUTO_COLORS
            .into_iter()
            .fold(menu, |m, c| {
                let ((lf, le, _), (df, de, _)) = (group_colors(c, false), group_colors(c, true));
                m.item(
                    Item::new(format!("color:{}", c.name()), c.label())
                        .swatch([lf, le], [df, de])
                        .radio(Some(c) == current),
                )
            })
            .separator()
            .item(Item::new("ungroup", t!("tabs.groups.ungroup")))
            .item(Item::new("unpin-group", t!("navigation.group.unpin")))
    };
    tx.instant();
    popup::open_with_field(
        s,
        t!("tabs.groups.name.placeholder"),
        &g.name,
        lead,
        rename,
        recolor,
        rows,
        at,
        tx,
        move |s: &mut App, picked, tx| {
            tx.instant();
            match picked {
                Some("ungroup") => pins::update(s, |d| d.ungroup(&id)),
                Some("unpin-group") => pins::update(s, |d| d.unpin_group(&id)),
                _ => {}
            }
        },
    );
}
