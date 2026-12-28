//! Grouped side tabs view (`packages/app/src/shell/titlebar/tab-groups-ui.tsx`, `tab-groups.css`,
//! #64407): inline filter + grouping menu (`controls`), collapsible colored group headers, RTL-safe
//! colored rails, direct tab rows (no shared-`TabDragState` cross-group bleed, no 0-height first-frame
//! collapse), full 4-intent drag indicators/shifts, and horizontal tear-out support.

mod tabs;
use tabs::{header_drag, open_group_menu, tab_row};

use rune_kit::shell::TabOrientation;

use super::*;
use crate::popup::{self, Item, Menu, MenuButton as _};
use crate::tabs::groups::{self as tg, Color as Hue, Group, Kind, Mode, RenameEvent, drag};
use opencode_i18n::t;

const CHIP: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0).tracking(-0.04);
const COUNT: TextStyle = TextStyle::new(11.0, 400.0).lh(16.0);
const MENU_TRIGGER: &str = "tab-groups-menu";

struct Tint {
    bg: Color,
    fg: Color,
    border: Color,
    rail: Color,
}

fn tint(c: Hue, dark: bool) -> Tint {
    use rune::{oklch, oklcha};
    let (h, bd, fd, bl, fl) = match c {
        Hue::Blue => (254.0, 0.056, 0.068, 0.032, 0.105),
        Hue::Cyan => (206.0, 0.046, 0.06, 0.028, 0.092),
        Hue::Green => (158.0, 0.044, 0.058, 0.028, 0.095),
        Hue::Orange => (56.0, 0.045, 0.062, 0.03, 0.1),
        Hue::Purple => (292.0, 0.056, 0.068, 0.032, 0.105),
        Hue::Pink => (350.0, 0.05, 0.064, 0.03, 0.102),
        Hue::Gray if dark => {
            return Tint {
                bg: oklch(0.248, 0.006, 260.0),
                fg: oklch(0.855, 0.008, 260.0),
                border: oklcha(0.35, 0.008, 260.0, 0.5),
                rail: oklcha(0.64, 0.01, 260.0, 0.78),
            };
        }
        Hue::Gray => {
            return Tint {
                bg: oklch(0.942, 0.004, 260.0),
                fg: oklch(0.39, 0.008, 260.0),
                border: oklcha(0.865, 0.006, 260.0, 0.72),
                rail: oklcha(0.54, 0.01, 260.0, 0.78),
            };
        }
    };
    if dark {
        Tint {
            bg: oklch(0.252, bd, h),
            fg: oklch(0.875, fd, h),
            border: oklcha(0.36, bd * 1.3, h, 0.5),
            rail: oklcha(0.65, fd * 1.45, h, 0.78),
        }
    } else {
        Tint {
            bg: oklch(0.942, bl, h),
            fg: oklch(0.39, fl, h),
            border: oklcha(0.865, bl * 1.55, h, 0.72),
            rail: oklcha(0.55, fl, h, 0.78),
        }
    }
}

fn color_label(c: Hue) -> &'static str {
    match c {
        Hue::Blue => t!("tabs.groups.color.blue"),
        Hue::Green => t!("tabs.groups.color.green"),
        Hue::Orange => t!("tabs.groups.color.orange"),
        Hue::Purple => t!("tabs.groups.color.purple"),
        Hue::Pink => t!("tabs.groups.color.pink"),
        Hue::Cyan => t!("tabs.groups.color.cyan"),
        Hue::Gray => t!("tabs.groups.color.gray"),
    }
}

/// Filter field and automatic grouping menu above the side tabs (`VerticalTabGroupsControls`).
pub(super) fn controls(s: &App, p: &Pal) -> El {
    let st = tg::state(s);
    let placeholder = t!("tabs.groups.filter.placeholder");
    let input = session_view::style::field(&st.filter, UI)
        .key("tab-groups-filter-input")
        .label(placeholder)
        .spellcheck(false)
        .single_line()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .color(p.text)
        .placeholder(placeholder, p.faint)
        .caret(p.text, p.selection)
        .selection_style(p.field_selection)
        .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&tg::TAB_GROUPS).filter)
        .on_input_key(|s: &mut App, ev, tx| {
            if ev.key != Key::Escape {
                return false;
            }
            tx.instant();
            let filter = &mut s.kernel.slots.get_mut(&tg::TAB_GROUPS).filter;
            if filter.text.is_empty() {
                tx.blur();
            } else {
                *filter = rune::TextEdit::new("");
                filter.focused = true;
            }
            true
        });
    let mut field = row()
        .key("tab-groups-filter")
        .w_full()
        .h(28.0)
        .pl(8.0)
        .pr(4.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(if st.filter.focused {
            p.layer2
        } else {
            p.layer1
        })
        .hover(p.layer2)
        .child(icon(&ic::MAGNIFYING_GLASS, 16.0).color(p.icon_muted))
        .child(input);
    if !st.filter.text.is_empty() {
        field = field.child(
            super::super::home::projects::icon_button(
                p,
                "tab-groups-filter-clear",
                t!("common.clear"),
                &ic::CLOSE,
                false,
            )
            .on_press_tx(|s: &mut App, tx: &mut Tx| {
                tx.instant();
                let filter = &mut s.kernel.slots.get_mut(&tg::TAB_GROUPS).filter;
                *filter = rune::TextEdit::new("");
                filter.focused = true;
                tx.focus("tab-groups-filter-input", false);
            }),
        );
    }
    let open = s.popup.open_at(MENU_TRIGGER);
    let menu = super::super::home::projects::icon_button(
        p,
        MENU_TRIGGER,
        t!("tabs.groups.menu"),
        &ic::OUTLINE_SLIDERS,
        open,
    )
    .menu_button(MENU_TRIGGER, open_grouping_menu);
    let menu = if open {
        menu
    } else {
        menu.help(t!("tabs.groups.menu"))
    };
    row()
        .key("tab-groups-controls")
        .w_full()
        .my(10.0)
        .child(field.child(menu))
}

fn open_grouping_menu(s: &mut App, tx: &mut Tx) {
    let mode = tg::state(s).doc.mode;
    let label = |m: Mode| match m {
        Mode::None => t!("tabs.groups.mode.none"),
        Mode::Server => t!("tabs.groups.mode.server"),
        Mode::Project => t!("tabs.groups.mode.project"),
    };
    let mut menu = Mode::ALL.into_iter().fold(
        Menu::new(t!("tabs.groups.menu"))
            .min_width(168.0)
            .gap(4.0)
            .group(t!("tabs.groups.groupBy")),
        |m, x| m.item(Item::new(format!("mode:{}", x.name()), label(x)).checked(x == mode)),
    );
    if tg::effective_mode(s) == Mode::None {
        menu = menu
            .separator()
            .item(Item::new("new", t!("tabs.groups.new")).icon(&ic::PLUS));
    }
    tx.instant();
    popup::open_drawn(
        s,
        menu,
        MENU_TRIGGER.to_owned(),
        tx,
        |s: &mut App, picked, tx| {
            tx.instant();
            match picked {
                Some("new") => tg::create(s, None),
                Some(id) => {
                    if let Some(m) = id.strip_prefix("mode:").map(|m| Mode::parse(Some(m))) {
                        tg::set_mode(s, m);
                    }
                }
                None => {}
            }
        },
    );
}

/// Grouped side tabs list; falls back to the plain `tab_strip` when ungrouped and unfiltered.
pub(super) fn list(s: &App, p: &Pal) -> El {
    let items = tg::metas(s);
    let Some(groups) = tg::groups(s, &items) else {
        return crate::view::tab_strip::tab_strip(
            s,
            p,
            "tabs",
            TabOrientation::Vertical,
            None,
            None,
        );
    };
    // Share the exact visible-order helper with `App::nav_order()` without recomputing `metas`
    // and `groups` a second time.
    let shortcuts = tg::visible_uids_from(s, &groups);
    let show_hints = crate::tab_hints::shown(s);
    let st = tg::state(s);
    let mut sections =
        col()
            .key("tab-groups")
            .w_full()
            .on_layout_tx(|s: &mut App, r: [f32; 4], tx: &mut Tx| {
                tx.live_only();
                s.kernel
                    .slots
                    .untracked(&tg::LAYOUT)
                    .rects
                    .borrow_mut()
                    .insert("list".into(), r);
                s.strip_laid_out(r);
            });
    for (n, g) in groups.iter().enumerate() {
        sections = sections.child(section(s, p, g, n == 0, &shortcuts, show_hints));
    }
    if let Some(drag::Indicator::Line {
        visual_y,
        indented,
        color,
        ..
    }) = st.drag.indicator()
    {
        let line_color = color.map_or(p.interactive, |c| tint(c, p.dark).rail);
        let inset = if *indented { 16.0 } else { 0.0 };
        sections = sections.child(
            el().key("tab-groups-drop")
                .pin(Some(inset), Some(*visual_y - 1.0), Some(0.0), None)
                .h(2.0)
                .radius(1.0)
                .fill(line_color)
                .raise()
                .a11y_hidden(),
        );
    }
    let viewport = col().grow(1.0).shrink().min_h(0.0).focus_inset(p);
    session_view::scroller::scroller("tab-groups-scroll").build::<App>(p, viewport, sections)
}

fn section(s: &App, p: &Pal, g: &Group, first: bool, nav_order: &[String], show_hints: bool) -> El {
    let key = g.key.clone();
    let layout_key = format!("section:{key}");
    let grouped = g.kind != Kind::Ungrouped;
    let mut c = col()
        .key(format!("tg-{key}"))
        .w_full()
        .gap(2.0)
        .on_layout_tx(move |s: &mut App, r: [f32; 4], tx: &mut Tx| {
            tx.live_only();
            s.kernel
                .slots
                .untracked(&tg::LAYOUT)
                .rects
                .borrow_mut()
                .insert(layout_key.clone(), r);
        });
    if grouped {
        c = c.role("group").label(g.name.clone());
    }
    if grouped && !first {
        c = c.mt(4.0);
    }
    if grouped {
        c = c.child(header(s, p, g));
    }
    if !g.visible.is_empty() {
        let mut rows = col()
            .key(format!("tg-rows-{key}"))
            .role("tablist")
            .label(if grouped {
                g.name.clone()
            } else {
                t!("settings.general.row.interfaceMode.side").to_owned()
            })
            .w_full()
            .gap(2.0);
        for &idx in &g.visible {
            if let Some(tab) = s.tabs.get(idx) {
                rows = rows.child(tab_row(s, p, g, tab, idx, nav_order, show_hints));
            }
        }
        c = if grouped {
            // Logical start rail (`pin(Some(8.0), ...)`) so RTL mirrors automatically.
            let rail = el()
                .key("rail")
                .pin(Some(8.0), Some(3.0), None, Some(5.0))
                .w(1.5)
                .radius(1.0)
                .fill(tint(g.color, p.dark).rail)
                .a11y_hidden();
            c.child(col().key("items").w_full().pl(16.0).child(rail).child(rows))
        } else {
            c.child(rows)
        };
    }
    let drag_st = &tg::state(s).drag;
    if let Some(dy) = drag_st.dragging_group(&key) {
        return c
            .raise()
            .opacity(0.9)
            .offset(0.0, dy)
            .offset_motion(rune::Anim::INSTANT);
    }
    let shift = drag_st.group_shift(&key);
    if shift != 0.0 {
        c = c.offset(0.0, shift);
    }
    c
}

fn header(s: &App, p: &Pal, g: &Group) -> El {
    let ink = tint(g.color, p.dark);
    let st = tg::state(s);
    let label_el: El = match st.rename.editing(&g.key) {
        Some(edit) => session_view::style::field(edit, CHIP)
            .key("tab-group-name")
            .label(t!("tabs.groups.name.placeholder"))
            .single_line()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .color(ink.fg)
            .placeholder(
                if g.default_name.is_empty() {
                    t!("tabs.groups.name.placeholder").to_owned()
                } else {
                    g.default_name.clone()
                },
                p.faint,
            )
            .caret(ink.fg, p.selection)
            .selection_style(p.field_selection)
            .on_edit(|s: &mut App| {
                let st = s.kernel.slots.get_mut(&tg::TAB_GROUPS);
                match &mut st.rename {
                    tg::Rename::Arming { field, .. } | tg::Rename::Editing { field, .. } => field,
                    tg::Rename::Idle => &mut st.scratch,
                }
            })
            .on_input_change(|s: &mut App, tx: &mut Tx| tg::rename_step(s, RenameEvent::Typed, tx))
            .on_input_key(|s: &mut App, ev, tx| {
                if !matches!(ev.key, Key::Escape | Key::Enter) {
                    return false;
                }
                tg::rename_step(s, RenameEvent::Done, tx);
                tx.blur();
                true
            }),
        None => text(g.name.clone())
            .font(CHIP)
            .color(ink.fg)
            .shrink()
            .truncate()
            .dir(rune::Direction::Auto),
    };
    let chip = row()
        .key("chip")
        .h(20.0)
        .px(7.5)
        .radius(5.0)
        .fill(ink.bg)
        .border(1.0, ink.border)
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(label_el);
    let count = g.all.len();
    let collapsed = g.collapsed;
    let chevron = icon(&ic::CHEVRON_DOWN, 16.0)
        .key("chevron")
        .color(p.icon_muted)
        .rotate(if collapsed {
            -std::f32::consts::FRAC_PI_2
        } else {
            0.0
        })
        .mirror_in_rtl();
    let (press_key, drag_key, layout_key) =
        (g.key.clone(), g.key.clone(), format!("header:{}", g.key));
    let a11y_label = if collapsed && count > 0 {
        format!("{} ({count})", g.name)
    } else {
        g.name.clone()
    };
    let mut toggle = row()
        .key("toggle")
        .role("button")
        .label(a11y_label)
        .expanded(!collapsed)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .focus_inset(p)
        .on_press_tx(move |s: &mut App, tx: &mut Tx| tg::header_press(s, &press_key, tx))
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| header_drag(s, &drag_key, d, tx))
        .child(chip);
    if collapsed && count > 0 {
        toggle = toggle.child(
            text(count.to_string())
                .key("count")
                .font(COUNT)
                .color(p.faint),
        );
    }
    toggle = toggle.child(spacer()).child(if collapsed {
        chevron
    } else {
        chevron.group_opacity(0.0, 1.0)
    });
    let menu_key = format!("tg-menu-{}", g.key);
    let open = s.popup.open_at(&menu_key);
    let (trigger_key, group_key, ctx_key) = (menu_key.clone(), g.key.clone(), g.key.clone());
    let dots = super::super::home::projects::icon_button(
        p,
        &menu_key,
        t!("common.moreOptions"),
        &ic::OUTLINE_DOTS,
        open,
    )
    .menu_button(menu_key.clone(), move |s: &mut App, tx: &mut Tx| {
        open_group_menu(s, &group_key, trigger_key.clone().into(), tx)
    });
    let joining = st.drag.join_group_key() == Some(g.key.as_str());
    let mut head = row()
        .key(format!("tg-head-{}", g.key))
        .w_full()
        .h(26.0)
        .pr(4.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .hover_group()
        .on_layout_tx(move |s: &mut App, r: [f32; 4], tx: &mut Tx| {
            tx.live_only();
            s.kernel
                .slots
                .untracked(&tg::LAYOUT)
                .rects
                .borrow_mut()
                .insert(layout_key.clone(), r);
        })
        .on_secondary_press(move |s: &mut App, press: rune::PointerPress, tx: &mut Tx| {
            open_group_menu(s, &ctx_key, press.into(), tx)
        })
        .child(toggle)
        .child(if open {
            dots
        } else {
            session_view::style::hover_reveal(dots)
        });
    if joining {
        head = head.fill(ink.bg).box_shadow(Pal::ring_in(ink.rail));
    }
    let shift = st.drag.header_shift(&g.key);
    if shift != 0.0 {
        head = head.offset(0.0, shift);
    }
    head
}

rune_register::register!(crate::scenes::SCENE_LIST: crate::scenes::Scene = [
    // Experimental Tab groups: side tabs grouped by project.
    ("sidebar-tab-groups-project", |s| {
        crate::scenes::open_scene(s);
        s.finish_stream();
        crate::scenes::side_tabs(s);
        s.settings.sidebar_organize = crate::settings::Organize::List;
        s.settings.tab_groups = Some(true);
        tg::set_mode(s, Mode::Project);
    }),
    // Experimental Tab groups: side tabs with two colored manual groups + ungrouped tabs.
    ("sidebar-tab-groups-manual", |s| {
        crate::scenes::open_scene(s);
        s.finish_stream();
        crate::scenes::side_tabs(s);
        s.settings.sidebar_organize = crate::settings::Organize::List;
        s.settings.tab_groups = Some(true);
        let keys: Vec<String> = s.tabs.iter().map(tg::tab_key).collect();
        tg::update(s, |d| {
            d.mode = Mode::None;
            d.manual_groups = vec![
                tg::ManualGroup { id: "mg1".into(), name: "Frontend".into(), color: Hue::Blue },
                tg::ManualGroup { id: "mg2".into(), name: "Backend".into(), color: Hue::Green },
            ];
            if let Some(k) = keys.first() { d.manual_assignments.insert(k.clone(), "mg1".into()); }
            if let Some(k) = keys.get(1) { d.manual_assignments.insert(k.clone(), "mg1".into()); }
            if let Some(k) = keys.get(2) { d.manual_assignments.insert(k.clone(), "mg2".into()); }
            if let Some(k) = keys.get(3) { d.manual_assignments.insert(k.clone(), "mg2".into()); }
        });
    }),
]);
