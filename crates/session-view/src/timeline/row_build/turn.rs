use std::collections::HashMap;

use opencode_kit::model::Transcript;
use rune::{El, col};

use crate::TimelineHost;
use crate::activity::label::step_event;
use crate::detail::Category;
use crate::palette::Pal;
use crate::timeline::group_hash::{
    self, RowMemoContext, calls_busy, extra_after_for, steps_from_locs, steps_have_async_markdown,
    steps_may_have_math,
};
use crate::timeline::{Projection, ROW_BUILDS, RowContent, RowSpec, TurnRowKind, entries};
use crate::turns::{self, Step};

impl RowSpec {
    /// A turn that cannot be memoized falls through to the regular row builder.
    pub(super) fn memo_turn<S: TimelineHost>(
        &self,
        s: &S,
        p: &Pal,
        t: &Transcript,
        proj: &Projection,
        fade: f32,
        cx: RowMemoContext<'_>,
    ) -> Option<El> {
        let RowContent::Turn {
            start,
            end,
            block,
            kind,
            live,
            shimmers,
            pt,
            loc,
            group,
            ..
        } = &self.content
        else {
            return None;
        };
        let (end, live) = proj.turn_bounds(*start, *end, *live);
        let shimmers = *shimmers && live;
        let detail = s.timeline_detail();
        let script_diffs = s.full_codemode(&t.session);
        let flatten_cm = s.flatten_code_mode();
        let flat_exec = script_diffs && !flatten_cm;
        let turn_cx = cx.turn(s, detail, script_diffs, flatten_cm);
        match kind {
            TurnRowKind::Group { after_changes } if !shimmers => {
                let disclosure = self.disclosure();
                let open = s.expanded().contains(&disclosure);
                let shutting = !open && crate::disclosure::is_shutting(s, &disclosure);
                let after = flat_exec && *after_changes;
                let range = group
                    .as_ref()
                    .and_then(|at| at.first().zip(at.last()))
                    .map_or(*start..end, |(first, last)| {
                        *start + first.entry as usize..*start + last.entry as usize + 1
                    });
                let mut can_memo = true;
                let open_aux = if open || shutting {
                    match group.as_ref().and_then(|at| {
                        steps_from_locs(at, &t.messages[*start..range.end], script_diffs)
                    }) {
                        Some(steps) => {
                            if steps_may_have_math(&steps)
                                && let Some(m) = s.math_client()
                            {
                                m.hold();
                            }
                            if steps_have_async_markdown(&steps) || calls_busy(&steps, live) {
                                can_memo = false;
                                None
                            } else {
                                Some(cx.tools_aux(s, Some(&self.key), &steps))
                            }
                        }
                        None => {
                            can_memo = false;
                            None
                        }
                    }
                } else {
                    None
                };
                if can_memo {
                    let slice_hash = if open || shutting {
                        group_hash::detail_of(
                            s,
                            t,
                            range.clone(),
                            &detail,
                            script_diffs,
                            flatten_cm,
                        )
                    } else {
                        group_hash::of(
                            s,
                            t,
                            range.clone(),
                            group.is_some(),
                            &detail,
                            script_diffs,
                            flatten_cm,
                        )
                    };
                    let ver = (
                        turn_cx,
                        slice_hash,
                        (open || shutting).then_some((*start, range.end)),
                        (group.is_none().then_some(*block), group),
                        [live, open, shutting, after],
                        [pt.to_bits(), fade.to_bits()],
                        s.expanded().stamp("r-"),
                        open_aux,
                    );
                    return Some(rune::memo(self.key.clone(), ver, || {
                        ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                        if let Some(at) = group
                            && let Some(steps) =
                                steps_from_locs(at, &t.messages[*start..range.end], script_diffs)
                        {
                            let extra_after = extra_after_for(&steps, after);
                            return self.wrap(
                                s,
                                turns::group(
                                    s,
                                    p,
                                    &t.session,
                                    &self.key,
                                    &steps,
                                    at,
                                    *start..range.end,
                                    live,
                                    fade,
                                    &extra_after,
                                )
                                .pt(*pt),
                            );
                        }
                        let blocks = turns::fold_with_flags(
                            &entries(&t.messages[*start..end], &detail),
                            live,
                            &detail,
                            script_diffs,
                            flatten_cm,
                        );
                        self.wrap(
                            s,
                            turns::block_row(
                                s,
                                p,
                                &t.session,
                                &blocks,
                                *block,
                                *start..end,
                                live,
                                fade,
                                *pt,
                                flat_exec,
                            ),
                        )
                    }));
                }
            }
            TurnRowKind::Events => {
                if let Some(at) = group
                    && let Some((first, last)) = at.first().zip(at.last())
                {
                    let range = *start + first.entry as usize..*start + last.entry as usize + 1;
                    let open = s.expanded().contains(&self.key);
                    let shutting = !open && crate::disclosure::is_shutting(s, &self.key);
                    let ver = (
                        turn_cx,
                        group_hash::of(
                            s,
                            t,
                            range.clone(),
                            true,
                            &detail,
                            script_diffs,
                            flatten_cm,
                        ),
                        group,
                        pt.to_bits(),
                        [open, shutting],
                    );
                    return Some(rune::memo(self.key.clone(), ver, || {
                        ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                        let Some(steps) =
                            steps_from_locs(at, &t.messages[*start..range.end], script_diffs)
                        else {
                            return self.wrap(s, col());
                        };
                        self.wrap(
                            s,
                            turns::events_row(s, p, &t.session, &self.key, &steps).pt(*pt),
                        )
                    }));
                }
            }
            TurnRowKind::Subagent => {
                if let Some(at) = loc {
                    let mi = *start + at.entry as usize;
                    if let Some(step) = at.step(
                        &t.messages[*start..(mi + 1).min(t.messages.len())],
                        script_diffs,
                    ) {
                        let resolved = step_event(&step).and_then(|e| {
                            let title = e.title.as_deref().unwrap_or("");
                            s.resolve_subagent(&t.session, e.session.as_deref(), title)
                                .map(str::to_owned)
                                .filter(|_| s.can_open_subagent())
                        });
                        let ver = (
                            turn_cx,
                            group_hash::detail_of(
                                s,
                                t,
                                mi..mi + 1,
                                &detail,
                                script_diffs,
                                flatten_cm,
                            ),
                            *at,
                            resolved,
                            s.can_open_subagent(),
                            pt.to_bits(),
                        );
                        return Some(rune::memo(self.key.clone(), ver, || {
                            ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                            let Some(step) = at.step(
                                &t.messages[*start..(mi + 1).min(t.messages.len())],
                                script_diffs,
                            ) else {
                                return self.wrap(s, col());
                            };
                            self.wrap(s, turns::subagent_row(s, p, &t.session, &step).pt(*pt))
                        }));
                    }
                }
            }
            TurnRowKind::Question => {
                if let Some(at) = loc {
                    let mi = *start + at.entry as usize;
                    if let Some(Step::Tool { id, .. }) = at.step(
                        &t.messages[*start..(mi + 1).min(t.messages.len())],
                        script_diffs,
                    ) {
                        let qkey = format!("question-{id}");
                        let open = crate::disclosure::is_open(s, &qkey, true);
                        let shutting = crate::disclosure::is_shutting(s, &qkey);
                        let err_stamp = s.expanded().stamp(&crate::tools::key(id));
                        let ver = (
                            turn_cx,
                            group_hash::detail_of(
                                s,
                                t,
                                mi..mi + 1,
                                &detail,
                                script_diffs,
                                flatten_cm,
                            ),
                            *at,
                            ([open, shutting], err_stamp),
                            pt.to_bits(),
                            (
                                s.tool_row_action_version(id),
                                s.session_directory(&t.session),
                                crate::copied::current(s),
                            ),
                        );
                        return Some(rune::memo(self.key.clone(), ver, || {
                            ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                            let Some(Step::Tool {
                                id,
                                status,
                                input,
                                metadata,
                                ..
                            }) = at.step(
                                &t.messages[*start..(mi + 1).min(t.messages.len())],
                                script_diffs,
                            )
                            else {
                                return self.wrap(s, col());
                            };
                            self.wrap(
                                s,
                                crate::question_row::view(
                                    s, p, &t.session, id, status, input, metadata,
                                )
                                .pt(*pt),
                            )
                        }));
                    }
                }
            }
            TurnRowKind::Thought { thinking } if !shimmers => {
                if let Some(at) = group
                    && let Some((first, last)) = at.first().zip(at.last())
                {
                    let range = *start + first.entry as usize..*start + last.entry as usize + 1;
                    if let Some(steps) =
                        steps_from_locs(at, &t.messages[*start..range.end], script_diffs)
                    {
                        let rkey = match steps.first() {
                            Some(Step::Thought { msg, index, .. }) => {
                                format!("r-{msg}-{index}")
                            }
                            _ => String::new(),
                        };
                        let open = !rkey.is_empty()
                            && crate::disclosure::is_open(
                                s,
                                &rkey,
                                live && *thinking && detail.expanded(Category::Thinking),
                            );
                        let shutting = !rkey.is_empty() && crate::disclosure::is_shutting(s, &rkey);
                        if (open || shutting)
                            && steps_may_have_math(&steps)
                            && let Some(m) = s.math_client()
                        {
                            m.hold();
                        }
                        if !(open || shutting) || !steps_have_async_markdown(&steps) {
                            let copied = (open || shutting).then(|| crate::copied::current(s));
                            let ver = (
                                turn_cx,
                                group_hash::of(
                                    s,
                                    t,
                                    range.clone(),
                                    true,
                                    &detail,
                                    script_diffs,
                                    flatten_cm,
                                ),
                                group,
                                [live, *thinking, open, shutting],
                                [pt.to_bits(), fade.to_bits()],
                                copied,
                            );
                            return Some(rune::memo(self.key.clone(), ver, || {
                                ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                                let Some(steps) = steps_from_locs(
                                    at,
                                    &t.messages[*start..range.end],
                                    script_diffs,
                                ) else {
                                    return self.wrap(s, col());
                                };
                                self.wrap(
                                    s,
                                    turns::thought_row(s, p, &steps, live, *thinking, fade, *pt),
                                )
                            }));
                        }
                    }
                }
            }
            TurnRowKind::Calls {
                kind: ckind,
                after_changes,
                script_loc,
            } => {
                if let Some(at) = group
                    && let Some((first, last)) = at.first().zip(at.last())
                {
                    let lo_entry = script_loc.map_or(first.entry, |sl| sl.entry.min(first.entry));
                    let hi_entry = script_loc.map_or(last.entry, |sl| sl.entry.max(last.entry));
                    let range = *start + lo_entry as usize..*start + hi_entry as usize + 1;
                    if let Some(steps) =
                        steps_from_locs(at, &t.messages[*start..range.end], script_diffs)
                        && !calls_busy(&steps, live)
                    {
                        let after = flat_exec && *after_changes;
                        let eff_script = script_loc.filter(|_| flat_exec);
                        let aux = cx.tools_aux(s, Some(&self.key), &steps);
                        let ver = (
                            turn_cx,
                            group_hash::detail_of(
                                s,
                                t,
                                range.clone(),
                                &detail,
                                script_diffs,
                                flatten_cm,
                            ),
                            (group, *ckind, after, eff_script),
                            live,
                            pt.to_bits(),
                            aux,
                        );
                        return Some(rune::memo(self.key.clone(), ver, || {
                            ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                            let slice = &t.messages[*start..range.end];
                            let Some(steps) = steps_from_locs(at, slice, script_diffs) else {
                                return self.wrap(s, col());
                            };
                            let script_step =
                                eff_script.and_then(|sl| sl.step(slice, script_diffs));
                            let out_after = match &script_step {
                                Some(st) => turns::output_after_from_script(st, &steps),
                                None => HashMap::new(),
                            };
                            self.wrap(
                                s,
                                turns::calls_row(
                                    s, p, &t.session, *ckind, &steps, live, after, &out_after, *pt,
                                ),
                            )
                        }));
                    }
                }
            }
            _ => {}
        }
        None
    }
}
