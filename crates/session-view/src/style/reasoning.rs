use std::ops::Range;

use rune::{El, TextStyle, col, el, row, text};

use super::{
    HOVER_FADE, NESTED_GAP, UI, arrow, content_w, hover_none, markdown_style, markdown_styled,
    nested_collapsible, sticky_top,
};
use crate::TimelineHost;
use crate::focus::FocusExt;
use crate::palette::Pal;

/// A thought's Markdown: 13/20 at the body weight (`message-part.css:677-682`), stepping up to
/// 13.5/21.5 in High-readability mode.
const THOUGHT: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0);

fn thought_font() -> TextStyle {
    if opencode_ui::readability::active() {
        TextStyle::new(13.5, 430.0)
            .lh(21.5)
            .tracking(0.05)
            .features("'cv05' 1")
    } else {
        THOUGHT
    }
}

/// Between the thoughts of one row (`timeline-next.css:40-45`: `gap: 12px`).
const THOUGHT_RUN_GAP: f32 = 12.0;

/// One thought of a row of thoughts ([`reasoning`]): its words, and whether the model is still
/// writing it.
pub struct ThoughtPart<'a> {
    pub body: &'a str,
    pub streaming: bool,
}

/// A thought in a tool group, as Desktop's `AssistantReasoningContent` (`message-content.tsx`)
/// draws it in a compact `BasicTool`: a 28 pt trigger reading "Thought" and how long it took
/// ("0s", faint), or "Thinking" shimmering with its latest heading while it streams shut, the
/// disclosure triangle 6 after them, shown under the pointer and while open
/// (`collapsible.css:27-45`); open, the thought in 13/20 muted Markdown 4 below, 12 in
/// (`basic-tool.css:350-354`, `message-part.css:672-709`). `secs` is `None` until it finishes;
/// `live`, the turn still runs.
///
/// The New timeline's `ThoughtRow` (`timeline-next/tools/thought.tsx`) reads like a row of
/// activity: "Thought" and how long it took, both muted at 440, or "Thinking" shimmering while it
/// streams, and opening shows the thought hung from the nested rail ([`nested`]).
///
/// Thoughts one after another are one such row (anomalyco/opencode#66349): `parts` in order,
/// `secs` what they took together, and opening shows each in turn, a paragraph (12) apart
/// (`timeline-next.css:40-45`, `reasoning-part-run`). `thinking`: the row reads Thinking.
#[allow(clippy::too_many_arguments)]
pub fn reasoning<S: TimelineHost>(
    s: &S,
    p: &Pal,
    key: &str,
    parts: &[ThoughtPart],
    secs: Option<i64>,
    thinking: bool,
    open: bool,
    fade: f32,
) -> El {
    reasoning_at(s, p, key, parts, secs, thinking, open, fade, sticky_top())
}

/// Fallback expanded body height estimate (points) for a run of thoughts when the open row has
/// not yet been measured, used by the pinned-end collapse sweep cap (`disclosure::FOLD_TRAVEL_CAP`).
pub(crate) fn thought_height_hint(parts: &[ThoughtPart]) -> f32 {
    const LINE_H: f32 = 20.0;
    const PARA_GAP: f32 = 12.0;
    // Rough average characters per line at the thought font size inside the timeline column.
    const CHARS_PER_LINE: f32 = 68.0;
    let mut total = NESTED_GAP;
    let mut non_empty = 0usize;
    for part in parts {
        let trimmed = part.body.trim();
        if trimmed.is_empty() {
            continue;
        }
        if non_empty > 0 {
            total += THOUGHT_RUN_GAP;
        }
        non_empty += 1;
        let mut paras = 0usize;
        for para in trimmed.split("\n\n") {
            let para = para.trim();
            if para.is_empty() {
                continue;
            }
            if paras > 0 {
                total += PARA_GAP;
            }
            paras += 1;
            for line in para.lines() {
                let chars = line.trim().chars().count().max(1) as f32;
                total += (chars / CHARS_PER_LINE).ceil() * LINE_H;
            }
        }
    }
    if non_empty == 0 { 0.0 } else { total }
}

/// Like [`reasoning`], pinning an open header `sticky` points below the scroll viewport's top
/// (`opencode#65246`, matching open tool groups in `turns::group` and `compaction::quiet_view`).
#[allow(clippy::too_many_arguments)]
pub fn reasoning_at<S: TimelineHost>(
    s: &S,
    p: &Pal,
    key: &str,
    parts: &[ThoughtPart],
    secs: Option<i64>,
    thinking: bool,
    open: bool,
    fade: f32,
    sticky: f32,
) -> El {
    reasoning_in_row(s, p, key, None, parts, secs, thinking, open, fade, sticky)
}

/// Like [`reasoning_at`], naming the owning timeline row (`row_key`) when it is not the default
/// standalone `th-{msg}-{index}` (for example a thought-only `c-*` group or a nested `r-*` step).
#[allow(clippy::too_many_arguments)]
pub(crate) fn reasoning_in_row<S: TimelineHost>(
    s: &S,
    p: &Pal,
    key: &str,
    row_key: Option<&str>,
    parts: &[ThoughtPart],
    secs: Option<i64>,
    thinking: bool,
    open: bool,
    fade: f32,
    sticky: f32,
) -> El {
    let streaming = thinking;
    // What it shows untouched: Timeline detail's Thinking setting while the model writes one.
    let default_open = thinking
        && s.timeline_detail()
            .expanded(crate::detail::Category::Thinking);
    // Shutting, the thought stays mounted under the row's clip while its height folds away;
    // `open` stays as the press sees it, so a press mid-fold springs it back (never a snap).
    let closing = crate::disclosure::is_shutting(s, key);
    // `hideDetails={props.parts.every((part) => !part.text.trim())}` (`thought.tsx:50`).
    let has_details = parts.iter().any(|part| !part.body.trim().is_empty());
    let title = if streaming {
        crate::working::shimmer(
            s,
            p,
            opencode_i18n::t!("ui.sessionTurn.status.thinking"),
            UI,
        )
    } else {
        text(opencode_i18n::t!("ui.message.thought"))
            .font(UI)
            .color(p.muted)
    };
    // While streaming, extract the latest completed thought summary heading from the active
    // thoughts (`message-content.tsx:917`, `reasoningHeading`), shown beside "Thinking" while
    // shut (`streaming && !open`) and kept primed while open or before the first heading arrives.
    let latest_heading = streaming
        .then(|| {
            parts
                .iter()
                .rev()
                .find_map(|part| crate::working::reasoning_heading(part.body))
        })
        .flatten();

    let heading = (!open).then_some(latest_heading).flatten();
    let duration = (!streaming)
        .then_some(secs)
        .flatten()
        .map(|secs| crate::turns::elapsed(secs * 1000));
    let label = match (streaming, heading.as_deref(), duration.as_deref()) {
        (true, Some(head), _) => format!(
            "{} {head}",
            opencode_i18n::t!("ui.sessionTurn.status.thinking")
        ),
        (true, None, _) => opencode_i18n::t!("ui.sessionTurn.status.thinking").to_string(),
        (false, _, Some(took)) => format!("{} {took}", opencode_i18n::t!("ui.message.thought")),
        (false, _, None) => opencode_i18n::t!("ui.message.thought").to_string(),
    };
    let subtitle = match (heading.as_deref(), duration) {
        (Some(head), _) => Some(crate::working::heading_row(s, p, key, head)),
        (None, Some(took)) => Some(
            text(took)
                .key("subtitle")
                .font(UI.features("'tnum' 1"))
                .color(p.muted)
                .shrink()
                .min_w(0.0)
                .truncate_fade(),
        ),
        (None, None) => None,
    };
    let trigger = row()
        .key("trigger")
        // Its words as official's trigger names itself from them, "Thought 4s": the texts below
        // are then nothing new for a reader, and the tree leaves them out.
        .label(label)
        .busy(streaming)
        .w_full()
        .min_w(0.0)
        .h(28.0)
        .gap(6.0)
        .center_y()
        .radius(4.0)
        // "Thinking" crossfades to "Thought" while the triangle slides over.
        .animate_layout()
        .child(title.key(if streaming { "thinking" } else { "thought" }))
        .children(subtitle);
    // A row whose thoughts are all empty is neither expandable nor clickable (`hideDetails`).
    let hold = format!("{key}/head");
    let fold_row = row_key
        .map(str::to_owned)
        .or_else(|| crate::disclosure::row_key(key))
        .unwrap_or_else(|| hold.clone());
    // Collapse-only fallback for `sweeps_end`: skip walking reasoning text while shut or closing.
    let hint = if has_details && open {
        thought_height_hint(parts)
    } else {
        0.0
    };
    let trigger = if has_details {
        let a = el()
            .key("arrow")
            .w(16.0)
            .h(24.0)
            .center()
            .child(arrow(p, open));
        trigger
            .role("button")
            .expanded(open)
            .focus_default(p)
            .hover_group_focus()
            // The triangle fades in under the pointer or keyboard focus (`collapsible.css:26-29`).
            .hover_motion(HOVER_FADE, HOVER_FADE)
            .on_press_tx(crate::disclosure::set_in_row::<S>(
                key.to_owned(),
                default_open,
                fold_row.clone(),
                hold.clone(),
                hint,
            ))
            .child(if open || hover_none() {
                a
            } else {
                a.group_opacity(0.0, 1.0)
            })
    } else {
        trigger.role("group")
    };
    // Square opaque `bg_base` bar behind the rounded trigger so lines and the nested rail
    // scrolling beneath never peek through corners, and a collapsing body (`disclosure::reveal`
    // under Rune's `Hold`) wipes cleanly under it.
    let mut head = row().key("head").w_full().child(trigger);
    if has_details {
        head = head.fill(p.bg_base);
    }
    if (open || closing) && has_details {
        let soft = rune::Shadow {
            y: 10.0,
            blur: 20.0,
            color: p.bg_base,
            ..Default::default()
        };
        head = head.sticky_top(sticky).stuck_shadow(soft);
    }
    let mut c = col().w_full().child(head);
    if (open || closing) && has_details {
        c = c.child(reasoning_body::<S>(
            p,
            key,
            default_open,
            fold_row,
            hold,
            hint,
            parts,
            closing,
            fade,
            0.0,
        ));
    }
    c
}

/// Expanded reasoning Markdown hung from the interactive nested rail (`ThoughtRow`,
/// `timeline-next/tools/thought.tsx:73-83`), shared by standalone/grouped `reasoning_at` and the
/// unified live `Thinking` status lane in `timeline::tail`.
///
/// `top_offset` pulls the section up inside `body_slot` (for example `-3.0` under `TurnTail`'s
/// 36 pt lane) so a closing `body_slot` (`h(0.0)`) contributes exact `0.0` layout height and
/// never shortens the row while shutting.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reasoning_body<S: TimelineHost>(
    p: &Pal,
    key: &str,
    default_open: bool,
    fold_row: String,
    hold: String,
    hint: f32,
    parts: &[ThoughtPart],
    closing: bool,
    fade: f32,
    top_offset: f32,
) -> El {
    let md = |part: &ThoughtPart| {
        let style = markdown_style(p, p.muted, content_w() - 48.0)
            .body_font(thought_font())
            .heading_font(1, THOUGHT)
            .heading_font(2, THOUGHT)
            .heading_font(3, THOUGHT)
            .heading_font(4, THOUGHT);
        // Finished thoughts skip per-paragraph word reveal; only a live streaming part fades
        // in newly arriving tokens, while the whole expanded section fades in at once below.
        let reveal = if part.streaming { fade } else { 0.0 };
        markdown_styled::<S, (&[Range<usize>], rune_kit::Highlight)>(
            p,
            part.body,
            reveal,
            part.streaming,
            style,
            Vec::new(),
            Vec::new(),
            None,
            &[],
            None,
            None,
        )
    };
    // One thought is its words; several stand a paragraph apart, an empty one left out unless
    // the model is writing it (`thought.tsx:73-83`).
    let body = match parts {
        [one] => col().key("thought").w_full().child(md(one)),
        _ => col().key("thought").w_full().gap(THOUGHT_RUN_GAP).children(
            parts
                .iter()
                .enumerate()
                .filter(|(_, part)| part.streaming || !part.body.trim().is_empty())
                .map(|(i, part)| col().key(format!("part-{i}")).w_full().child(md(part))),
        ),
    };
    // The whole expanded thought fades in as one section while its height folds open on the
    // fold's spring (`disclosure::set`, 0.20 s): a 0.12 s fade lands under the height's edge
    // rather than trailing it (#1858).
    let fade_in =
        rune::Transition::asymmetric(rune::Transition::opacity(), rune::Transition::none())
            .springs(rune::SpringPair::new(
                rune::Spring::new(0.12, 0.0),
                rune::Spring::NONE,
            ));
    let section = nested_collapsible(
        p,
        NESTED_GAP,
        body,
        crate::disclosure::collapse_in_row::<S>(key.to_owned(), default_open, fold_row, hold, hint),
    );
    let section = if top_offset != 0.0 {
        section.mt(top_offset)
    } else {
        section
    };
    // Opening fades the whole section in as it folds open; shutting skips the fade, so nothing
    // replays it. The section keeps one wrapper open and closing alike: only its height
    // drops on the press frame (its words stay painted under the row's clip), never its
    // place in the tree, which would remount it mid-shut.
    let section = if closing {
        section
    } else {
        section.transition(fade_in).enter_in_instant()
    };
    crate::disclosure::body_slot(section, closing)
}
