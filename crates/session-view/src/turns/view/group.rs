use rune::{El, col, el, row};

use super::{
    GROUP_GAP, HEADER_PAD, STEP_HINT, TRIGGER_INSET, closing_step, file_key, has_open_thought,
    run_events, step_foot, step_head, step_item, thought_foot, thoughts_in_row, work_key,
};
use crate::TimelineHost;
use crate::activity::{event_row, events, label as activity};
use crate::focus::FocusExt;
use crate::palette::Pal;
use crate::style::{HOVER_FADE, arrow};
use crate::turns::labels::{activity_words, used_words};
use crate::turns::{Loc, Step, file_like, file_tool, grouped_read, label, named_skill};

/// The folded row (`ContextGroup`): its label, and when open, every step in order, 14 in from a
/// line 2 in from its edge (`timeline-next.css`, nested content). Plain reads in a row share a
/// line, edits, writes and patches in a row share one card of files, named skills in a row share
/// one "Loaded" line, and shells reporting back in a row share one nested events row.
/// The label only records what happened: what is live is the status line's (`StatusLane`), so
/// it never shimmers. A group of thoughts alone is one thought row, without a group around it
/// (`context-group.tsx:166-176`), and thoughts one after another in an opened group are one too
/// (`ThoughtRun`); one of shell reports alone is the events row it is. The row folds open and
/// shut on the fold's spring (`disclosure::toggle_group`), the timeline holding as Desktop's
/// does, and while open the header sticks to the timeline's top until the group scrolls past.
/// `live`: the turn is still running, so a step still under way shimmers.
#[allow(clippy::too_many_arguments)]
pub fn group<S: TimelineHost>(
    s: &S,
    p: &Pal,
    session: &str,
    key: &str,
    steps: &[Step],
    at: &[Loc],
    turn: std::ops::Range<usize>,
    live: bool,
    fade: f32,
    extra_after: &std::collections::HashSet<&str>,
) -> El {
    if steps.iter().all(|st| matches!(st, Step::Thought { .. })) {
        let foot = thought_foot(s, live, false, steps);
        return thoughts_in_row(
            s,
            p,
            steps,
            live,
            false,
            fade,
            crate::style::sticky_top(),
            Some(key),
        )
        .pb((TRIGGER_INSET - foot).max(0.0));
    }
    let work = activity::work_events(steps);
    let work_only = !work.is_empty() && steps.iter().all(is_work);
    if work_only {
        // Work alone folds by its events key, while its timeline row and scroll hold live on `key`.
        let disclosure = group_disclosure_key(key, steps);
        let hint = run_events(steps).len() as f32 * STEP_HINT;
        let (rk, hk, dk) = (key.to_owned(), format!("{key}/trigger"), disclosure.clone());
        let (rk2, hk2, dk2) = (rk.clone(), hk.clone(), disclosure.clone());
        return event_row::view(
            s,
            p,
            session,
            &disclosure,
            &work,
            s.expanded().contains(&disclosure),
            move |s: &mut S, tx: &mut rune::Tx| {
                crate::disclosure::press_fold(s, tx, &dk, &rk, &hk, hint);
            },
            move |s: &mut S, tx: &mut rune::Tx| {
                if s.expanded().contains(&dk2) && !crate::disclosure::is_shutting(s, &dk2) {
                    crate::disclosure::press_fold(s, tx, &dk2, &rk2, &hk2, 0.0);
                }
            },
        );
    }
    let open = s.expanded().contains(key);
    // Shutting, the steps stay mounted below a header that has already folded to 28 pt, and the
    // row's clip folds them away; the rail stops taking presses so a click mid-fold never
    // re-opens the group (#460).
    let shutting = !open && crate::disclosure::is_shutting(s, key);
    let named = activity::activity_with_work(steps, &work, s.full_codemode(session));
    let words_text = named
        .as_ref()
        .map_or_else(|| label(steps).text(), activity::Activity::text);
    // Keep the trigger bounded by the timeline width so long multi-tool group labels truncate
    // instead of overflowing (`packages/session-ui/src/components/message-part.css:1431-1434`, `opencode#66821`).
    let mut trigger = row()
        .key("trigger")
        .role("button")
        .label(words_text)
        .expanded(open)
        .w_full()
        .min_w(0.0)
        .h(28.0)
        .gap(4.0)
        .center_y()
        .animate_layout()
        .animated_changes()
        .motion(opencode_ui::roll::SLIDE)
        .radius(4.0)
        .focus_default(p)
        .hover_group_focus()
        // The arrow fades in under the pointer (`collapsible.css:26-29`).
        .hover_motion(HOVER_FADE, HOVER_FADE)
        // A step joining or the label changing crossfades the words while the arrow slides over.
        .animate_layout()
        .on_press_tx(crate::disclosure::toggle_group_with::<S>(
            key.to_owned(),
            steps.len() as f32 * STEP_HINT,
        ));
    // A card of files or an expanded thought in the group holds headers that stick under this one
    // (Desktop's `--sticky-accordion-top`, `message-part.css:1330-1332`, `opencode#65246`).
    let files = steps.iter().any(|st| {
        file_tool(st)
            || matches!(st, Step::Change { file, .. } if crate::tools::script::is_card(file))
    });
    let open_thought = (open || shutting) && has_open_thought(s, live, steps);
    if open || shutting {
        trigger = trigger
            .fill(p.bg_base)
            .sticky_top(crate::style::sticky_top());
        trigger = if files || open_thought {
            // A solid strip under the label, which a stuck file or thought header meets; the soft
            // edge would wash over that header. Without files, stop at a nested thought trigger's
            // top edge (`TRIGGER_INSET` higher than a bordered card) so its focus ring clears.
            let pad_h = if files {
                HEADER_PAD
            } else {
                (HEADER_PAD - TRIGGER_INSET).max(0.0)
            };
            trigger.child(
                el().key("pad")
                    .pin(Some(0.0), Some(28.0), Some(0.0), None)
                    .h(pad_h)
                    .fill(p.bg_base),
            )
        } else {
            // Steps scroll under it and soften into its fill rather than meeting a hard edge, and
            // shutting from there they slide away under it.
            trigger.stuck_shadow(rune::Shadow {
                y: 10.0,
                blur: 20.0,
                color: p.bg_base,
                ..Default::default()
            })
        };
    }
    trigger = match named {
        Some(a) => trigger.child(activity_words(s, p, key, &a)),
        None => trigger.child(used_words(s, p, key, &label(steps))),
    };
    // The arrow shows while the pointer is over the label, and always while open.
    let a = el()
        .key("arrow")
        .w(16.0)
        .h(24.0)
        .ml(2.0)
        .center()
        .child(arrow(p, open));
    trigger = trigger.child(if open || crate::style::hover_none() {
        a
    } else {
        a.group_opacity(0.0, 1.0)
    });
    let mut c = col().w_full().min_w(0.0).child(trigger);
    if open || shutting {
        // A file header in the steps sticks under the label and the gap under it.
        let top = crate::style::sticky_top();
        // The steps stack as growth rows on the fold's spring, so a step folding open or shut
        // in the middle slides the ones under it rather than moving them at once (t1484).
        // They're virtual rows: an open group of a thousand calls builds the ones in view, each
        // found again from the transcript by its place (`Loc`), never the whole turn's fold.
        let fold = crate::disclosure::fold(s.knobs());
        let edge = rune::StreamEdge {
            word_fade: 0.0,
            ..rune::edge::FEATHER
        };
        let items = std::rc::Rc::new(plan(steps));
        let flat = s.full_codemode(session) && !s.flatten_code_mode();
        let placement = super::super::script_output_for_steps(steps, flat);
        let mut after_refs: std::collections::HashSet<&str> = placement.after_changes.clone();
        after_refs.extend(extra_after.iter().copied());
        let edges: Vec<(f32, f32)> = items
            .iter()
            .map(|&(i, n)| {
                let slice = &steps[i..i + n];
                (
                    step_head(slice),
                    step_foot(
                        s,
                        session,
                        live,
                        slice,
                        &after_refs,
                        &placement.output_after,
                    ),
                )
            })
            .collect();
        let first_head = edges.first().map_or(TRIGGER_INSET, |&(h, _)| h);
        let last_foot = edges.last().map_or(TRIGGER_INSET, |&(_, f)| f);
        let top_gap = (GROUP_GAP - TRIGGER_INSET - first_head).max(0.0);
        let row_gaps: std::rc::Rc<Vec<f32>> = std::rc::Rc::new(
            items
                .iter()
                .enumerate()
                .map(|(j, _)| {
                    if j == 0 {
                        return 0.0;
                    }
                    (GROUP_GAP - edges[j - 1].1 - edges[j].0).max(0.0)
                })
                .collect(),
        );
        let pb = (TRIGGER_INSET - last_foot).max(0.0);
        let rail_top = top_gap + first_head;
        let rail_bottom = pb + last_foot;
        let after_ids: std::rc::Rc<std::collections::HashSet<String>> =
            std::rc::Rc::new(after_refs.into_iter().map(str::to_owned).collect());
        let output_after: std::rc::Rc<std::collections::HashMap<String, (String, String)>> =
            std::rc::Rc::new(
                placement
                    .output_after
                    .into_iter()
                    .map(|(k, (sid, text))| (k, (sid.to_owned(), text)))
                    .collect(),
            );
        let keys: std::rc::Rc<Vec<String>> =
            std::rc::Rc::new(items.iter().map(|&(i, _)| item_key(steps, at, i)).collect());
        let at: std::rc::Rc<[Loc]> = at.into();
        let flatten = s.flatten_code_mode();
        let version = (key, &*keys, flat, flatten);
        let (count, session, p, group_key) = (items.len(), session.to_owned(), *p, key.to_owned());
        let (row_keys, span) = (keys.clone(), turn);
        let list = col()
            .key("rows")
            .w_full()
            .transition(rune::Transition::none())
            .growth(rune::GrowthSpec { spring: fold, edge })
            .virtual_rows(
                count,
                36.0,
                move |_: &S, j| row_keys[j].clone().into(),
                move |s: &S, j| {
                    // Rows build after the group's row returns, maybe beside another timeline's.
                    crate::style::set_sticky_top(top);
                    let (i, n) = items[j];
                    let (built, closing) = s
                        .with_transcript(&session, |t| {
                            let messages = t.messages.get(span.clone())?;
                            let steps: Vec<Step> = at
                                .get(i..i + n)?
                                .iter()
                                .map(|l| l.step(messages, flat))
                                .collect::<Option<_>>()?;
                            let cx = crate::tools::Ctx {
                                session: &session,
                                live,
                                sticky: top + 28.0 + HEADER_PAD,
                            };
                            Some((
                                step_item(
                                    s,
                                    &p,
                                    cx,
                                    &group_key,
                                    &steps,
                                    live,
                                    fade,
                                    &after_ids,
                                    &output_after,
                                ),
                                closing_step(s, &group_key, &steps, &output_after),
                            ))
                        })
                        .flatten()
                        .unwrap_or_else(|| (col(), false));
                    // The gap is the row's own, so the list holds rows alone. Each step is the
                    // innermost owner of the row it opens, so it feathers its own moving edge, and
                    // one folding shut clips at once so its own height drop springs it.
                    let feather = s.knobs().get(&crate::disclosure::FOLD_FEATHER);
                    let row = col()
                        .w_full()
                        .pt(row_gaps[j])
                        .child(built)
                        .fold_glide(crate::disclosure::fold(s.knobs()))
                        .fold_feather(feather);
                    if closing { row.clip_soft(0.0) } else { row }
                },
            )
            .virtual_rows_version(version);
        // The rail only collapses open groups: while shutting it stays a plain line, so a click
        // mid-fold never re-opens the group (`nested-rail.ts`, #460).
        let rail = if open {
            crate::style::nested_rail(
                &p,
                rail_top,
                rail_bottom,
                crate::disclosure::collapse_group::<S>(key.to_owned()),
            )
        } else {
            let line = p.border.alpha(p.border.a * 0.5);
            el().key("rail")
                .pin(Some(2.0), Some(rail_top), None, Some(rail_bottom))
                .w(1.0)
                .fill(line)
        };
        let list = col()
            .key("steps")
            .w_full()
            .pt(top_gap)
            .pb(pb)
            .pl(14.0)
            .transition(rune::Transition::none())
            .child(rail)
            .child(list);
        // Shutting, the steps stay laid out below a row that is only the header, and the row's
        // clip folds them away as its height springs down to it. The box keeps the steps' path
        // the same either way, so they never remount on a press.
        let held = col()
            .key("steps-box")
            .w_full()
            .transition(rune::Transition::none());
        c = c.child(if open { held } else { held.h(0.0) }.child(list));
    }
    c
}

/// A step that is work running on, in an opened group: a background shell reporting back
/// (`ContextGroup`'s `WorkRun`). Subagents never join a group.
pub(super) fn is_work(st: &Step) -> bool {
    matches!(st, Step::Notice(n) if events::notice_event(n).is_some())
}

/// The disclosure a group folds by, which its row's clip watches (`timeline::wrap`): a group of
/// thoughts alone opens by its first thought's row (`r-{msg}-{index}`), work alone by the events
/// row it is (`{key}:events:{work}`), and anything else by the group's own key (`c-`).
pub fn group_disclosure_key(key: &str, steps: &[Step]) -> String {
    if let Some(Step::Thought { msg, index, .. }) = steps.first()
        && steps.iter().all(|st| matches!(st, Step::Thought { .. }))
    {
        return format!("r-{msg}-{index}");
    }
    if let Some(first) = steps.first().filter(|st| is_work(st))
        && steps.iter().all(is_work)
    {
        return format!("{key}:events:{}", work_key(first));
    }
    key.to_owned()
}

/// An open group's rows: each the step at its first index and how many steps it draws (plain
/// reads, file edits, named skills and work running on in a row share one).
fn plan(steps: &[Step]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < steps.len() {
        let run = |f: fn(&Step) -> bool| steps[i..].iter().take_while(|st| f(st)).count();
        let n = match &steps[i] {
            st if is_work(st) => run(is_work),
            Step::Thought { .. } => run(|st| matches!(st, Step::Thought { .. })),
            st if grouped_read(st) => run(grouped_read),
            st if file_like(st) => run(file_like),
            st if named_skill(st) => run(named_skill),
            _ => 1,
        };
        out.push((i, n));
        i += n;
    }
    out
}

/// The key of the group row whose first step is `steps[i]`, as [`step_item`] keys it: from
/// what the step is (an id, or its place in the transcript, `at`), never its place among the
/// group's steps, so a step joining the group above an open row never remounts the rows under it.
fn item_key(steps: &[Step], at: &[Loc], i: usize) -> String {
    match &steps[i] {
        st if is_work(st) => work_key(st),
        Step::Thought { msg, index, .. } => format!("r-{msg}-{index}"),
        Step::Notice(n) => format!("notice-{}", n.id),
        Step::Text { .. } => match at.get(i) {
            Some(l) => format!("text-{}-{}", l.entry, l.part),
            None => format!("text-{i}"),
        },
        st if grouped_read(st) => format!("reads-{}", st.tool_ref().map_or("", |t| t.id)),
        st if file_like(st) => format!("files-{}", file_key(st)),
        st if named_skill(st) => format!("skills-{}", st.tool_ref().map_or("", |t| t.id)),
        st if st.tool_ref().is_some() => format!("step-{}", st.tool_ref().map_or("", |t| t.id)),
        Step::Change { .. } => format!("files-{}", file_key(&steps[i])),
        _ => format!("step-{i}"),
    }
}
