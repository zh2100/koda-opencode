//! Execute's View code sheet (`ExecuteDetails`): an Editor Sheet (`10 pt` corners, `38 pt` header
//! with exception-only status, continuous `36 pt` left gutter rail with `1, 2…` on code, `↪` on
//! split >4 KB continuation chunks, and `→` / `!` on output/error, horizontal scroll, independent
//! per-zone scrolling, top-right hover-reveal copy icon with soft backdrop, and passive
//! triple-click-to-copy). Escape or a click outside closes it.

mod zone;
use zone::zone;

use opencode_kit::model::{Message, Part, ToolStatus};
use rune::{Color, Cx, El, Shadow, TextStyle, Transition, Tx, col, el, icon, row, text};

use super::Call;
use super::log::Excerpt;
use crate::TimelineHost;
use crate::focus::FocusExt;
use crate::palette::{Elevate as _, Pal};
use crate::scroller::border_width;
use crate::style::{CODE, INSTANT, activity_ring_sized};

const RADIUS: f32 = 10.0;
const HEADER_H: f32 = 38.0;
const GUTTER_MIN_W: f32 = 36.0;
const LINE_H: f32 = 22.0;
const PAD_Y: f32 = 7.0;
const OVERSIZED_BANNER_H: f32 = 28.0;
const CODE_PL: f32 = 14.0;
const CODE_PR: f32 = 38.0;

const MAX_JSON_FORMAT_BYTES: usize = 256 * 1024;
const MAX_SYNTAX_BYTES: usize = 64 * 1024;
const MAX_SHAPED_LINE_BYTES: usize = 4096;
const VIRTUAL_LINES: usize = 120;

const TITLE_FONT: TextStyle = TextStyle::new(13.5, 530.0).lh(18.0).tracking(-0.08);
const STATUS_FONT: TextStyle = TextStyle::new(12.0, 530.0).lh(16.0);
const CODE_FONT: TextStyle = CODE.lh(LINE_H);
const GUTTER_FONT: TextStyle = TextStyle::new(12.0, 440.0).mono().lh(LINE_H);

/// The key in [`TimelineHost::expanded`] that holds the dialog open on call `id` of `session`.
pub fn key(session: &str, id: &str) -> String {
    format!("execute-details:{session}:{id}")
}

/// What the dialog shows, read from the call.
struct Details {
    id: String,
    code: String,
    output: String,
    error: Option<String>,
    status: ToolStatus,
}

/// Calibrated Editor Sheet surface tokens across Default (`oc-2`) and custom themes. Every zone
/// and gutter fill is resolved opaque so `sticky_left` rails and hover copy backdrops never bleed.
struct SheetPal {
    scrim: Color,
    bg: Color,
    gutter: Color,
    gutter_rule: Color,
    err_bg: Color,
    err_gutter: Color,
    err_gutter_rule: Color,
    elevation: [Shadow; 4],
}

impl SheetPal {
    fn new(p: &Pal) -> Self {
        let hex = |s: &str, fb: Color| rune::color::hex(s).unwrap_or(fb);
        let drop = |y: f32, blur: f32, spread: f32, color: Color| Shadow {
            y,
            blur,
            spread,
            color,
            ..Shadow::default()
        };
        if p.theme > 0 || p.forced {
            let mixer = if p.dark { Color::WHITE } else { Color::BLACK };
            let bg = p.code_bg;
            let gutter = crate::palette::over(bg, mixer, 0.035);
            let gutter_rule = opencode_ui::palette::flat(
                if p.forced { p.border } else { p.border_muted },
                gutter,
            );
            let err_bg = opencode_ui::palette::over(bg, p.danger, if p.dark { 0.10 } else { 0.06 });
            let err_gutter =
                opencode_ui::palette::over(err_bg, p.danger, if p.dark { 0.08 } else { 0.06 });
            let err_rule = p.danger_border.alpha(if p.forced { 0.80 } else { 0.40 });
            return Self {
                scrim: p.scrim.alpha((p.scrim.a * 0.65).clamp(0.18, 0.45)),
                bg,
                gutter,
                gutter_rule,
                err_bg,
                err_gutter,
                err_gutter_rule: opencode_ui::palette::flat(err_rule, err_gutter),
                elevation: p.overlay,
            };
        }
        if p.dark {
            let (bg, gutter, err_bg) = (
                hex("#141416", p.code_bg),
                hex("#19191c", p.layer1),
                hex("#221213", p.danger_bg),
            );
            let err_gutter = opencode_ui::palette::over(err_bg, hex("#b4282d", p.danger), 0.10);
            Self {
                scrim: Color::BLACK.alpha(0.38),
                bg,
                gutter,
                gutter_rule: opencode_ui::palette::flat(p.border_muted, gutter),
                err_bg,
                err_gutter,
                err_gutter_rule: opencode_ui::palette::flat(
                    p.danger_border.alpha(0.38),
                    err_gutter,
                ),
                elevation: [
                    drop(18.0, 40.0, 0.0, Color::BLACK.alpha(0.52)),
                    drop(4.0, 10.0, 0.0, Color::BLACK.alpha(0.38)),
                    drop(0.0, 0.0, 0.5, Color::WHITE.alpha(0.14)),
                    drop(-0.5, 0.0, 0.0, Color::WHITE.alpha(0.08)),
                ],
            }
        } else {
            let (bg, gutter, err_bg) = (
                hex("#ffffff", p.bg_base),
                hex("#f5f5f7", p.layer1),
                hex("#fdf3f2", p.danger_bg),
            );
            let err_gutter = opencode_ui::palette::over(err_bg, hex("#b4282d", p.danger), 0.10);
            Self {
                scrim: Color::BLACK.alpha(0.20),
                bg,
                gutter,
                gutter_rule: opencode_ui::palette::flat(p.border_muted, gutter),
                err_bg,
                err_gutter,
                err_gutter_rule: opencode_ui::palette::flat(
                    p.danger_border.alpha(0.55),
                    err_gutter,
                ),
                elevation: [
                    drop(18.0, 38.0, 0.0, Color::BLACK.alpha(0.11)),
                    drop(4.0, 10.0, 0.0, Color::BLACK.alpha(0.07)),
                    drop(0.0, 0.0, 0.5, Color::BLACK.alpha(0.11)),
                    Shadow::default(),
                ],
            }
        }
    }
}

/// Independent per-zone scroll height budgets inside `max_dialog_h`.
///
/// When only Code is present (`second_natural` is `None`), Code gets the full body budget.
/// When one zone fits within half of the available body height, it takes its exact natural height
/// and the sibling gets all remaining height (`avail - short`) with no artificial cap, avoiding
/// any height jump when a running script finishes with a short result. Only when both zones exceed
/// `half` do they split `avail` evenly.
fn zone_height_budget(
    max_dialog_h: f32,
    hairline: f32,
    code_natural: f32,
    second_natural: Option<f32>,
) -> (f32, f32) {
    let min_zone = LINE_H + 2.0 * PAD_Y;
    let Some(on) = second_natural else {
        return ((max_dialog_h - HEADER_H - hairline).max(min_zone), 0.0);
    };
    let avail = (max_dialog_h - HEADER_H - 2.0 * hairline).max(2.0 * min_zone);
    let half = (avail * 0.5).floor();
    if code_natural <= half {
        (code_natural, (avail - code_natural).max(min_zone))
    } else if on <= half {
        ((avail - on).max(min_zone), on)
    } else {
        (half, avail - half)
    }
}

/// Counts `(physical_lines, visual_rows)` in `raw`, splitting any physical line longer than
/// [`MAX_SHAPED_LINE_BYTES`] on UTF-8 char boundaries so oversized single-line payloads wrap into
/// readable continuation rows without dropping bytes.
fn line_counts(raw: &str) -> (usize, usize) {
    let (mut phys, mut vis) = (0usize, 0usize);
    for line in raw.split('\n') {
        phys += 1;
        if line.len() <= MAX_SHAPED_LINE_BYTES {
            vis += 1;
        } else {
            let mut cur = 0;
            while cur < line.len() {
                let next = line.floor_char_boundary((cur + MAX_SHAPED_LINE_BYTES).min(line.len()));
                cur = if next > cur {
                    next
                } else {
                    line.ceil_char_boundary(cur + 1)
                };
                vis += 1;
            }
        }
    }
    (phys, vis)
}

/// Monospace display columns for `s` (`\t` = 2 spaces, East Asian Wide / Emoji = 2 cols,
/// combining / variation selectors = 0 cols, other chars = 1 col) so UTF-8 text never inflates
/// horizontal scroll width by 2–4×.
fn display_cols(s: &str) -> usize {
    if s.is_ascii() {
        return s.len() + s.bytes().filter(|&b| b == b'\t').count();
    }
    let mut cols = 0usize;
    for ch in s.chars() {
        cols += match ch {
            '\t' => 2,
            '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{200B}'..='\u{200F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}' => 0,
            '\u{1100}'..='\u{115F}'
            | '\u{2E80}'..='\u{303E}'
            | '\u{3041}'..='\u{33BF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{A4CF}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE10}'..='\u{FE19}'
            | '\u{FE30}'..='\u{FE6F}'
            | '\u{FF01}'..='\u{FF60}'
            | '\u{FFE0}'..='\u{FFE6}'
            | '\u{1F300}'..='\u{1FAFF}'
            | '\u{20000}'..='\u{3FFFF}' => 2,
            _ => 1,
        };
    }
    cols
}

/// The open dialog, over the whole window: a scrim, and the Editor Sheet dialog.
pub fn overlay<S: TimelineHost>(s: &S, p: &Pal, cx: &Cx<S>) -> Vec<El> {
    let Some(open) = s
        .expanded()
        .iter()
        .find(|k| k.starts_with("execute-details:"))
        .cloned()
    else {
        return Vec::new();
    };
    let Some((session, id)) = open.trim_start_matches("execute-details:").split_once(':') else {
        return Vec::new();
    };
    let Some(d) = s.with_transcript(session, |t| find(t, id)).flatten() else {
        return Vec::new();
    };
    let [win_w, win_h] = cx.layout_size("window").unwrap_or([1280.0, 820.0]);
    let size = crate::dialog::DialogSize::Large;
    let (w, max_dialog_h) = (size.width(win_w), size.height(win_h));
    let (sp, hairline) = (SheetPal::new(p), border_width(0.5));
    let close = move |s: &mut S| {
        s.expanded_mut()
            .retain(|k| !k.starts_with("execute-details:"))
    };

    let (formatted_out, json_bytes) =
        if d.error.is_none() && !d.output.is_empty() && d.output.len() <= MAX_JSON_FORMAT_BYTES {
            format_execute_output(&d.output)
        } else {
            (String::new(), None)
        };
    let shown_out = if formatted_out.is_empty() {
        d.output.as_str()
    } else {
        formatted_out.as_str()
    };

    let natural_rows_h = |vis_rows: usize| 2.0 * PAD_Y + vis_rows as f32 * LINE_H;
    let (code_phys, code_vis) = line_counts(&d.code);
    let code_natural = natural_rows_h(code_vis);

    let (second_phys, second_natural) = match &d.error {
        Some(e) => {
            let (phys, vis) = line_counts(e);
            (phys, Some(natural_rows_h(vis)))
        }
        None if !shown_out.is_empty() => match Excerpt::new(shown_out) {
            Excerpt::Whole(t) => {
                let (phys, vis) = line_counts(t);
                (phys, Some(natural_rows_h(vis)))
            }
            Excerpt::Ends { first, last, .. } => {
                let (_, vis_first) = line_counts(first);
                let (_, vis_last) = line_counts(last);
                (
                    1,
                    Some(OVERSIZED_BANNER_H + natural_rows_h(vis_first + 1 + vis_last)),
                )
            }
        },
        None => (0, None),
    };

    // One shared gutter width across Code and Output/Error (`>= 36 pt`) so the vertical divider
    // runs in a single unbroken column from header to bottom edge.
    let digits = code_phys.max(second_phys).to_string().len();
    let gutter_ch = rune::text::measure("0", &[], GUTTER_FONT, None).0;
    let gutter_w = (12.0 + gutter_ch * digits.max(1) as f32).max(GUTTER_MIN_W);

    let (code_max_h, out_max_h) =
        zone_height_budget(max_dialog_h, hairline, code_natural, second_natural);

    // The clip goes on a child: on the card it would clip the card's own shadow too.
    let mut body = col()
        .w_full()
        .shrink()
        .min_h(0.0)
        .clip_rounded(RADIUS)
        .child(build_header(p, &sp, &d, close))
        .child(el().key("head-rule").w_full().h(hairline).fill(p.border))
        .child(zone(
            s,
            p,
            &sp,
            ZoneSpec {
                dialog_w: w,
                max_h: code_max_h,
                natural_h: code_natural,
                gutter_w,
                hairline,
                id: &d.id,
                part: "code",
                region_label: opencode_i18n::t!("ui.tool.execute.code"),
                copy_text: &d.code,
                copy_label: opencode_i18n::t!("ui.tool.execute.copyCode"),
                lead_glyph: None,
                is_error: false,
            },
            ZoneContent::Text {
                raw: &d.code,
                lang: (d.code.len() <= MAX_SYNTAX_BYTES).then_some(("js", d.code.len())),
                ink: None,
            },
        ));

    if let Some((err, nat_h)) = d.error.as_ref().zip(second_natural) {
        body = body
            .child(el().key("zone-rule").w_full().h(hairline).fill(p.border))
            .child(zone(
                s,
                p,
                &sp,
                ZoneSpec {
                    dialog_w: w,
                    max_h: out_max_h,
                    natural_h: nat_h,
                    gutter_w,
                    hairline,
                    id: &d.id,
                    part: "error",
                    region_label: opencode_i18n::t!("ui.tool.execute.error"),
                    copy_text: err,
                    copy_label: opencode_i18n::t!("ui.toolErrorCard.copyError"),
                    lead_glyph: Some("!"),
                    is_error: true,
                },
                ZoneContent::Text {
                    raw: err,
                    lang: None,
                    ink: Some(p.danger),
                },
            ));
    } else if let Some(nat_h) = second_natural {
        let content = match Excerpt::new(shown_out) {
            Excerpt::Whole(whole) => {
                let short_scalar = json_bytes.is_none() && second_phys <= 2 && whole.len() <= 64;
                let lang = json_bytes
                    .filter(|&n| n <= MAX_SYNTAX_BYTES)
                    .map(|n| ("json", n));
                ZoneContent::Text {
                    raw: whole,
                    lang,
                    ink: short_scalar.then_some(p.term_fg),
                }
            }
            Excerpt::Ends { first, last, bytes } => ZoneContent::Oversized {
                session: session.to_owned(),
                call_id: id.to_owned(),
                first: first.to_owned(),
                last: last.to_owned(),
                bytes,
            },
        };
        body = body
            .child(el().key("zone-rule").w_full().h(hairline).fill(p.border))
            .child(zone(
                s,
                p,
                &sp,
                ZoneSpec {
                    dialog_w: w,
                    max_h: out_max_h,
                    natural_h: nat_h,
                    gutter_w,
                    hairline,
                    id: &d.id,
                    part: "output",
                    region_label: opencode_i18n::t!("ui.tool.execute.output"),
                    copy_text: shown_out,
                    copy_label: opencode_i18n::t!("ui.tool.execute.copyOutput"),
                    lead_glyph: Some("→"),
                    is_error: false,
                },
                content,
            ));
    }

    let sheet = col()
        .key("execute-dialog")
        .role("dialog")
        .label_static(opencode_i18n::t!("ui.tool.execute"))
        .w(w)
        .max_h(max_dialog_h)
        .radius(RADIUS)
        .fill(sp.bg)
        .elevate(sp.elevation)
        .transition(Transition::none())
        .modal(true, close)
        .child(body);

    let scrim = el()
        .key("execute-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(sp.scrim)
        .transition(Transition::none());
    let modal = col()
        .key("execute-modal")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_center()
        .pt(size.top(win_h))
        .transition(Transition::none())
        .child(sheet)
        .raise();
    vec![scrim, modal]
}

fn build_header<S: TimelineHost>(
    p: &Pal,
    sp: &SheetPal,
    d: &Details,
    close: impl Fn(&mut S) + 'static,
) -> El {
    let exception = if d.error.is_some() {
        Some(
            row()
                .key("status-failed")
                .gap(5.0)
                .center_y()
                .child(el().size(6.0, 6.0).radius(3.0).fill(p.danger))
                .child(
                    text(opencode_i18n::t!("ui.toolErrorCard.failed"))
                        .font(STATUS_FONT)
                        .color(p.danger),
                ),
        )
    } else if matches!(d.status, ToolStatus::Running | ToolStatus::Pending) {
        Some(
            row()
                .key("status-running")
                .gap(5.0)
                .center_y()
                .child(activity_ring_sized(p, 13.0))
                .child(
                    text(opencode_i18n::t!("ui.tool.execute.running"))
                        .font(STATUS_FONT)
                        .color(p.muted),
                ),
        )
    } else {
        None
    };

    row()
        .key("header")
        .w_full()
        .h(HEADER_H)
        .pl(12.0)
        .pr(9.0)
        .gap(8.0)
        .center_y()
        .fill(sp.gutter)
        .child(
            text(opencode_i18n::t!("ui.tool.execute"))
                .key("title")
                .font(TITLE_FONT)
                .color(p.text),
        )
        .children(exception)
        .child(el().grow(1.0))
        .child(
            row()
                .key("close")
                .role("button")
                .label_static(opencode_i18n::t!("ui.common.close"))
                .help(opencode_i18n::t!("ui.common.close"))
                .size(20.0, 20.0)
                .center()
                .radius(4.0)
                .focus_default(p)
                .hover_group_focus()
                .hover(p.hover)
                .press(p.pressed)
                .hover_motion(INSTANT, INSTANT)
                .on_press_tx(move |s: &mut S, tx: &mut Tx| {
                    tx.instant();
                    close(s);
                })
                .child(
                    icon(&rune_theme_opencode::icons::CLOSE, 16.0)
                        .color(p.icon_muted)
                        .group_color(p.icon),
                ),
        )
}

struct ZoneSpec<'a> {
    dialog_w: f32,
    max_h: f32,
    natural_h: f32,
    gutter_w: f32,
    hairline: f32,
    id: &'a str,
    part: &'static str,
    region_label: &'static str,
    copy_text: &'a str,
    copy_label: &'static str,
    lead_glyph: Option<&'static str>,
    is_error: bool,
}

enum ZoneContent<'a> {
    Text {
        raw: &'a str,
        lang: Option<(&'static str, usize)>,
        ink: Option<Color>,
    },
    Oversized {
        session: String,
        call_id: String,
        first: String,
        last: String,
        bytes: usize,
    },
}

/// Pretty-prints compact JSON results from Code Mode `execute` output while preserving any
/// trailing `Warnings:` / `Logs:` section (`packages/util/src/execute-output.ts`), returning
/// the byte length of the JSON prefix when valid JSON was formatted.
fn format_execute_output(output: &str) -> (String, Option<usize>) {
    let split_at = output
        .find("\n\nWarnings:\n")
        .into_iter()
        .chain(output.find("\n\nLogs:\n"))
        .min();
    let (result, rest) = match split_at {
        Some(at) => (&output[..at], Some(output[at..].trim())),
        None => (output, None),
    };
    let pretty = (result.starts_with('{') || result.starts_with('['))
        .then(|| serde_json::from_str::<serde_json::Value>(result).ok())
        .flatten()
        .and_then(|v| serde_json::to_string_pretty(&v).ok());
    let json_len = pretty.as_ref().map(String::len);
    let head = pretty.as_deref().unwrap_or(result);
    let text = match rest {
        Some(r) => format!("{head}\n\n{r}"),
        None => head.to_owned(),
    };
    (text, json_len)
}

/// Whether parent `execute` call `id` has finished streaming non-empty code (`canViewExecuteCode`,
/// `packages/session-ui/src/timeline-next/tools/script.tsx:52-56`, `opencode#67515`).
pub(super) fn can_view_code(t: &opencode_kit::model::Transcript, id: &str) -> bool {
    t.messages.iter().any(|m| {
        let a = match m {
            Message::Assistant(a) => a,
            Message::Note { step, .. } => step,
            _ => return false,
        };
        a.parts.iter().any(|part| match part {
            Part::Tool {
                id: i,
                name,
                status,
                input,
                ..
            } if i == id && name == "execute" => {
                *status != ToolStatus::Pending
                    && !input["code"].as_str().unwrap_or("").trim_end().is_empty()
            }
            _ => false,
        })
    })
}

/// Call `id` of the transcript, as the dialog shows it.
fn find(t: &opencode_kit::model::Transcript, id: &str) -> Option<Details> {
    let norm = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
    t.messages.iter().find_map(|m| {
        let a = match m {
            Message::Assistant(a) => a,
            Message::Note { step, .. } => step,
            _ => return None,
        };
        a.parts.iter().find_map(|part| match part {
            Part::Tool {
                id: i,
                name,
                status,
                input,
                metadata,
                ..
            } if i == id => {
                let c = Call {
                    id,
                    name,
                    status,
                    input,
                    metadata,
                };
                let error = super::execute::error(&c).map(|e| norm(&e));
                let output = if *status != ToolStatus::Completed || error.is_some() {
                    String::new()
                } else {
                    let t = norm(&super::plain::clean(super::output(&c)))
                        .trim_end()
                        .to_owned();
                    if t.is_empty() || t == "undefined" {
                        String::new()
                    } else {
                        t
                    }
                };
                let code = norm(input["code"].as_str().unwrap_or(""))
                    .trim_end()
                    .to_owned();
                Some(Details {
                    id: id.to_owned(),
                    code,
                    output,
                    error,
                    status: status.clone(),
                })
            }
            _ => None,
        })
    })
}
