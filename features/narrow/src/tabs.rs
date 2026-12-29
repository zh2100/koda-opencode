//! Narrow titlebar trigger and Inbox drawer (packages/app/src/shell/titlebar/titlebar.tsx).
//! Koda shares the sidebar's session list with the drawer, including archived sessions and drafts.

use opencode_i18n::t;
use rune::{El, Icon, TextStyle, Tx, col, el, icon, row, text};

/// `sessions-stack` (`packages/ui/src/icons/catalog.ts:393`, `titlebar.tsx:796,879`, `opencode#66594`).
static SESSIONS_STACK: Icon = Icon {
    name: "sessions-stack",
    view: 16.0,
    body: r#"<path d="M3.5 3.5H12.5M1.5 5.5V12.5H14.5V5.5H12.5H3.5H1.5Z" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};
use rune_theme_opencode::icons as ic;
use opencode_ui::focus::FocusExt;
use opencode_ui::palette::Pal;
use opencode_ui::style::{INSTANT, activity_ring};

use crate::host::{NarrowHost, NarrowTabStatus};
use crate::machine::TabsEvent;

/// The drawer's rows' 13 / 16 at 440.
const ROW: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);

pub const SHEET: &str = "narrow-tabs-sheet";

/// Toggles the narrow tabs drawer open or closed.
pub fn toggle_tabs_drawer(host: &mut dyn NarrowHost, tx: &mut Tx) {
    let open = !host.narrow_state().tabs.is_open();
    crate::tabs_drawer(host, TabsEvent::Changed { open }, tx);
}

fn press_new_session(host: &mut dyn NarrowHost, tx: &mut Tx) {
    host.new_session(tx);
    crate::tabs_drawer(host, TabsEvent::Close, tx);
}

fn press_home(host: &mut dyn NarrowHost, tx: &mut Tx) {
    if !host.is_home_route() {
        host.toggle_home(tx);
    }
    crate::tabs_drawer(host, TabsEvent::Close, tx);
}

fn press_settings(host: &mut dyn NarrowHost, tx: &mut Tx) {
    let now = host.clock();
    crate::tabs_drawer(host, TabsEvent::SettingsRequested { now }, tx);
}

fn press_help(host: &mut dyn NarrowHost, tx: &mut Tx) {
    crate::tabs_drawer(host, TabsEvent::Close, tx);
    harness_log::open_url(tx, "https://opencode.ai/desktop-feedback");
}

/// `mobile-tabs-trigger`: 28 tall, `px-2 gap-2`, 6 pt corners; the layer-02 wash under the
/// hover overlay while its drawer is open.
pub fn trigger<H: NarrowHost + 'static>(s: &H, p: &Pal) -> El {
    let tab = s.current_entry();
    let lead = match &tab {
        None => icon(&SESSIONS_STACK, 16.0).color(p.icon),
        Some(t) if t.is_draft => icon(&ic::EDIT, 16.0).color(p.icon),
        Some(t) => s.tab_avatar(p, &t.uid),
    };
    let title = match &tab {
        None => t!("home.title").to_owned(),
        Some(t) => t.title.clone(),
    };
    let busy = tab.as_ref().is_some_and(|t| !t.is_draft && t.status == Some(NarrowTabStatus::Busy));
    let open = s.narrow_state().tabs.is_open();
    let mut b = row()
        .key("narrow-tabs-trigger")
        .role("button")
        .label_static(t!("settings.general.row.interfaceMode.inbox"))
        .expanded(open)
        .h(28.0)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .focus_inset(p)
        .no_window_drag()
        .on_press_tx(|s: &mut H, tx: &mut Tx| toggle_tabs_drawer(s, tx))
        .children(open.then(|| wash(p.hover, 6.0)))
        .child(row().key("avatar").size(16.0, 16.0).center().child(lead))
        .child(text(title).key("title").font(ROW).color(p.text).truncate().grow(1.0).shrink().min_w(0.0))
        .children(busy.then(|| activity_ring(p)))
        .child(text(s.inbox_count().to_string()).key("count").font(ROW).color(p.muted));
    if open {
        b = b.fill(p.layer2);
    }
    b
}

/// The drawer's contents (`mobile-tabs-drawer`): 8 below the handle, its sections 8 apart.
pub fn drawer<H: NarrowHost + 'static>(s: &H, p: &Pal) -> El {
    let home = s.is_home_route();
    let new = button("narrow-tabs-new", None, &ic::PLUS, 16.0, t!("command.session.new"), p.text, p.icon)
        .focus_inset(p)
        .hover(p.layer2)
        .on_press_tx(|s: &mut H, tx: &mut Tx| press_new_session(s, tx));
    let mut home_row = button(
        "narrow-tabs-home",
        home.then_some(p.pressed),
        &SESSIONS_STACK,
        16.0,
        t!("home.title"),
        if home { p.text } else { p.faint },
        if home { p.icon } else { p.icon_faint },
    )
    .w_full()
    .focus_inset(p)
    .on_press_tx(|s: &mut H, tx: &mut Tx| press_home(s, tx));
    if home {
        home_row = home_row.fill(p.layer2);
    }
    let settings = button("narrow-tabs-settings", None, &ic::SETTINGS_GEAR, 14.0, t!("sidebar.settings"), p.faint, p.icon_faint)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .focus_inset(p)
        .hover(p.layer2)
        .on_press_tx(|s: &mut H, tx: &mut Tx| press_settings(s, tx));
    let help = button("narrow-tabs-help", None, &ic::HELP, 14.0, t!("sidebar.help"), p.faint, p.icon_faint)
        .focus_inset(p)
        .hover(p.layer2)
        .on_press_tx(|s: &mut H, tx: &mut Tx| press_help(s, tx));
    let hairline = s.chrome().hairline;
    col()
        .key("narrow-tabs-drawer")
        .w_full()
        .pt(8.0)
        .gap(8.0)
        .min_h(0.0)
        // Give the virtualized Inbox a bounded viewport; it owns its scroll and Working shelf.
        .shrink()
        .child(s.inbox_list(p))
        .child(new.w_full())
        .child(
            col()
                .key("narrow-tabs-foot")
                .w_full()
                .gap(4.0)
                .pt(8.0)
                .child(el().key("rule").pin(Some(0.0), Some(0.0), Some(0.0), None).h(hairline).fill(p.border_muted))
                .child(home_row)
                .child(row().key("narrow-tabs-utility").w_full().gap(4.0).center_y().child(settings).child(help)),
        )
}

/// A drawer button: 28 tall, `px-2 gap-2`, 6 pt corners, `glyph` at `size` and `label`.
fn button(key: &str, washed: Option<rune::Color>, glyph: &'static rune::Icon, size: f32, label: &str, ink: rune::Color, glyph_ink: rune::Color) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover_motion(INSTANT, INSTANT)
        .children(washed.map(|c| wash(c, 6.0)))
        .child(row().size(16.0, 16.0).center().child(icon(glyph, size).color(glyph_ink)))
        .child(text(label.to_owned()).font(ROW).color(ink).truncate().shrink().min_w(0.0))
}

/// `background: linear-gradient(over, over), base`'s overlay: the first child of an element
/// filled with `base`, under its content.
pub fn wash(over: rune::Color, radius: f32) -> El {
    el().key("wash").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(radius).fill(over)
}
