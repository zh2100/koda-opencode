use std::borrow::Cow;
use std::rc::Rc;

use rune::{Color, Direction, El, GrowthSpec, Span, Tx, col, el, row, text};

use super::{
    CODE_FONT, CODE_PL, CODE_PR, GUTTER_FONT, LINE_H, MAX_SHAPED_LINE_BYTES, OVERSIZED_BANNER_H,
    PAD_Y, SheetPal, VIRTUAL_LINES, ZoneContent, ZoneSpec, display_cols,
};
use crate::TimelineHost;
use crate::focus::FocusExt;
use crate::palette::Pal;
use crate::scroller::{Bar, GUTTER as BAR_GUTTER, native_bar, scroller};
use crate::style::{HOVER_FADE, INSTANT, UI, UI_MED, align_baseline, hover_none, readable};
use crate::tools::diff::{Side, expand_tabs, syntax};

pub(super) fn zone<S: TimelineHost>(
    s: &S,
    p: &Pal,
    sp: &SheetPal,
    spec: ZoneSpec<'_>,
    content: ZoneContent<'_>,
) -> El {
    let band_bg = if spec.is_error { sp.err_bg } else { sp.bg };
    let rail_bg = if spec.is_error {
        sp.err_gutter
    } else {
        sp.gutter
    };
    let rail_rule = if spec.is_error {
        sp.err_gutter_rule
    } else {
        sp.gutter_rule
    };
    let num_ink = if spec.is_error { p.danger } else { p.faint };
    let layout = LineLayout {
        dialog_w: spec.dialog_w,
        gutter_w: spec.gutter_w,
        hairline: spec.hairline,
        rail_bg,
        rail_rule,
        num_ink,
        lead_glyph: spec.lead_glyph,
    };

    let overflows_y = spec.natural_h - spec.max_h > 0.5;
    let copy_right = if overflows_y { BAR_GUTTER + 2.0 } else { 7.0 };
    let bg_right = if overflows_y {
        -(copy_right - BAR_GUTTER)
    } else {
        -copy_right
    };

    let copy_key = format!("copy-execute-{}-{}", spec.id, spec.part);
    let done = crate::copied::is_copied(s, &copy_key);
    let tip = if done {
        opencode_i18n::t!("ui.message.copied")
    } else {
        spec.copy_label
    };

    let rail_underlay = el()
        .key("rail-bg")
        .pin(Some(0.0), Some(0.0), None, Some(0.0))
        .w(spec.gutter_w)
        .fill(rail_bg)
        .inert()
        .child(
            el().pin(None, Some(0.0), Some(0.0), Some(0.0))
                .w(spec.hairline)
                .fill(rail_rule)
                .inert(),
        );

    let (top_banner, scroll_body, viewport_max_h, overflows_x, allow_triple) = match content {
        ZoneContent::Text { raw, lang, ink } => {
            let (rows, min_w) = build_lines::<S>(p, raw, lang, ink, layout);
            (None, rows, spec.max_h, min_w - spec.dialog_w > 0.5, true)
        }
        ZoneContent::Oversized {
            session,
            call_id,
            first,
            last,
            bytes,
        } => {
            let banner = oversized_banner::<S>(p, &session, &call_id, bytes, layout);
            let (rows, min_w) = build_oversized_preview(p, &first, &last, layout);
            let vp_h = (spec.max_h - OVERSIZED_BANNER_H).max(LINE_H + 2.0 * PAD_Y);
            (Some(banner), rows, vp_h, min_w - spec.dialog_w > 0.5, false)
        }
    };

    let mut viewport = col()
        .w_full()
        .max_h(viewport_max_h)
        .shrink()
        .min_h(0.0)
        .focusable(true)
        .tab_index(-1)
        .no_focus_ring()
        .role("region")
        .label_static(spec.region_label);

    if allow_triple {
        let (copy_key, copied) = (copy_key.clone(), spec.copy_text.to_owned());
        viewport = viewport.on_any_press(move |s: &mut S, btn, pe, tx| {
            let inside = (0.0..=pe.w).contains(&pe.x) && (0.0..=pe.h).contains(&pe.y);
            let on_copy_btn = pe.x >= pe.w - (copy_right + 26.0) && pe.y <= 32.0;
            let on_v_bar = overflows_y && pe.x >= pe.w - BAR_GUTTER;
            let on_h_bar = overflows_x && pe.y >= pe.h - BAR_GUTTER;
            if !inside || on_copy_btn || on_v_bar || on_h_bar {
                tx.live_only();
                return;
            }
            crate::copied::observe_zone_press(
                s,
                &copy_key,
                btn,
                [pe.window_x, pe.window_y],
                &copied,
                tx,
            );
        });
    }

    let scroll_key = format!("execute-scroll-{}-{}", spec.id, spec.part);
    let scrolled = scroller(scroll_key)
        .scroll_xy()
        .bar(Bar::Styled(native_bar(p)))
        .build::<S>(p, viewport, scroll_body);

    let copied = spec.copy_text.to_owned();
    let button = row()
        .key("copy")
        .role("button")
        .label(tip)
        .help(tip)
        .help_above()
        .help_open(done)
        .size(24.0, 24.0)
        .center()
        .radius(6.0)
        .focus_default(p)
        .hover_group_focus()
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT)
        .on_press_tx({
            let copy_key = copy_key.clone();
            move |s: &mut S, tx: &mut Tx| {
                tx.copy(copied.clone());
                crate::copied::mark_copied(s, copy_key.clone(), tx);
            }
        })
        .child(crate::copied::glyph(
            s,
            &copy_key,
            14.0,
            if done { p.success } else { p.icon_muted },
        ));

    let backdrop = el()
        .key("copy-bg")
        .pin(Some(-28.0), Some(-6.0), Some(bg_right), Some(-6.0))
        .clip_fade_linear(28.0, 0.0, 0.0, 6.0)
        .inert()
        .child(el().w_full().h_full().fill(band_bg));
    let idle = if done || hover_none() { 1.0 } else { 0.0 };
    let copy_holder = el()
        .key("copy-holder")
        .size(24.0, 24.0)
        .pin(None, Some(6.0), Some(copy_right), None)
        .group_opacity(idle, 1.0)
        .child(backdrop)
        .child(button);

    col()
        .key(spec.part)
        .dir(Direction::Ltr)
        .w_full()
        .fill(band_bg)
        .hover_group_focus()
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .child(rail_underlay)
        .children(top_banner)
        .child(scrolled)
        .child(copy_holder)
}

#[derive(Clone, Copy)]
struct LineLayout {
    dialog_w: f32,
    gutter_w: f32,
    hairline: f32,
    rail_bg: Color,
    rail_rule: Color,
    num_ink: Color,
    lead_glyph: Option<&'static str>,
}

#[derive(Clone, Copy)]
enum GutterMark {
    Glyph(&'static str),
    Number(usize),
    Blank,
}

#[derive(Clone, Copy)]
struct VisualRow {
    start: usize,
    end: usize,
    mark: GutterMark,
}

fn expand_visual_rows(raw: &str, lead_glyph: Option<&'static str>) -> (Vec<VisualRow>, usize) {
    let mut rows = Vec::new();
    let (mut max_cols, mut at) = (0usize, 0usize);
    for (phys_idx, line) in raw.split('\n').enumerate() {
        let line_end = at + line.len();
        let first_mark = match (phys_idx, lead_glyph) {
            (0, Some(g)) => GutterMark::Glyph(g),
            _ => GutterMark::Number(phys_idx + 1),
        };
        if line.len() <= MAX_SHAPED_LINE_BYTES {
            max_cols = max_cols.max(display_cols(line));
            rows.push(VisualRow {
                start: at,
                end: line_end,
                mark: first_mark,
            });
        } else {
            let mut cur = 0usize;
            while cur < line.len() {
                let next = line.floor_char_boundary((cur + MAX_SHAPED_LINE_BYTES).min(line.len()));
                let cut = if next > cur {
                    next
                } else {
                    line.ceil_char_boundary(cur + 1)
                };
                let chunk = &line[cur..cut];
                max_cols = max_cols.max(display_cols(chunk));
                let mark = if cur == 0 {
                    first_mark
                } else {
                    GutterMark::Glyph("↪")
                };
                rows.push(VisualRow {
                    start: at + cur,
                    end: at + cut,
                    mark,
                });
                cur = cut;
            }
        }
        at = line_end + 1;
    }
    (rows, max_cols)
}

fn gutter_cell(layout: LineLayout, mark: GutterMark) -> El {
    let label_str: Option<Cow<'static, str>> = match mark {
        GutterMark::Glyph(g) => Some(Cow::Borrowed(g)),
        GutterMark::Number(n) => Some(Cow::Owned(n.to_string())),
        GutterMark::Blank => None,
    };
    let mut cell = row()
        .key("g")
        .w(layout.gutter_w)
        .h(LINE_H)
        .pr(8.0)
        .justify_end()
        .center_y()
        .fill(layout.rail_bg)
        .sticky_left(0.0);
    if let Some(s) = label_str {
        cell = cell.child(align_baseline(
            text(s.into_owned()).font(GUTTER_FONT).color(layout.num_ink),
            CODE_FONT,
            GUTTER_FONT,
        ));
    }
    cell.child(
        el().pin(None, Some(0.0), Some(0.0), Some(0.0))
            .w(layout.hairline)
            .fill(layout.rail_rule)
            .inert(),
    )
}

fn shape_visual_row(
    p: &Pal,
    raw: &str,
    vrow: VisualRow,
    paint: Option<(&Side, &rune_kit::syntax::SyntaxTheme, usize)>,
    ink: Option<Color>,
    layout: LineLayout,
    idx: usize,
) -> El {
    let slice = &raw[vrow.start..vrow.end];
    let spans: Vec<Span> = match (ink, paint) {
        (None, Some((side, theme, limit))) if vrow.start < limit => {
            theme.spans(&side.within(vrow.start..vrow.end.min(limit)), 0)
        }
        _ => Vec::new(),
    };
    let (shown, spans) = expand_tabs(slice, spans);
    let base_ink = ink.unwrap_or(p.syntax.parameter);
    row()
        .key(format!("l-{idx}"))
        .h(LINE_H)
        .items_start()
        .child(gutter_cell(layout, vrow.mark))
        .child(
            row()
                .key("c")
                .h(LINE_H)
                .pl(CODE_PL)
                .pr(CODE_PR)
                .center_y()
                .child(readable(
                    p,
                    text(shown)
                        .font(CODE_FONT)
                        .color(base_ink)
                        .spans(spans)
                        .nowrap(),
                )),
        )
}

fn build_lines<S: TimelineHost>(
    p: &Pal,
    raw: &str,
    lang: Option<(&'static str, usize)>,
    ink: Option<Color>,
    layout: LineLayout,
) -> (El, f32) {
    let theme = syntax(p);
    let paint = lang.map(|(l, limit)| {
        let prefix = &raw[..raw.floor_char_boundary(limit.min(raw.len()))];
        (Side(rune_kit::syntax::highlight(Some(l), prefix)), limit)
    });

    let (vrows, max_cols) = expand_visual_rows(raw, layout.lead_glyph);
    let code_ch = rune::text::measure("0", &[], CODE_FONT, None).0;
    let min_w = layout
        .dialog_w
        .max(layout.gutter_w + CODE_PL + code_ch * max_cols as f32 + CODE_PR);
    let list = col()
        .key("rows")
        .dir(Direction::Ltr)
        .min_w(min_w)
        .py(PAD_Y)
        .selection_group(true);

    if vrows.len() <= VIRTUAL_LINES {
        let mut list = list;
        let paint_ref = paint.as_ref().map(|(side, limit)| (side, &theme, *limit));
        for (idx, &vrow) in vrows.iter().enumerate() {
            list = list.child(shape_visual_row(p, raw, vrow, paint_ref, ink, layout, idx));
        }
        return (list, min_w);
    }

    let (count, raw_rc, vrows, pal) = (vrows.len(), Rc::<str>::from(raw), Rc::new(vrows), *p);
    let version = (
        raw.len(),
        count,
        pal.theme,
        pal.generation,
        pal.dark,
        ink.is_some(),
    );
    let el = list
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            LINE_H,
            move |_: &S, idx| Cow::Owned(format!("l-{idx}")),
            move |_: &S, idx| {
                let paint_ref = paint.as_ref().map(|(side, limit)| (side, &theme, *limit));
                shape_visual_row(&pal, &raw_rc, vrows[idx], paint_ref, ink, layout, idx)
            },
        )
        .virtual_rows_version(version);
    (el, min_w)
}

fn oversized_banner<S: TimelineHost>(
    p: &Pal,
    session: &str,
    call_id: &str,
    bytes: usize,
    layout: LineLayout,
) -> El {
    let (session, call_id) = (session.to_owned(), call_id.to_owned());
    let save = opencode_i18n::t!("rune.scale.save");
    let notice = opencode_i18n::t!(
        "rune.scale.tooLarge",
        size = format!("{} B", opencode_i18n::integer(bytes as i64))
    );
    row()
        .key("oversized-banner")
        .w_full()
        .h(OVERSIZED_BANNER_H)
        .gap(8.0)
        .pl(layout.gutter_w + CODE_PL)
        .pr(CODE_PR + 24.0)
        .pt(4.0)
        .center_y()
        .child(text(notice).font(UI).color(p.muted))
        .child(
            row()
                .key("save-raw")
                .role("button")
                .focusable(true)
                .focus_default(p)
                .label_static(save)
                .px(8.0)
                .min_h(22.0)
                .center()
                .radius(5.0)
                .fill(p.layer2)
                .hover(p.hover)
                .on_press_tx(move |s: &mut S, tx| s.save_tool_output(&session, &call_id, tx))
                .child(text(save).font(UI_MED).color(p.text)),
        )
}

fn build_oversized_preview(p: &Pal, first: &str, last: &str, layout: LineLayout) -> (El, f32) {
    let (first_rows, c1) = expand_visual_rows(first, layout.lead_glyph);
    let (mut last_rows, c2) = expand_visual_rows(last, None);
    for (i, r) in last_rows.iter_mut().enumerate() {
        r.mark = if i == 0 {
            GutterMark::Blank
        } else {
            GutterMark::Glyph("↪")
        };
    }
    let code_ch = rune::text::measure("0", &[], CODE_FONT, None).0;
    let min_w = layout
        .dialog_w
        .max(layout.gutter_w + CODE_PL + code_ch * c1.max(c2).max(1) as f32 + CODE_PR);
    let mut rows = col()
        .key("rows")
        .dir(Direction::Ltr)
        .min_w(min_w)
        .py(PAD_Y)
        .selection_group(true);
    let mut idx = 0usize;
    for r in first_rows {
        rows = rows.child(shape_visual_row(p, first, r, None, None, layout, idx));
        idx += 1;
    }
    rows = rows.child(shape_visual_row(
        p,
        "…",
        VisualRow {
            start: 0,
            end: "…".len(),
            mark: GutterMark::Glyph("⋮"),
        },
        None,
        Some(p.faint),
        layout,
        idx,
    ));
    idx += 1;
    for r in last_rows {
        rows = rows.child(shape_visual_row(p, last, r, None, None, layout, idx));
        idx += 1;
    }
    (rows, min_w)
}
