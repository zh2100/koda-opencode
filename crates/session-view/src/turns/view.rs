//! How a turn's blocks draw (`timeline-next/tools/context-group.tsx`, `assistant-content.tsx`):
//! an activity group, the one thought a group of thoughts alone reads as, an events row, a row
//! of thoughts, and calls on their own row.

mod group;
use group::is_work;
pub use group::{group, group_disclosure_key};

use rune::{El, col};

use super::{Calls, Step, call, file_like, grouped_read, named_skill, script_change};
use crate::TimelineHost;
use crate::activity::{event_row, events, label as activity};
use crate::detail::Category;
use crate::palette::Pal;
use crate::style::{ThoughtPart, reasoning_in_row};

/// Between an open group's label and its first step, and between items inside an open group:
/// 16 from text to text (`--tool-content-gap: var(--timeline-gap-s)`,
/// `context-tool-group-list { gap: var(--timeline-gap-s) }`, `timeline-next.css:416,426-427,475-486`,
/// `opencode#67760`).
const GROUP_GAP: f32 = crate::timeline::rhythm::S;
/// Between a script and its own file changes inside an open group: 16 (`--timeline-gap-s`).
const SCRIPT_CHANGE_GAP: f32 = crate::timeline::rhythm::S;
/// A 28 pt trigger's empty vertical overhang on each side of its 16 pt line
/// (`timeline-next.css:402` uses `padding-block: 6px; margin-block: -6px`; Rune keeps the 28 pt
/// box and subtracts each row's overhang from the gap between rows).
const TRIGGER_INSET: f32 = 6.0;
/// Solid room below an open group's 28 pt trigger to where its first item's visible content (and
/// any stuck file header) starts: `GROUP_GAP` less the trigger's 6 pt bottom overhang
/// (`timeline-next.css:487-494`, `16 + 6 + 20 = 42` total below `sticky_top`).
const HEADER_PAD: f32 = GROUP_GAP - TRIGGER_INSET;
/// A step's least height for the pinned-end collapse sweep cap when the open row has not yet been
/// measured: its 28 pt trigger row.
const STEP_HINT: f32 = 28.0;

/// A run of work's key: its first report's.
fn work_key(st: &Step) -> String {
    match st {
        Step::Notice(n) => format!("work-{}", n.id),
        _ => String::from("work-"),
    }
}

/// Events in a run of work (`ContextGroup`'s `items`): shells reporting back, in order.
fn run_events(steps: &[Step]) -> Vec<events::Event> {
    steps.iter().filter_map(activity::step_event).collect()
}

/// Whether a `file_like` step draws a bordered file card (0 pt overhang) rather than a 28 pt
/// pending trigger (6 pt overhang). Every script `Step::Change` (both diff accordions and 32 pt
/// bordered `counts_row` cards, `timeline-next.css:54-65`) is a bordered card.
fn file_step_is_card(st: &Step) -> bool {
    match st {
        Step::Change { .. } => true,
        st if st.tool_ref().is_some() => {
            call(st).is_some_and(|c| crate::tools::file_draws_card(&c))
        }
        _ => false,
    }
}

/// Whether a run of `file_like` steps starts with a bordered card (0 pt top overhang).
pub fn file_run_head_is_card(steps: &[Step]) -> bool {
    let Some(first) = steps.first() else {
        return false;
    };
    if script_change(first) {
        file_step_is_card(first)
    } else {
        steps
            .iter()
            .take_while(|st| !script_change(st))
            .any(file_step_is_card)
    }
}

/// Whether a run of `file_like` steps ends with a bordered card or a flat `Output` row (0 pt
/// trigger bottom overhang).
fn file_run_foot_is_flush(
    steps: &[Step],
    output_after: &std::collections::HashMap<String, (&str, String)>,
) -> bool {
    let Some(last) = steps.last() else {
        return false;
    };
    if let Step::Change {
        msg, script, index, ..
    } = last
        && output_after
            .get(&crate::tools::script::change_id(msg, script, *index))
            .is_some_and(|(_, t)| !t.is_empty())
    {
        return true;
    }
    if script_change(last) {
        file_step_is_card(last)
    } else {
        steps
            .iter()
            .rev()
            .take_while(|st| !script_change(st))
            .any(file_step_is_card)
    }
}

/// Whether a thought run is expanded with non-empty text (and thus shows its body and pins its
/// sticky header).
fn thought_is_open<S: TimelineHost>(s: &S, live: bool, thinking: bool, steps: &[Step]) -> bool {
    let Some(Step::Thought { msg, index, .. }) = steps.first() else {
        return false;
    };
    let has_details = steps
        .iter()
        .any(|st| matches!(st, Step::Thought { body, .. } if !body.trim().is_empty()));
    let thinking = thinking || (live && unfinished(steps));
    let key = format!("r-{msg}-{index}");
    // Shutting, it still holds its open padding until the fold lands, so nothing under it jumps
    // 400 ms before it moves.
    has_details
        && (crate::disclosure::is_open(
            s,
            &key,
            thinking && s.timeline_detail().expanded(Category::Thinking),
        ) || crate::disclosure::is_shutting(s, &key))
}

/// Whether any run of thoughts in `steps` is expanded with non-empty text.
fn has_open_thought<S: TimelineHost>(s: &S, live: bool, steps: &[Step]) -> bool {
    let mut i = 0;
    while i < steps.len() {
        if matches!(steps[i], Step::Thought { .. }) {
            let n = steps[i..]
                .iter()
                .take_while(|st| matches!(st, Step::Thought { .. }))
                .count();
            if thought_is_open(s, live, false, &steps[i..i + n]) {
                return true;
            }
            i += n;
        } else {
            i += 1;
        }
    }
    false
}

/// Visual bottom overhang of a thought row (`TRIGGER_INSET` while shut, prose bottom half-leading
/// while open).
fn thought_foot<S: TimelineHost>(s: &S, live: bool, thinking: bool, steps: &[Step]) -> f32 {
    let Some(Step::Thought { msg, index, .. }) = steps.first() else {
        return TRIGGER_INSET;
    };
    let has_details = steps
        .iter()
        .any(|st| matches!(st, Step::Thought { body, .. } if !body.trim().is_empty()));
    let thinking = thinking || (live && unfinished(steps));
    let key = format!("r-{msg}-{index}");
    let open = has_details
        && crate::disclosure::is_open(
            s,
            &key,
            thinking && s.timeline_detail().expanded(Category::Thinking),
        );
    if open {
        crate::timeline::rhythm::prose_insets().1
    } else {
        TRIGGER_INSET
    }
}

/// How far inside its box an open group's row visually starts (`TRIGGER_INSET` for a 28 pt
/// trigger, `0.0` for a bordered file card, top half-leading for commentary prose).
fn step_head(steps: &[Step]) -> f32 {
    let Some(first) = steps.first() else {
        return TRIGGER_INSET;
    };
    match first {
        st if is_work(st) => TRIGGER_INSET,
        Step::Thought { .. } => TRIGGER_INSET,
        Step::Notice(_) => 0.0,
        Step::Text { body } => crate::timeline::rhythm::prose_top_inset(body),
        st if grouped_read(st) || named_skill(st) => TRIGGER_INSET,
        _ if file_like(first) => {
            if file_run_head_is_card(steps) {
                0.0
            } else {
                TRIGGER_INSET
            }
        }
        st if st.tool_ref().is_some() => TRIGGER_INSET,
        Step::Change { .. } => {
            if file_step_is_card(first) {
                0.0
            } else {
                TRIGGER_INSET
            }
        }
        _ => TRIGGER_INSET,
    }
}

/// How far inside its box an open group's row visually ends (`TRIGGER_INSET` for a closed 28 pt
/// trigger; `0.0` for a card, flat/open execute, or open tool body; bottom half-leading for open
/// thought or commentary prose).
fn step_foot<S: TimelineHost>(
    s: &S,
    session: &str,
    live: bool,
    steps: &[Step],
    after_ids: &std::collections::HashSet<&str>,
    output_after: &std::collections::HashMap<String, (&str, String)>,
) -> f32 {
    let Some(first) = steps.first() else {
        return TRIGGER_INSET;
    };
    match first {
        st if is_work(st) => TRIGGER_INSET,
        Step::Thought { .. } => thought_foot(s, live, false, steps),
        Step::Notice(_) => 0.0,
        Step::Text { body } => crate::timeline::rhythm::prose_bottom_trim(body),
        st if grouped_read(st) || named_skill(st) => TRIGGER_INSET,
        _ if file_like(first) => {
            if file_run_foot_is_flush(steps, output_after) {
                0.0
            } else {
                TRIGGER_INSET
            }
        }
        st if st.tool_ref().is_some() => {
            let id = st.tool_ref().map_or("", |t| t.id);
            let cx = crate::tools::Ctx {
                session,
                live,
                sticky: 0.0,
            };
            if call(st)
                .is_some_and(|c| crate::tools::shows_body_with(s, cx, &c, after_ids.contains(id)))
            {
                0.0
            } else {
                TRIGGER_INSET
            }
        }
        Step::Change { .. } => {
            if file_run_foot_is_flush(steps, output_after) {
                0.0
            } else {
                TRIGGER_INSET
            }
        }
        _ => TRIGGER_INSET,
    }
}

/// Visual bottom overhang of a standalone `Block::Calls` row (`rhythm` expects `TRIGGER_INSET`).
fn calls_foot<S: TimelineHost>(
    s: &S,
    session: &str,
    live: bool,
    kind: Calls,
    steps: &[Step],
    after_changes: bool,
    output_after: &std::collections::HashMap<String, (&str, String)>,
) -> f32 {
    match kind {
        Calls::Reads => TRIGGER_INSET,
        Calls::Files => {
            if file_run_foot_is_flush(steps, output_after) {
                0.0
            } else {
                TRIGGER_INSET
            }
        }
        Calls::One => {
            let Some(first) = steps.first() else {
                return TRIGGER_INSET;
            };
            let has_images = first.tool_ref().is_some_and(|t| !t.files.is_empty());
            if has_images {
                return 0.0;
            }
            let cx = crate::tools::Ctx {
                session,
                live,
                sticky: 0.0,
            };
            if call(first).is_some_and(|c| crate::tools::shows_body_with(s, cx, &c, after_changes))
            {
                0.0
            } else {
                TRIGGER_INSET
            }
        }
    }
}

/// One open group's row, `steps` those it draws ([`plan`]).
#[allow(clippy::too_many_arguments)]
fn step_item<S: TimelineHost>(
    s: &S,
    p: &Pal,
    cx: crate::tools::Ctx,
    group: &str,
    steps: &[Step],
    live: bool,
    fade: f32,
    after_ids: &std::collections::HashSet<String>,
    output_after: &std::collections::HashMap<String, (String, String)>,
) -> El {
    let Some(first) = steps.first() else {
        return col();
    };
    match first {
        st if is_work(st) => {
            let key = format!("{group}:events:{}", work_key(st));
            let hold = format!("work-{key}");
            let open = s.expanded().contains(&key);
            col().key(hold.clone()).w_full().child(event_row::view(
                s,
                p,
                cx.session,
                &key,
                &run_events(steps),
                open,
                crate::disclosure::set::<S>(key.clone(), false, hold.clone()),
                crate::disclosure::collapse::<S>(key.clone(), false, hold),
            ))
        }
        // A 28 pt thought trigger has `TRIGGER_INSET` (6 pt) top overhang above its 16 pt line, so
        // subtracting it aligns the stuck trigger with its resting spot `GROUP_GAP` under the group
        // header with zero jump. Inside an open group, the nested row's key is its own `r-*` key.
        Step::Thought { msg, index, .. } => {
            let rkey = format!("r-{msg}-{index}");
            thoughts_in_row(
                s,
                p,
                steps,
                live,
                false,
                fade,
                (cx.sticky - TRIGGER_INSET).max(0.0),
                Some(&rkey),
            )
        }
        // No vertical padding on grouped notices (`timeline-next/row.tsx:1066`, `opencode#67760`).
        Step::Notice(n) => {
            col()
                .key(format!("notice-{}", n.id))
                .w_full()
                .child(crate::turn_errors::notice(
                    s,
                    p,
                    n,
                    crate::compaction::Run::default(),
                ))
        }
        // Commentary is keyed by its place among the group's steps, as it has no id.
        Step::Text { body } => col()
            .w_full()
            .child(crate::timeline::markdown_view::<S>(p, body, fade, false)),
        st if grouped_read(st) => {
            let calls: Vec<crate::tools::Call> = steps.iter().filter_map(call).collect();
            crate::tools::cached(s, p, cx, &calls, || {
                crate::tools::read_group(s, p, cx, &calls)
            })
            .key(format!("reads-{}", calls[0].id))
        }
        st if file_like(st) => file_runs_owned(s, p, cx, steps, output_after),
        st if named_skill(st) => {
            let calls: Vec<crate::tools::Call> = steps.iter().filter_map(call).collect();
            col()
                .key(format!("skills-{}", calls[0].id))
                .w_full()
                .child(crate::tools::cached(s, p, cx, &calls, || {
                    crate::tools::skill_group(s, p, cx, &calls)
                }))
        }
        st if st.tool_ref().is_some() => {
            let Some(t) = st.tool_ref() else { return col() };
            let c = crate::tools::Call {
                id: t.id,
                name: t.name,
                status: t.status,
                input: t.input,
                metadata: t.metadata,
            };
            let after_changes = after_ids.contains(t.id);
            col()
                .key(format!("step-{}", t.id))
                .w_full()
                .child(crate::tools::view_with(s, p, cx, &c, after_changes))
        }
        Step::Change { .. } => file_runs_owned(s, p, cx, steps, output_after),
        _ => col(),
    }
}

/// Whether `steps` is folding shut: thought (`r-`), work (`:events:`), tool, `/output`, or `-error`.
fn closing_step<S: TimelineHost>(
    s: &S,
    group: &str,
    steps: &[Step],
    output_after: &std::collections::HashMap<String, (String, String)>,
) -> bool {
    let tool = |id: &str| {
        let b = crate::tools::key(id);
        crate::disclosure::is_shutting(s, &b)
            || crate::disclosure::is_shutting(s, &format!("{b}/output"))
            || crate::disclosure::is_shutting(s, &format!("{b}-error"))
    };
    match steps.first() {
        Some(Step::Thought { msg, index, .. }) => {
            crate::disclosure::is_shutting(s, &format!("r-{msg}-{index}"))
        }
        Some(st) if is_work(st) => {
            crate::disclosure::is_shutting(s, &format!("{group}:events:{}", work_key(st)))
        }
        Some(st) if file_like(st) || matches!(st, Step::Change { .. }) => {
            steps.iter().any(|st| match st {
                Step::Change {
                    msg, script, index, ..
                } => output_after
                    .get(&crate::tools::script::change_id(msg, script, *index))
                    .is_some_and(|(e, _)| tool(e)),
                _ => st.tool_ref().is_some_and(|t| {
                    tool(t.id) || output_after.get(t.id).is_some_and(|(e, _)| tool(e))
                }),
            })
        }
        Some(st) => st.tool_ref().is_some_and(|t| tool(t.id)),
        None => false,
    }
}

/// Whether the model hasn't finished one of the thoughts in `steps`.
fn unfinished(steps: &[Step]) -> bool {
    steps
        .iter()
        .any(|st| matches!(st, Step::Thought { secs: None, .. }))
}

/// Thoughts one after another (`ThoughtRow`, anomalyco/opencode#66349): "Thought" and how long
/// they took together, opening to each in turn; one thought is the same row. Settled, it starts
/// shut. It reads Thinking and streams in view where Timeline detail expands thinking
/// (`thoughtOpens`) while the model is writing one of them (`live`, the turn runs), or while the
/// row stands at the end of a running turn (`thinking`: `TimelineRow.Thinking`). Its first
/// thought's key holds it open or shut (`row.tsx`: `group.refs[0].partID`), in a group and on
/// its own row alike.
pub fn thoughts<S: TimelineHost>(
    s: &S,
    p: &Pal,
    steps: &[Step],
    live: bool,
    thinking: bool,
    fade: f32,
) -> El {
    thoughts_in_row(
        s,
        p,
        steps,
        live,
        thinking,
        fade,
        crate::style::sticky_top(),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn thoughts_in_row<S: TimelineHost>(
    s: &S,
    p: &Pal,
    steps: &[Step],
    live: bool,
    thinking: bool,
    fade: f32,
    sticky: f32,
    row_key: Option<&str>,
) -> El {
    let Some(Step::Thought { msg, index, .. }) = steps.first() else {
        return col();
    };
    let key = format!("r-{msg}-{index}");
    let thinking = thinking || (live && unfinished(steps));
    let parts: Vec<ThoughtPart> = steps
        .iter()
        .filter_map(|st| match st {
            Step::Thought { body, secs, .. } => Some(ThoughtPart {
                body,
                streaming: live && secs.is_none(),
            }),
            _ => None,
        })
        .collect();
    // What they took together, added up before it's rounded (`thought.tsx:24-31`); none until
    // every one is finished.
    let took: Option<i64> = steps
        .iter()
        .map(|st| match st {
            Step::Thought { took_ms, .. } => *took_ms,
            _ => None,
        })
        .sum();
    let secs = took
        .filter(|_| !thinking)
        .map(|ms| (ms as f64 / 1000.0).round() as i64);
    let open = crate::disclosure::is_open(
        s,
        &key,
        thinking && s.timeline_detail().expanded(Category::Thinking),
    );
    reasoning_in_row::<S>(
        s, p, &key, row_key, &parts, secs, thinking, open, fade, sticky,
    )
    .key(key)
}

/// An events row on its own (`TimelineEventRow`), keyed `key`: subagents and background shells
/// launched together, or reporting back one after another.
pub fn events<S: TimelineHost>(s: &S, p: &Pal, session: &str, key: &str, steps: &[Step]) -> El {
    let open = s.expanded().contains(key);
    let list: Vec<events::Event> = steps.iter().filter_map(activity::step_event).collect();
    event_row::view(
        s,
        p,
        session,
        key,
        &list,
        open,
        crate::disclosure::toggle_group_with::<S>(key.to_owned(), list.len() as f32 * STEP_HINT),
        crate::disclosure::collapse_group::<S>(key.to_owned()),
    )
}

/// Renders a non-text [`super::Block`] at `block` inside `blocks` with cross-block script output
/// placement (`opencode#66509`).
#[allow(clippy::too_many_arguments)]
pub fn block_row<S: TimelineHost>(
    s: &S,
    p: &Pal,
    session: &str,
    blocks: &[super::Block<'_>],
    block: usize,
    turn: std::ops::Range<usize>,
    live: bool,
    fade: f32,
    pt: f32,
    flat: bool,
) -> El {
    let placement = super::script_output_for_blocks(blocks, flat);
    match blocks.get(block) {
        Some(super::Block::Group { key, steps, at }) => group(
            s,
            p,
            session,
            key,
            steps,
            at,
            turn,
            live,
            fade,
            &placement.after_changes,
        )
        .pt(pt),
        Some(super::Block::Events { key, steps, .. }) => events(s, p, session, key, steps).pt(pt),
        Some(super::Block::Subagent { step, .. }) => subagent(s, p, session, step).pt(pt),
        Some(super::Block::Question {
            id,
            status,
            input,
            metadata,
            ..
        }) => crate::question_row::view(s, p, session, id, status, input, metadata).pt(pt),
        Some(super::Block::Thought {
            steps,
            live: thinking,
            ..
        }) => thought_row(s, p, steps, live, *thinking, fade, pt),
        Some(super::Block::Calls { kind, steps, .. }) => {
            let after = *kind == Calls::One
                && steps
                    .first()
                    .and_then(Step::tool_ref)
                    .is_some_and(|t| placement.after_changes.contains(t.id));
            calls_row(
                s,
                p,
                session,
                *kind,
                steps,
                live,
                after,
                &placement.output_after,
                pt,
            )
        }
        _ => col(),
    }
}

/// Standalone thought block with its bottom overhang trim applied (`Block::Thought`).
pub fn thought_row<S: TimelineHost>(
    s: &S,
    p: &Pal,
    steps: &[Step],
    live: bool,
    thinking: bool,
    fade: f32,
    pt: f32,
) -> El {
    let foot = thought_foot(s, live, live && thinking, steps);
    thoughts(s, p, steps, live, live && thinking, fade)
        .pt(pt)
        .pb((TRIGGER_INSET - foot).max(0.0))
}

/// Standalone calls block with its bottom overhang trim applied (`Block::Calls`).
#[allow(clippy::too_many_arguments)]
pub fn calls_row<S: TimelineHost>(
    s: &S,
    p: &Pal,
    session: &str,
    kind: Calls,
    steps: &[Step],
    live: bool,
    after_changes: bool,
    output_after: &std::collections::HashMap<String, (&str, String)>,
    pt: f32,
) -> El {
    let foot = calls_foot(s, session, live, kind, steps, after_changes, output_after);
    calls(
        s,
        p,
        session,
        kind,
        steps,
        live,
        after_changes,
        output_after,
    )
    .pt(pt)
    .pb((TRIGGER_INSET - foot).max(0.0))
}

/// Calls on their own row (`AssistantContent`, `SessionReadToolGroup`, `FileGroup`), drawn as
/// they draw in a group: one call, plain reads sharing a line, or edits sharing a file card.
#[allow(clippy::too_many_arguments)]
pub fn calls<S: TimelineHost>(
    s: &S,
    p: &Pal,
    session: &str,
    kind: Calls,
    steps: &[Step],
    live: bool,
    after_changes: bool,
    output_after: &std::collections::HashMap<String, (&str, String)>,
) -> El {
    let cx = crate::tools::Ctx {
        session,
        live,
        sticky: crate::style::sticky_top(),
    };
    if kind == Calls::Files {
        return file_runs(s, p, cx, steps, output_after);
    }
    let calls: Vec<crate::tools::Call> = steps.iter().filter_map(call).collect();
    let Some(first) = calls.first() else {
        return col();
    };
    match kind {
        Calls::Reads => crate::tools::cached(s, p, cx, &calls, || {
            crate::tools::read_group(s, p, cx, &calls)
        })
        .key(format!("reads-{}", first.id)),
        Calls::Files => col(),
        Calls::One => {
            let files = steps[0].tool_ref().map_or(&[][..], |t| t.files);
            col()
                .key(format!("step-{}", first.id))
                .w_full()
                .child(crate::tools::view_with(s, p, cx, first, after_changes))
                .children(
                    crate::images::gallery(
                        s,
                        p,
                        &format!("step-images-{}", first.id),
                        files,
                        false,
                        0.0,
                        None,
                    )
                    .map(|g| g.pt(SCRIPT_CHANGE_GAP)),
                )
        }
    }
}

/// A subagent's event on its row (`timeline-subagent`): nothing while its call is still being
/// written.
pub fn subagent<S: TimelineHost>(s: &S, p: &Pal, session: &str, step: &Step) -> El {
    activity::step_event(step).map_or_else(col, |e| event_row::subagent(s, p, session, &e))
}

/// What keys a row of files: its first call's id, or its first change's.
fn file_key(st: &Step) -> String {
    match st {
        Step::Change {
            msg, script, index, ..
        } => crate::tools::script::change_id(msg, script, *index),
        st if st.tool_ref().is_some() => {
            st.tool_ref().map_or_else(String::new, |t| t.id.to_owned())
        }
        _ => String::new(),
    }
}

/// Edits and a script's changes in one row, as runs in the order they happened
/// (`session-ui/src/tools/file-runs.ts`'s `fileRuns`, `FileChangeRuns`): calls one after another
/// share one card of files, and each script's changes follow as its own cards
/// ([`crate::tools::script::changes`]).
fn file_runs_owned<S: TimelineHost>(
    s: &S,
    p: &Pal,
    cx: crate::tools::Ctx,
    steps: &[Step],
    output_after: &std::collections::HashMap<String, (String, String)>,
) -> El {
    let borrowed: std::collections::HashMap<String, (&str, String)> = output_after
        .iter()
        .map(|(k, (sid, txt))| (k.clone(), (sid.as_str(), txt.clone())))
        .collect();
    file_runs(s, p, cx, steps, &borrowed)
}

fn file_runs<S: TimelineHost>(
    s: &S,
    p: &Pal,
    cx: crate::tools::Ctx,
    steps: &[Step],
    output_after: &std::collections::HashMap<String, (&str, String)>,
) -> El {
    let Some(first) = steps.first() else {
        return col();
    };
    let mut out = col()
        .key(format!("files-{}", file_key(first)))
        .w_full()
        .gap(crate::tools::script::CARD_GAP);
    let mut i = 0;
    while i < steps.len() {
        let changes = script_change(&steps[i]);
        let n = steps[i..]
            .iter()
            .take_while(|st| script_change(st) == changes)
            .count();
        let run = &steps[i..i + n];
        out = out.child(if changes {
            let list: Vec<(&str, &str, usize, &serde_json::Value)> = run
                .iter()
                .filter_map(|st| match st {
                    Step::Change {
                        msg,
                        script,
                        index,
                        file,
                    } => Some((*msg, *script, *index, *file)),
                    _ => None,
                })
                .collect();
            crate::tools::script::changes(s, p, cx, &list, output_after)
                .key(format!("run-{}", file_key(&run[0])))
        } else {
            let calls: Vec<crate::tools::Call> = run.iter().filter_map(call).collect();
            col()
                .key(format!("run-{}", file_key(&run[0])))
                .w_full()
                .child(crate::tools::cached(s, p, cx, &calls, || {
                    crate::tools::file_group(s, p, cx, &calls)
                }))
        });
        i += n;
    }
    out
}
