use opencode_kit::model::{Part, ToolStatus};

use super::{
    Block, Calls, Entry, Loc, LocKind, Step, all_notices, all_thoughts, codemode,
    events_of_notices, file_tool, grouped_read, launched, live_thinking_shows, notice_row_key,
    take_tail, thought_row_key,
};
use crate::activity::{events, rules};
use crate::detail::{Category, Detail, Placement};

/// Like [`fold_with`], gated by `script_diffs` (the server's `full_codemode` flag,
/// `opencode#66509`) and `flatten_code_mode` (`opencode#67515`): with `flatten_code_mode`,
/// scripts flatten into native rows while `script_diffs` keeps script file diff cards active.
pub fn fold_with_flags<'a>(
    entries: &[Entry<'a>],
    live: bool,
    detail: &Detail,
    script_diffs: bool,
    flatten_code_mode: bool,
) -> Vec<Block<'a>> {
    let execute_block = script_diffs && !flatten_code_mode;
    let commentary = commentary(entries, !live);
    let mut out: Vec<Block<'a>> = Vec::new();
    let mut group: Vec<Step<'a>> = Vec::new();
    let mut at: Vec<Loc> = Vec::new();
    let mut key: Option<String> = None;
    // A group takes the key its first step seeded; one no step used (a live thought row's, or
    // one a separate block split off) never leaks past it.
    let flush = |out: &mut Vec<Block<'a>>,
                 group: &mut Vec<Step<'a>>,
                 at: &mut Vec<Loc>,
                 key: &mut Option<String>| {
        let seeded = key.take();
        if !group.is_empty() {
            out.push(Block::Group {
                key: seeded.unwrap_or_else(|| String::from("c-")),
                steps: std::mem::take(group),
                at: std::mem::take(at),
            });
        }
    };
    // An events block joins the one before it only while nothing came between.
    let push_event = |out: &mut Vec<Block<'a>>, key: String, step: Step<'a>, loc: Loc| {
        let notice = matches!(step, Step::Notice(_));
        match out.last_mut() {
            Some(Block::Events {
                steps, at: locs, ..
            }) if events_of_notices(steps) == notice => {
                steps.push(step);
                locs.push(loc);
            }
            _ => out.push(Block::Events {
                key,
                steps: vec![step],
                at: vec![loc],
            }),
        }
    };
    let last = entries.iter().rposition(|e| matches!(e, Entry::Step(_)));
    for (mi, e) in entries.iter().enumerate() {
        let a = match e {
            Entry::Notice(n) => {
                // Background work reporting back (`groupNotices`): a subagent's report is a row of
                // its own; a shell's, right after the group that started it, finishes there, else
                // it is an event of its own.
                if let Some(ev) = events::notice_event(n) {
                    if ev.kind == events::Kind::Subagent {
                        flush(&mut out, &mut group, &mut at, &mut key);
                        out.push(Block::Subagent {
                            key: notice_row_key(n, detail),
                            step: Step::Notice(n),
                            at: Loc {
                                entry: mi as u32,
                                part: 0,
                                kind: LocKind::Notice,
                            },
                        });
                    } else if !ev.failed && launched(&group, &ev) {
                        group.push(Step::Notice(n));
                        at.push(Loc {
                            entry: mi as u32,
                            part: 0,
                            kind: LocKind::Notice,
                        });
                    } else {
                        flush(&mut out, &mut group, &mut at, &mut key);
                        push_event(
                            &mut out,
                            notice_row_key(n, detail),
                            Step::Notice(n),
                            Loc {
                                entry: mi as u32,
                                part: 0,
                                kind: LocKind::Notice,
                            },
                        );
                    }
                    continue;
                }
                if all_thoughts(&group) {
                    flush(&mut out, &mut group, &mut at, &mut key);
                }
                if group.is_empty() {
                    key = Some(format!("c-{}", n.id));
                }
                group.push(Step::Notice(n));
                at.push(Loc {
                    entry: mi as u32,
                    part: 0,
                    kind: LocKind::Notice,
                });
                continue;
            }
            Entry::Skip | Entry::Idle => continue,
            Entry::Step(a) => *a,
        };
        let live_msg = live && Some(mi) == last;
        // Keys count each kind apart, as the server's ordinals do: a thought arriving or
        // showing up in a refetched copy doesn't re-key the answer beside it.
        let (mut texts, mut thoughts) = (0, 0);
        for (pi, part) in a.parts.iter().enumerate() {
            let is_last = live_msg && pi + 1 == a.parts.len();
            // The group's key is its first step's: only that one formats it.
            let fold_in = |group: &mut Vec<Step<'a>>,
                           at: &mut Vec<Loc>,
                           key: &mut Option<String>,
                           first: &dyn Fn() -> String,
                           step: Step<'a>,
                           kind: LocKind| {
                if key.is_none() {
                    *key = Some(first());
                }
                group.push(step);
                at.push(Loc {
                    entry: mi as u32,
                    part: pi as u32,
                    kind,
                });
            };
            match part {
                Part::Text { text } => {
                    let n = texts;
                    texts += 1;
                    // An empty text part shows nothing, live or not: its row arrives with its
                    // first words.
                    if text.trim().is_empty() {
                        continue;
                    }
                    // A provider can stream a partial answer and then fail.  The server keeps
                    // that partial text beside the structured error, and a retry can leave
                    // several such steps in one turn.  Showing those fragments makes a failed
                    // image request look like several successful generations, especially when
                    // the fragment contains `attachment://...` or `sandbox:` links that have no
                    // persisted bytes.  The error row below is the authoritative result for a
                    // failed step, so do not publish its prose as a completed answer.
                    if a.error.is_some() {
                        continue;
                    }
                    let placement = if commentary.binary_search(&(mi, pi)).is_ok() {
                        detail.placement(Category::Commentary)
                    } else {
                        Placement::Separate
                    };
                    match placement {
                        Placement::Hidden => {}
                        Placement::Grouped => fold_in(
                            &mut group,
                            &mut at,
                            &mut key,
                            &|| format!("c-{}-t{n}", a.id),
                            Step::Text { body: text },
                            LocKind::Direct,
                        ),
                        Placement::Separate => {
                            flush(&mut out, &mut group, &mut at, &mut key);
                            out.push(Block::Text {
                                key: format!("t-{}-{n}", a.id),
                                body: text,
                                msg: mi,
                                part: pi,
                                live: is_last,
                            });
                        }
                    }
                }
                Part::Reasoning {
                    text,
                    started,
                    completed,
                } => {
                    let n = thoughts;
                    thoughts += 1;
                    if detail.placement(Category::Thinking) == Placement::Hidden {
                        continue;
                    }
                    let step = Step::thought(&a.id, n, text, *started, *completed);
                    // The thought the model is writing stands at the end of the turn, even before
                    // its first words (`textShows`, `stepEvent`'s `reasoning`), after the finished
                    // thoughts it follows with nothing between (`projection.ts:568-575`, `before`).
                    let grouped = detail.placement(Category::Thinking) == Placement::Grouped;
                    // A thought that ended with no words still ends the running turn: it reads as
                    // Thinking until the next part arrives, rather than leaving its row for a
                    // moment before that part takes it.
                    if is_last && (completed.is_none() || text.trim().is_empty()) {
                        if grouped {
                            // Grouped (default): the unified status lane (`WordMorph`) rolls
                            // Working <-> Thinking (+ live heading) in one slot without mounting a
                            // separate floating Thinking row above Working.
                            if all_notices(&group) {
                                flush(&mut out, &mut group, &mut at, &mut key);
                            }
                            if group.is_empty() && key.is_none() {
                                key = Some(format!("c-{}-{n}", a.id));
                            }
                            if !text.trim().is_empty() {
                                fold_in(
                                    &mut group,
                                    &mut at,
                                    &mut key,
                                    &|| format!("c-{}-{n}", a.id),
                                    step,
                                    LocKind::Thought(n as u32),
                                );
                            }
                            continue;
                        }
                        let (mut steps, mut locs, _kept) =
                            take_tail(&mut out, &mut group, &mut at, &mut key);
                        flush(&mut out, &mut group, &mut at, &mut key);
                        steps.push(step);
                        locs.push(Loc {
                            entry: mi as u32,
                            part: pi as u32,
                            kind: LocKind::Thought(n as u32),
                        });
                        let key = thought_row_key(&steps);
                        out.push(Block::Thought {
                            key,
                            steps,
                            at: locs,
                            live: true,
                        });
                        continue;
                    }
                    if text.trim().is_empty() {
                        // It still seeds the activity group's key, as it did while it ran, so
                        // the group a call after it opens is the row its Thinking stood on.
                        if grouped && group.is_empty() && key.is_none() {
                            key = Some(format!("c-{}-{n}", a.id));
                        }
                        continue;
                    }
                    match detail.placement(Category::Thinking) {
                        Placement::Grouped => {
                            if all_notices(&group) {
                                flush(&mut out, &mut group, &mut at, &mut key);
                            }
                            fold_in(
                                &mut group,
                                &mut at,
                                &mut key,
                                &|| format!("c-{}-{n}", a.id),
                                step,
                                LocKind::Thought(n as u32),
                            )
                        }
                        // A thought right after a row of thoughts joins it (`projection.ts:956-988`).
                        _ if group.is_empty()
                            && matches!(out.last(), Some(Block::Thought { live: false, .. })) =>
                        {
                            if let Some(Block::Thought {
                                steps, at: locs, ..
                            }) = out.last_mut()
                            {
                                steps.push(step);
                                locs.push(Loc {
                                    entry: mi as u32,
                                    part: pi as u32,
                                    kind: LocKind::Thought(n as u32),
                                });
                            }
                        }
                        _ => {
                            flush(&mut out, &mut group, &mut at, &mut key);
                            out.push(Block::Thought {
                                key: format!("th-{}-{n}", a.id),
                                steps: vec![step],
                                at: vec![Loc {
                                    entry: mi as u32,
                                    part: pi as u32,
                                    kind: LocKind::Thought(n as u32),
                                }],
                                live: false,
                            });
                        }
                    }
                }
                Part::Tool {
                    id,
                    name,
                    title,
                    status,
                    input,
                    files,
                    metadata,
                } => {
                    if name == "execute"
                        && let Some(flat_parts) = codemode::shared_execute_parts(
                            id,
                            status,
                            metadata,
                            files,
                            script_diffs,
                            execute_block,
                        )
                    {
                        let (calls, errors): (Vec<_>, Vec<_>) = flat_parts
                            .iter()
                            .cloned()
                            .partition(|p| !p.id.ends_with(":error"));
                        for p in calls {
                            let loc_kind =
                                p.id.rsplit(":call:")
                                    .next()
                                    .and_then(|s| s.parse::<u32>().ok())
                                    .map_or(LocKind::Direct, LocKind::FlattenedCall);
                            place_tool(
                                &mut out,
                                &mut group,
                                &mut at,
                                &mut key,
                                detail,
                                (mi, pi),
                                Step::Synthetic(p),
                                loc_kind,
                            );
                        }
                        if script_diffs {
                            place_changes(
                                &mut out,
                                &mut group,
                                &mut at,
                                &mut key,
                                detail,
                                (mi, pi),
                                (&a.id, id, name, status, metadata),
                            );
                        }
                        for p in errors {
                            place_tool(
                                &mut out,
                                &mut group,
                                &mut at,
                                &mut key,
                                detail,
                                (mi, pi),
                                Step::Synthetic(p),
                                LocKind::FlattenedError,
                            );
                        }
                        continue;
                    }
                    let rule = rules::rule(name, input);
                    let empty = input.as_object().is_none_or(|o| o.is_empty());
                    if rule.hidden {
                        continue;
                    }
                    if rules::stopped(status, metadata) && empty {
                        if script_diffs {
                            place_changes(
                                &mut out,
                                &mut group,
                                &mut at,
                                &mut key,
                                detail,
                                (mi, pi),
                                (&a.id, id, name, status, metadata),
                            );
                        }
                        continue;
                    }
                    if rule.alone {
                        if !matches!(status, ToolStatus::Pending | ToolStatus::Running) {
                            flush(&mut out, &mut group, &mut at, &mut key);
                            out.push(Block::Question {
                                id,
                                status,
                                input,
                                metadata,
                                at: Loc {
                                    entry: mi as u32,
                                    part: pi as u32,
                                    kind: LocKind::Direct,
                                },
                            });
                        }
                        continue;
                    }
                    let step = Step::Tool {
                        id,
                        name,
                        title,
                        status,
                        files,
                        input,
                        metadata,
                    };
                    place_tool(
                        &mut out,
                        &mut group,
                        &mut at,
                        &mut key,
                        detail,
                        (mi, pi),
                        step,
                        LocKind::Direct,
                    );
                    if script_diffs {
                        place_changes(
                            &mut out,
                            &mut group,
                            &mut at,
                            &mut key,
                            detail,
                            (mi, pi),
                            (&a.id, id, name, status, metadata),
                        );
                    }
                }
            }
        }
    }
    // When Thinking stands apart (Separate), the trailing thoughts read as a live Thinking row.
    // When Grouped (default), the unified status lane (`TurnTail`) owns and expands the trailing
    // thoughts in place, so they never duplicate inside the activity group above it.
    let live_thinking = live && live_thinking_shows(detail);
    let (tail, tail_at, _kept) = if live_thinking {
        take_tail(&mut out, &mut group, &mut at, &mut key)
    } else {
        (Vec::new(), Vec::new(), None)
    };
    flush(&mut out, &mut group, &mut at, &mut key);
    if !tail.is_empty() && detail.placement(Category::Thinking) == Placement::Separate {
        let key = thought_row_key(&tail);
        out.push(Block::Thought {
            key,
            steps: tail,
            at: tail_at,
            live: true,
        });
    }
    out
}

/// Places one direct or flattened tool step according to `detail` (`turnRows`, `opencode#67341`).
#[allow(clippy::too_many_arguments)]
fn place_tool<'a>(
    out: &mut Vec<Block<'a>>,
    group: &mut Vec<Step<'a>>,
    at: &mut Vec<Loc>,
    key: &mut Option<String>,
    detail: &Detail,
    (mi, pi): (usize, usize),
    step: Step<'a>,
    loc_kind: LocKind,
) {
    let Some(t) = step.tool_ref() else { return };
    let rule = rules::rule(t.name, t.input);
    if rule.hidden {
        return;
    }
    let id = t.id.to_owned();
    let failed = rules::failed(t.name, t.status, t.metadata);
    let placement = detail.placement(rule.category);
    let flush = |out: &mut Vec<Block<'a>>,
                 group: &mut Vec<Step<'a>>,
                 at: &mut Vec<Loc>,
                 key: &mut Option<String>| {
        let seeded = key.take();
        if !group.is_empty() {
            out.push(Block::Group {
                key: seeded.unwrap_or_else(|| String::from("c-")),
                steps: std::mem::take(group),
                at: std::mem::take(at),
            });
        }
    };
    if rule.category == Category::Subagents {
        if placement != Placement::Hidden {
            flush(out, group, at, key);
            out.push(Block::Subagent {
                key: format!("a-{id}"),
                step,
                at: Loc {
                    entry: mi as u32,
                    part: pi as u32,
                    kind: loc_kind,
                },
            });
        }
        return;
    }
    match placement {
        Placement::Hidden => {}
        Placement::Grouped if rule.layout != rules::Layout::Event || !failed => {
            if key.is_none() {
                *key = Some(format!("c-{id}"));
            }
            group.push(step);
            at.push(Loc {
                entry: mi as u32,
                part: pi as u32,
                kind: loc_kind,
            });
        }
        _ if rule.layout == rules::Layout::Event => {
            flush(out, group, at, key);
            let loc = Loc {
                entry: mi as u32,
                part: pi as u32,
                kind: loc_kind,
            };
            let notice = matches!(step, Step::Notice(_));
            match out.last_mut() {
                Some(Block::Events {
                    steps, at: locs, ..
                }) if events_of_notices(steps) == notice => {
                    steps.push(step);
                    locs.push(loc);
                }
                _ => out.push(Block::Events {
                    key: format!("c-ev-{id}"),
                    steps: vec![step],
                    at: vec![loc],
                }),
            }
        }
        _ => {
            flush(out, group, at, key);
            let loc = Loc {
                entry: mi as u32,
                part: pi as u32,
                kind: loc_kind,
            };
            let kind = if grouped_read(&step) {
                Calls::Reads
            } else if !failed && file_tool(&step) {
                Calls::Files
            } else {
                Calls::One
            };
            match out.last_mut() {
                Some(Block::Calls {
                    kind: k,
                    steps,
                    at: locs,
                    ..
                }) if *k == kind && kind != Calls::One => {
                    steps.push(step);
                    locs.push(loc);
                }
                _ => out.push(Block::Calls {
                    key: format!("p-{id}"),
                    kind,
                    steps: vec![step],
                    at: vec![loc],
                }),
            }
        }
    }
}

/// A script's changes, right after it, placed by the Edits setting even where the script itself
/// hides (`scriptChangeItems`, `placeScriptChange`): in the group, beside the files edited around
/// them, or not at all. `(mi, pi)`: the script's entry and part.
#[allow(clippy::type_complexity)]
fn place_changes<'a>(
    out: &mut Vec<Block<'a>>,
    group: &mut Vec<Step<'a>>,
    at: &mut Vec<Loc>,
    key: &mut Option<String>,
    detail: &Detail,
    (mi, pi): (usize, usize),
    (msg, id, name, status, metadata): (&'a str, &'a str, &str, &ToolStatus, &'a serde_json::Value),
) {
    let placement = detail.placement(Category::Edit);
    if placement == Placement::Hidden {
        return;
    }
    for (k, file) in rules::script_changes(name, status, metadata) {
        let step = Step::Change {
            msg,
            script: id,
            index: k,
            file,
        };
        if placement == Placement::Grouped {
            if group.is_empty() {
                *key = Some(format!("c-{msg}-{id}-f{k}"));
            }
            group.push(step);
            at.push(Loc {
                entry: mi as u32,
                part: pi as u32,
                kind: LocKind::Change(k as u32),
            });
            continue;
        }
        if !group.is_empty() {
            let key = key.take().unwrap_or_else(|| String::from("c-"));
            out.push(Block::Group {
                key,
                steps: std::mem::take(group),
                at: std::mem::take(at),
            });
        }
        let loc = Loc {
            entry: mi as u32,
            part: pi as u32,
            kind: LocKind::Change(k as u32),
        };
        match out.last_mut() {
            Some(Block::Calls {
                kind: Calls::Files,
                steps,
                at: locs,
                ..
            }) => {
                steps.push(step);
                locs.push(loc);
            }
            _ => out.push(Block::Calls {
                key: format!("p-{msg}-{id}-f{k}"),
                kind: Calls::Files,
                steps: vec![step],
                at: vec![loc],
            }),
        }
    }
}

/// The turn's commentary (`turnCommentary`, `session-ui/src/timeline/commentary.ts`,
/// anomalyco/opencode#64917), by entry and part, run by run: a prompt starts a turn, but wake-ups
/// from watches, subagents and jobs add idle-bounded runs to it, and each run keeps its own answer
/// out of the activity group. A run an idle marker closed is settled; the turn's last run is
/// settled once the turn is (`settled`). Sorted, for `binary_search`.
fn commentary(entries: &[Entry], settled: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    for (i, e) in entries.iter().enumerate() {
        if matches!(e, Entry::Idle) {
            run_commentary(entries, from..i, true, &mut out);
            from = i + 1;
        }
    }
    run_commentary(entries, from..entries.len(), settled, &mut out);
    out
}

/// One run's commentary (`runCommentary`): provider `native.phase` labels take precedence over
/// tool order (`commentary` always groups, `final_answer` never groups); otherwise text before
/// the run's last tool call is commentary. A `settled` run whose every visible text would be
/// commentary keeps its last as the answer, so an interrupted or tool-ending run still leaves
/// something to read.
fn run_commentary(
    entries: &[Entry],
    run: std::ops::Range<usize>,
    settled: bool,
    out: &mut Vec<(usize, usize)>,
) {
    use opencode_kit::model::TextPhase;
    let parts = || {
        entries[run.clone()]
            .iter()
            .zip(run.clone())
            .flat_map(|(e, mi)| {
                let step = match e {
                    Entry::Step(a) => Some(*a),
                    Entry::Notice(_) | Entry::Skip | Entry::Idle => None,
                };
                step.into_iter().flat_map(move |a| {
                    a.parts
                        .iter()
                        .enumerate()
                        .map(move |(pi, p)| ((mi, pi), p, a.text_phase(pi)))
                })
            })
    };
    let last_tool = parts()
        .rfind(|(_, p, _)| matches!(p, Part::Tool { .. }))
        .map(|(at, _, _)| at);
    let start = out.len();
    for (at, p, phase) in parts() {
        if !matches!(p, Part::Text { .. }) {
            continue;
        }
        let is_commentary = phase == Some(TextPhase::Commentary)
            || (phase != Some(TextPhase::FinalAnswer) && last_tool.is_some_and(|lt| at < lt));
        if is_commentary {
            out.push(at);
        }
    }
    if start == out.len() {
        return;
    }
    let slice = &out[start..];
    let has_answer = parts().any(|(at, p, _)| {
        matches!(p, Part::Text { text } if !text.trim().is_empty())
            && slice.binary_search(&at).is_err()
    });
    if settled && !has_answer {
        let last_visible = parts()
            .rfind(|(_, p, _)| matches!(p, Part::Text { text } if !text.trim().is_empty()))
            .map(|(at, _, _)| at);
        if let Some(answer) = last_visible
            && let Some(i) = out[start..].iter().position(|t| *t == answer)
        {
            out.remove(start + i);
        }
    }
}
