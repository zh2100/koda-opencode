//! Settings › About. Keep the app name and running version together, as in
//! packages/desktop/src/main/desktop-menu-actions.ts (`app.about`). Koda also
//! exposes the source branch and the bundled third-party notices here.

pub mod notices;

use opencode_i18n::t;
use opencode_ui::focus::FocusExt;
use opencode_ui::palette::Pal;
use rune::{Align, Cursor, El, Link, LinkPaint, SurfaceFit, TextStyle, Tx, col, el, row, text};

pub use self::notices::{NoticesState, close as close_notices, dialog as notices_dialog};
use crate::host::SettingsHost;

const TITLE: TextStyle = TextStyle::new(24.0, 600.0).lh(32.0).tracking(-0.4);
const BODY: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0).tracking(-0.04);
const KODA_GITHUB_URL: &str = "https://github.com/zh2100/koda-opencode/tree/koda-v2.0-workspace";

fn version_button<H: SettingsHost + 'static>(s: &H, p: &Pal) -> El {
    let label = t!("settings.about.version", version = s.about_version());
    let copied = s.is_copied("settings-about-version");
    let hint = if copied { t!("common.copied") } else { t!("ui.message.copy") };
    let copy = label.clone();
    row()
        .key("settings-about-version")
        .role("button")
        .label(hint)
        .help(hint)
        .help_above()
        .help_open(copied)
        .h(24.0)
        .px(6.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_group_focus()
        .hover(p.layer2)
        .focus_default(p)
        .on_press_tx(move |s: &mut H, tx: &mut Tx| {
            tx.copy(copy.clone());
            s.mark_copied("settings-about-version", tx);
        })
        .child(text(label).font(BODY).color(p.muted).group_color(p.text))
}

pub fn view<H: SettingsHost + 'static>(s: &H, p: &Pal) -> El {
    let logo = s.about_logo().map(|pixels| {
        el().key("settings-about-logo").size(80.0, 80.0).pixels_fit(pixels, SurfaceFit::Fit)
    });
    let source = crate::link::<H>(p, "settings-about-koda-github", KODA_GITHUB_URL, KODA_GITHUB_URL)
        .dir(rune::Direction::Ltr)
        .w_full()
        .wrap()
        .wrap_anywhere()
        .align(Align::Center);
    let title = t!("settings.about.notices.title");
    let notices = text(title)
        .key("settings-about-notices")
        .font(BODY)
        .color(p.accent)
        .link(
            Link::new(0..title.len(), "notices")
                .role("button")
                .label(title)
                .hover(LinkPaint::new().color(p.accent_hover)),
        )
        .on_link(|s: &mut H, _: &str, tx: &mut Tx| notices::open(s, tx));

    col()
        .key("settings-about")
        .w_full()
        .px(24.0)
        .items_center()
        .child(
            col()
                .key("settings-about-content")
                .w_full()
                .max_w(560.0)
                .py(56.0)
                .gap(24.0)
                .items_center()
                .child(
                    col()
                        .key("settings-about-intro")
                        .items_center()
                        .gap(6.0)
                        .children(logo)
                        .child(text("Koda").font(TITLE).color(p.text))
                        .child(version_button(s, p)),
                )
                .child(
                    col()
                        .key("settings-about-source")
                        .w_full()
                        .items_center()
                        .gap(4.0)
                        .child(text(t!("rune.settings.about.koda.github")).font(BODY).color(p.muted))
                        .child(source),
                )
                .child(text(t!("rune.settings.about.koda.support", name = "zh2100")).font(BODY).color(p.text))
                .child(notices),
        )
}
