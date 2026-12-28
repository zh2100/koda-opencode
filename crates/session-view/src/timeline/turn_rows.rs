use super::{RowContent, RowSpec, TurnRowKind, attachments, interrupted, rhythm};
use crate::turns::{self, Block, Entry, Step};

/// Space above a turn's row (`rhythm` respaces it under a row it knows), as Desktop spaces assistant parts (`session-timeline-row.tsx:696-700`):
/// none under the prompt but a text part's own 24 (`message-part.css:569-571`), 8 between two
/// tools, 16 before anything else.
pub fn part_gap(prev: Option<bool>, tool: bool) -> f32 {
    match prev {
        None if !tool => 24.0,
        None => 0.0,
        Some(true) if tool => 8.0,
        Some(_) => 16.0,
    }
}

/// A turn's rows, `steps` being its messages `start..end` one for one. `live`: these steps end
/// the transcript and the last one is still running.
#[allow(clippy::too_many_arguments)]
pub fn turn_rows(
    out: &mut Vec<RowSpec>,
    steps: &[Entry],
    start: usize,
    end: usize,
    live: bool,
    detail: &crate::detail::Detail,
    script_diffs: bool,
    flatten_cm: bool,
) {
    let blocks = turns::fold_with_flags(steps, live, detail, script_diffs, flatten_cm);
    let script_links = turns::script_placement_locs(&blocks);
    let direct = end - start == steps.len();
    // Whether the row above was a tool; `None` above the turn's first row.
    let mut prev: Option<bool> = None;
    for (i, b) in blocks.into_iter().enumerate() {
        let tool = !matches!(b, Block::Text { .. });
        let pt = part_gap(prev, tool);
        let shimmers = match &b {
            Block::Thought {
                live: thinking,
                steps,
                ..
            } => {
                *thinking
                    || (live
                        && steps
                            .iter()
                            .any(|st| matches!(st, Step::Thought { secs: None, .. })))
            }
            Block::Group { steps, .. } => {
                live && !steps.is_empty()
                    && steps.iter().all(|st| matches!(st, Step::Thought { .. }))
                    && steps
                        .iter()
                        .any(|st| matches!(st, Step::Thought { secs: None, .. }))
            }
            _ => false,
        };
        let (after_changes, script_loc) = script_links.get(i).copied().unwrap_or((false, None));
        let (kind, loc, group) = if direct {
            match &b {
                Block::Group { at, .. } => (
                    TurnRowKind::Group { after_changes },
                    None,
                    Some(std::rc::Rc::new(at.clone())),
                ),
                Block::Events { at, .. } => (
                    TurnRowKind::Events,
                    None,
                    Some(std::rc::Rc::new(at.clone())),
                ),
                Block::Subagent { at, .. } => (TurnRowKind::Subagent, Some(*at), None),
                Block::Question { at, .. } => (TurnRowKind::Question, Some(*at), None),
                Block::Thought {
                    at, live: thinking, ..
                } => (
                    TurnRowKind::Thought {
                        thinking: *thinking,
                    },
                    None,
                    Some(std::rc::Rc::new(at.clone())),
                ),
                Block::Calls { kind: k, at, .. } => (
                    TurnRowKind::Calls {
                        kind: *k,
                        after_changes,
                        script_loc,
                    },
                    None,
                    Some(std::rc::Rc::new(at.clone())),
                ),
                Block::Text { .. } => (TurnRowKind::Fallback, None, None),
            }
        } else {
            (TurnRowKind::Fallback, None, None)
        };
        let fold = match &b {
            Block::Group { key, steps, .. } => turns::group_disclosure_key(key, steps),
            _ => String::new(),
        };
        let content = RowContent::Turn {
            start,
            end,
            block: i,
            kind,
            live,
            shimmers,
            pt,
            edges: rhythm::block_edges(&b),
            loc,
            group,
            fold,
        };
        match b {
            Block::Group { key, steps, .. } => {
                // An open group's steps arrive whole: as a streaming row, opening one paced its
                // height at text-reveal speeds (seconds for a long group) and shutting snapped.
                out.push(RowSpec {
                    streaming: false,
                    content,
                    key,
                    under: 0.0,
                    divider: None,
                });
                // A group shows all of its calls' images once in a single gallery below the group,
                // open or closed (`context-group.tsx:370-373`, opencode#66430).
                let tools = attachments::group_tool_image_ids(&steps);
                if let Some(first) = tools.first() {
                    let key = format!("ti-{first}");
                    let content = RowContent::ToolImages { start, end, tools };
                    out.push(RowSpec {
                        key,
                        content,
                        streaming: false,
                        under: 0.0,
                        divider: None,
                    });
                }
            }
            Block::Text {
                key,
                msg,
                part,
                live,
                ..
            } => {
                let content = if end - start == steps.len() {
                    RowContent::TurnText {
                        message: start + msg,
                        part,
                        live,
                        pt,
                    }
                } else {
                    content
                };
                out.push(RowSpec {
                    content,
                    key,
                    streaming: live,
                    under: 0.0,
                    divider: None,
                });
            }
            Block::Events { key, .. } | Block::Subagent { key, .. } => out.push(RowSpec {
                key,
                content,
                streaming: false,
                under: 0.0,
                divider: None,
            }),
            Block::Question { id, .. } => out.push(RowSpec {
                key: format!("q-{id}"),
                content,
                streaming: false,
                under: 0.0,
                divider: None,
            }),
            Block::Thought { key, .. } | Block::Calls { key, .. } => out.push(RowSpec {
                key,
                content,
                streaming: false,
                under: 0.0,
                divider: None,
            }),
        }
        prev = Some(tool);
    }
    // Like Desktop, only the turn's last step reports its error, 24 below the work above it. A
    // running step's retry shows in the turn's tail (`tail::turn_tail`), so nothing mounts as it
    // starts or clears.
    let Some((at, a)) = steps.iter().enumerate().rev().find_map(|(i, e)| match e {
        Entry::Step(a) => Some((i, *a)),
        _ => None,
    }) else {
        return;
    };
    let message = start + at;
    if live && a.retry.is_some() {
        return;
    }
    if a.error.is_some() && !a.failure.as_ref().is_some_and(|f| interrupted(&f.kind)) {
        // 24 below what's above it (`pt-6`), until `rhythm` respaces it.
        out.push(RowSpec {
            key: format!("e-{}", a.id),
            content: RowContent::Error { message, pt: 24.0 },
            streaming: false,
            under: 0.0,
            divider: None,
        });
    }
}
