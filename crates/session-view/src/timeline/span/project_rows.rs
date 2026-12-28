use std::ops::Range;

use opencode_kit::model::{self, Message, Transcript};

use super::{Inputs, Open, SpanBuilder, SpanOut, TurnBuild, run_at, run_key};
use crate::TimelineHost;
use crate::compaction::Run;
use crate::detail::{Placement, notice_placement};
use crate::timeline::{
    RowContent, RowSpec, delivery, entries, interrupted, parts, prompt_images_in, prompts_join,
    rhythm, tail, turn_cache,
};
use crate::turns::{self, Entry};

/// The rows of messages `range` of `t`, spaced among themselves. A span that isn't the `last`
/// ends where the next starts ([`boundary`]): the turn before it ends there, and what follows the
/// transcript's end (the run's tail, the waiting steers) is the last span's.
pub(in super::super) fn project<S: TimelineHost>(
    s: &S,
    t: &Transcript,
    inp: &Inputs,
    range: Range<usize>,
    last: bool,
) -> SpanOut {
    let mut out = SpanBuilder::new();
    let shown = inp.shown;
    let messages = &t.messages[..shown];
    let detail = &inp.detail;
    let script_diffs = inp.full_codemode;
    let flatten_cm = inp.flatten_code_mode;
    let turn_diffs = inp.turn_diffs;
    // Rows stand above a span that doesn't start the transcript.
    let base = range.start > 0;
    let older = inp.older || base;
    let viewport = crate::fold::viewport(s, &t.session);
    let fold = |_: &str| crate::fold::Fold {
        viewport,
        past: false,
    };
    let mut turn_build = TurnBuild::Idle;
    // The run under way (`execution`): its first prompt and the files its steps changed.
    let mut run = if base {
        run_at(messages, range.start)
    } else {
        None
    };
    let mut open = Open {
        turn: messages
            .get(range.start)
            .map_or_else(String::new, |m| m.id().to_owned()),
        first: 0,
        reply: None,
        last_step: None,
        aborted: false,
    };
    let mut at = messages[range.clone()]
        .iter()
        .enumerate()
        .map(|(i, m)| (range.start + i, m))
        .peekable();
    while let Some((mi, m)) = at.next() {
        match m {
            Message::Assistant(a) => {
                // A reply doesn't join a shell command's turn.
                if matches!(turn_build, TurnBuild::Shell { .. }) {
                    turn_build.flush(
                        s,
                        t,
                        &mut out,
                        mi,
                        false,
                        detail,
                        script_diffs,
                        flatten_cm,
                        turn_diffs,
                    );
                }
                if matches!(turn_build, TurnBuild::Idle)
                    && let Some(hit) = turn_cache::prefix(
                        s,
                        t,
                        mi,
                        range.end,
                        detail,
                        script_diffs,
                        flatten_cm,
                        turn_diffs,
                        run.as_mut().filter(|_| turn_diffs).map(|r| &mut r.1),
                    )
                {
                    if let Some(ls) = hit.last_step {
                        open.last_step = Some(ls);
                    }
                    if let Some(lr) = hit.last_reply {
                        open.reply = Some(lr);
                    }
                    open.aborted = hit.aborted;
                    turn_build = TurnBuild::Assistant {
                        start: mi,
                        prefix_end: hit.cursor,
                        steps: Vec::new(),
                    };
                    let skip = hit.cursor - mi - 1;
                    if skip > 0 {
                        let _ = at.nth(skip - 1);
                    }
                    continue;
                }
                if let Some(r) = &mut run {
                    r.1.extend(a.changed.iter().cloned());
                }
                open.last_step = Some(mi);
                let step_aborted = a.failure.as_ref().is_some_and(|f| interrupted(&f.kind));
                if parts::last_reply_text(m).is_some() {
                    open.reply = Some(mi);
                }
                open.aborted = step_aborted;
                turn_build.push(mi, Entry::Step(a));
                // Steps after an interrupted one (the run went on after a stop) sit under an
                // Interrupted divider: the user stopped the turn, so the timeline confirms it
                // whatever the setting (`timeline-next/projection.ts`'s `turnRows`).
                if step_aborted && matches!(messages.get(mi + 1), Some(Message::Assistant(_))) {
                    turn_build.flush(
                        s,
                        t,
                        &mut out,
                        mi + 1,
                        false,
                        detail,
                        script_diffs,
                        flatten_cm,
                        turn_diffs,
                    );
                    out.push(RowSpec {
                        key: format!("d-{}", a.id),
                        content: RowContent::TurnDivider(Run::default()),
                        streaming: false,
                        under: 0.0,
                        divider: None,
                    });
                    open.reply = None;
                    open.aborted = false;
                }
            }
            // A run ends: with Changed files on, the files it changed list after its work.
            Message::Notice(n) if n.kind == model::NoticeKind::Idle => {
                match run.take().filter(|r| turn_diffs && !r.1.is_empty()) {
                    Some((from, files)) => {
                        turn_build.flush(
                            s,
                            t,
                            &mut out,
                            mi,
                            false,
                            detail,
                            script_diffs,
                            flatten_cm,
                            turn_diffs,
                        );
                        out.push(RowSpec {
                            key: format!("td-{}", n.id),
                            content: RowContent::TurnDiff {
                                idle: mi,
                                from,
                                files: files.into_iter().collect(),
                                pt: 16.0,
                            },
                            streaming: false,
                            under: 0.0,
                            divider: None,
                        });
                    }
                    None => turn_build.push_if_open(Entry::Idle),
                }
            }
            Message::Notice(n)
                if turn_build.is_open() || crate::detail::notice_folds(n, detail) =>
            {
                match notice_placement(n, detail) {
                    _ if crate::detail::notice_folds(n, detail) => {
                        turn_build.push(mi, Entry::Notice(n));
                    }
                    Placement::Hidden => turn_build.push_if_open(Entry::Skip),
                    _ => {
                        turn_build.flush(
                            s,
                            t,
                            &mut out,
                            mi,
                            false,
                            detail,
                            script_diffs,
                            flatten_cm,
                            turn_diffs,
                        );
                        out.push(RowSpec {
                            key: format!("n-{}", n.id),
                            content: RowContent::Notice {
                                message: mi,
                                alongside: None,
                                from: None,
                                run: Run::default(),
                                pt: rhythm::NOTICE_PT,
                            },
                            streaming: false,
                            under: 0.0,
                            divider: None,
                        });
                    }
                }
            }
            Message::Notice(n) => {
                if notice_placement(n, detail) == Placement::Separate {
                    out.push(RowSpec {
                        key: format!("n-{}", n.id),
                        content: RowContent::Notice {
                            message: mi,
                            alongside: None,
                            from: None,
                            run: Run::default(),
                            pt: rhythm::NOTICE_PT,
                        },
                        streaming: false,
                        under: 0.0,
                        divider: None,
                    });
                }
            }
            Message::User { id, .. } => {
                run.get_or_insert_with(|| (id.clone(), Default::default()));
                let end = delivery::end(
                    turn_build.prefix_range(),
                    turn_build.steps(),
                    messages,
                    mi,
                    detail,
                );
                let extra = if turn_build.is_open() {
                    entries(&messages[mi..end], detail)
                } else {
                    Vec::new()
                };
                turn_build.flush_extended(
                    s,
                    t,
                    &mut out,
                    extra,
                    end,
                    false,
                    detail,
                    script_diffs,
                    flatten_cm,
                    turn_diffs,
                );
                seal(s, t, &mut out, &open);
                let has_prior = out.has_prior();
                delivery::rows(
                    &mut out.pending,
                    has_prior,
                    messages,
                    mi..end,
                    older,
                    detail,
                    &fold,
                    inp.pending.first().copied().filter(|_| !inp.runs_off),
                );
                // The turn is its last prompt's: a steer joining a run of prompts opens its own.
                let turn = messages[mi..end].iter().rev().find_map(|m| match m {
                    Message::User { id, .. } => Some(id.clone()),
                    _ => None,
                });
                open = Open {
                    turn: turn.unwrap_or_else(|| id.clone()),
                    first: out.len(),
                    reply: None,
                    last_step: None,
                    aborted: false,
                };
                while at.next_if(|(i, _)| *i < end).is_some() {}
            }
            Message::Note { id, step, .. } => {
                turn_build.flush(
                    s,
                    t,
                    &mut out,
                    mi,
                    false,
                    detail,
                    script_diffs,
                    flatten_cm,
                    turn_diffs,
                );
                seal(s, t, &mut out, &open);
                open = Open {
                    turn: id.clone(),
                    first: out.len(),
                    reply: None,
                    last_step: None,
                    aborted: false,
                };
                let gap = if out.is_empty() && !base { 8.0 } else { 16.0 };
                out.shell_gaps.push((out.pending.len(), mi, gap));
                turn_build = TurnBuild::Shell {
                    start: mi,
                    steps: vec![Entry::Step(step)],
                };
            }
            Message::Compaction(c) => {
                turn_build.flush(
                    s,
                    t,
                    &mut out,
                    mi,
                    false,
                    detail,
                    script_diffs,
                    flatten_cm,
                    turn_diffs,
                );
                for piece in crate::compaction::pieces(c) {
                    out.push(RowSpec {
                        key: piece.key(&c.id),
                        content: RowContent::Compaction {
                            message: mi,
                            piece,
                            run: Run::default(),
                        },
                        streaming: false,
                        under: 0.0,
                        divider: None,
                    });
                }
            }
        }
    }
    if !last {
        // The next span's first prompt ends this span's turn, as it would mid-transcript.
        let end = delivery::end(
            turn_build.prefix_range(),
            turn_build.steps(),
            messages,
            range.end,
            detail,
        );
        let extra = if turn_build.is_open() {
            entries(&messages[range.end..end], detail)
        } else {
            Vec::new()
        };
        turn_build.flush_extended(
            s,
            t,
            &mut out,
            extra,
            end,
            false,
            detail,
            script_diffs,
            flatten_cm,
            turn_diffs,
        );
        seal(s, t, &mut out, &open);
        return out.finish(t);
    }
    let had_open_turn = turn_build.is_open();
    turn_build.flush(
        s,
        t,
        &mut out,
        shown,
        inp.busy && inp.revert.is_none(),
        detail,
        script_diffs,
        flatten_cm,
        turn_diffs,
    );
    // Background shells and subagents that came back wait, each a notice of its own, in the
    // order the server admitted them (`visibleTimelineMessages`): above the run's tail, where
    // each lands as it is delivered, under the same key.
    let notices: Vec<RowSpec> = match s.inbox_for(&t.session) {
        Some(i) if inp.revert.is_none() => i.waiting_notices().filter(|n| notice_placement(n, detail) != Placement::Hidden)
            .map(|n| {
                let subagent = matches!(n.kind, opencode_kit::model::NoticeKind::Finished(ref f) if f.subagent);
                RowSpec { key: turns::notice_row_key(n, detail), content: RowContent::PendingNotice(n.id.clone(), subagent, rhythm::NOTICE_PT), streaming: false, under: 0.0, divider: None }
            })
            .collect(),
        _ => Vec::new(),
    };
    let waits = !notices.is_empty();
    match inp.actions {
        Some(last) => {
            let at = out.tail_at(t, open.first);
            let reports = notices.len();
            out.bump_shells(at, reports + 1);
            out.pending.splice(at..at, notices);
            let at = at + reports;
            let tail = out.tail_extra(t, at);
            out.pending.insert(
                at,
                RowSpec {
                    key: format!("tail-{}", open.turn),
                    content: RowContent::TurnTail {
                        run: run_key(messages, &open.turn),
                        reply: open.reply,
                        anchor: last,
                        busy: inp.busy,
                        tail,
                    },
                    streaming: false,
                    under: 0.0,
                    divider: None,
                },
            );
            if let Some(RowSpec {
                content: RowContent::TurnDiff { pt, .. },
                ..
            }) = out.pending.get_mut(at + 1)
            {
                let text = open
                    .reply
                    .and_then(|i| parts::last_reply_text(&t.messages[i]));
                let interrupted =
                    !inp.busy && (inp.stopped || crate::run_state::aborted(&t.messages[last]));
                let sources = !inp.busy
                    && open
                        .reply
                        .is_some_and(|i| parts::sources_of(s, t, i).is_some());
                let footer = tail::lane_footer(text, open.reply.is_some(), interrupted, sources);
                let lane_h = (tail + crate::working::LANE).max(footer);
                *pt = (*pt - (lane_h - footer).max(0.0)).max(0.0);
            }
        }
        None => {
            seal(s, t, &mut out, &open);
            out.pending.extend(notices);
        }
    }
    if let Some(id) = inp.queued {
        out.push(RowSpec {
            key: format!("cmpq-{id}"),
            content: RowContent::CompactionQueued(Run::default()),
            streaming: false,
            under: 0.0,
            divider: None,
        });
    }
    let mut prev = match messages.last() {
        Some(Message::User { text, .. }) if !had_open_turn && !inp.runs_off && !waits => {
            Some(text.as_str())
        }
        _ => None,
    };
    let pending = &inp.pending;
    let last_run = (1..pending.len())
        .rev()
        .find(|&k| !prompts_join(&pending[k - 1].text, pending[k]))
        .unwrap_or(0);
    let mut head = String::new();
    for (k, item) in pending.iter().enumerate() {
        let above = prev.is_some_and(|x| prompts_join(x, item));
        let below = pending
            .get(k + 1)
            .is_some_and(|n| prompts_join(&item.text, n));
        if !above || head.is_empty() {
            head.clone_from(&item.id);
        }
        let pending_key = if k >= last_run {
            format!("pending-{}", t.session)
        } else {
            format!("pending-{head}")
        };
        let has_prior = out.has_prior();
        let top = prompt_images_in(&mut out.pending, &item.id, older || has_prior, above);
        out.push(RowSpec {
            key: format!("u-{}", item.id),
            content: RowContent::Pending {
                id: item.id.clone(),
                pending_key,
                above,
                below,
                top,
                fold: fold(&item.id),
            },
            streaming: false,
            under: 0.0,
            divider: None,
        });
        prev = Some(&item.text);
    }
    if !pending.is_empty() {
        out.push(RowSpec {
            key: format!("pending-footer-{}", t.session),
            content: RowContent::PendingFooter,
            streaming: false,
            under: 0.0,
            divider: None,
        });
    }
    out.finish(t)
}

/// Seals turn `open`: a finished turn with a reply or interruption ends in its settled footer
/// (`RowContent::TurnFooter`) under its work (`tail_at`), keeping the `tail-{turn}` key it had
/// while running so it stays where it stood.
fn seal<S: TimelineHost>(s: &S, t: &Transcript, out: &mut SpanBuilder, open: &Open) {
    if open.reply.is_none() && !open.aborted {
        return;
    }
    let at = out.tail_at(t, open.first);
    out.bump_shells(at, 1);
    let anchor = open.reply.or(open.last_step).unwrap_or(0);
    let sources = !open.aborted
        && open
            .reply
            .is_some_and(|i| parts::sources_of(s, t, i).is_some());
    out.pending.insert(
        at,
        RowSpec {
            key: format!("tail-{}", open.turn),
            content: RowContent::TurnFooter {
                reply: open.reply,
                anchor,
                interrupted: open.aborted,
                sources,
            },
            streaming: false,
            under: 0.0,
            divider: None,
        },
    );
}
