use super::*;

/// `packages/app/src/pages/new-session/new-session-view.tsx`: keep the centered stack and
/// quarter-height anchor. Koda's more compact mark leaves 48 pt above the composer.
/// `width`: the panel's width last frame.
pub(crate) fn draft_page(s: &App, p: &Pal, width: f32) -> El {
    // A server that refused our credentials or runs an incompatible version covers the draft
    // (`new-session/route.tsx:42-102`); one that's away leaves it mounted and editable.
    if let Route::Draft(id) = &*s.route
        && let Some(tab) = s.tab(id)
        && let Some(cover) = super::server_unavailable::cover(&tab.server)
    {
        return col().key("draft").grow(1.0).w_full().child(super::server_unavailable::panel(p, cover, &tab.server, Some(id)));
    }
    // The wordmark's top is 25.375% down the panel, under the 48 pt header;
    // before the first layout, flex shares put it near there.
    let above_h = rune::memo::layout_with("draft", |r| r[3]).map(|h| (0.25375 * h - 48.0).max(0.0));
    let egg = s.kernel.slots.untracked(&crate::egg::EGG).live.is_some();
    let composer = crate::egg::view::composer_part(s, composer(s, p).max_w(880.0));
    let composer = if egg { composer.paint_order(1) } else { composer };
    let tray = crate::egg::view::composer_part(s, super::draft_location::location(s, p, width));
    let wrap = col().key("draft-composer").w_full().mt(48.0).gap(4.0).child(composer).child(tray).children(crate::egg::view::front(s));
    let after = crate::plugin_host::draft_composer_after_slots(s, p);
    let content = col()
        .key("draft-content")
        .w_full()
        .max_w(880.0)
        .child(crate::egg::view::wordmark(s, width, above_h.map(|a| 48.0 + a), p.dark, |scale| brand(p, scale)))
        .child(crate::egg::view::composer_wrap(s, wrap))
        .children((!after.is_empty()).then(|| col().key("plugin-draft-composer-after").w_full().mt(12.0).gap(8.0).children(after)));
    let above = match above_h {
        Some(h) => el().key("above").h(h).shrink(),
        None => el().key("above").grow(0.3),
    };
    col()
        .key("draft")
        .grow(1.0)
        .w_full()
        .children(crate::egg::view::under(s).into_iter().flatten())
        .child(row().key("header").h(48.0).pl(14.0).center_y().window_drag().child(collapsed_slot(s)))
        .child(above)
        .child(col().key("draft-column").w_full().px(24.0).center().child(content))
        .child(el().key("below").grow(0.7))
        .children(s.diag.debug.then(|| status_bar(s, p, None)))
        .children(super::home::tip::new_session(s, p))
        .children(crate::egg::view::over(s, p))
}

fn brand(p: &Pal, scale: f32) -> El {
    // The four outlines share a 180 x 52 view box. Keep the counters transparent on
    // every background and avoid font substitution and platform-specific metrics.
    static LETTERS: std::sync::LazyLock<rune::Area> = std::sync::LazyLock::new(|| {
        let path = rune::Path::from_svg(concat!(
            "M0 1H13V21L31 1H47L25 25L48 51H31L13 30V51H0Z ",
            "M67 12C79 12 88 20.5 88 32S79 52 67 52S46 43.5 46 32S55 12 67 12Z ",
            "M67 23C61.9 23 58.5 26.7 58.5 32S61.9 41 67 41S75.5 37.3 75.5 32S72.1 23 67 23Z ",
            "M121 0H133V51H121V47C118.5 50.3 114.5 52 109 52C98.5 52 91 43.6 91 32S98.5 12 109 12 ",
            "C114.5 12 118.5 13.8 121 17Z M112 23C107 23 103.5 26.8 103.5 32S107 41 112 41 ",
            "C117.3 41 121 37.2 121 32S117.3 23 112 23Z ",
            "M168 13H180V51H168V47C165 50.3 161 52 155.5 52C145 52 137 43.6 137 32S145 12 155.5 12 ",
            "C161 12 165 13.7 168 17Z M158.5 23C153.5 23 149.5 26.8 149.5 32S153.5 41 158.5 41 ",
            "C164 41 167.5 37.2 167.5 32S164 23 158.5 23Z",
        ));
        rune::Area::new(&path, rune::FillRule::EvenOdd)
    });
    let ink = if p.forced {
        p.text
    } else {
        // The two brand inks have equal contrast at a relative luminance of about 0.235.
        let color = if p.bg_base.luminance() < 0.235 { "#E8EAF0" } else { "#353B4A" };
        rune::color::hex(color).unwrap_or(p.text)
    };
    let letters = rune::Shape::new().view_box(180.0, 52.0).fill_area(&LETTERS, ink);
    row()
        .dir(rune::Direction::Ltr)
        .role("img")
        .label("Koda")
        .center_y()
        .gap(18.0 * scale)
        .child(el().size(72.0 * scale, 72.0 * scale).pixels_fit(crate::app_menu::brand_pixels(), rune::SurfaceFit::Fit))
        .child(el().size(180.0 * scale, 52.0 * scale).shape(letters))
}
