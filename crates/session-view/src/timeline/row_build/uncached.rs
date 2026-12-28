use std::collections::HashMap;

use opencode_kit::model::{Message, Part, Transcript};
use rune::{El, col, text};

use super::visible_text;
use crate::TimelineHost;
use crate::palette::Pal;
use crate::style::UI;
use crate::timeline::group_hash::{extra_after_for, steps_from_locs};
use crate::timeline::{
    Place, Projection, ROW_BUILDS, RowContent, RowSpec, TurnRowKind, attachments, entries,
    footer_text, parts, prompt_meta, settled_tail, turn_of, turn_tail, user_bubble,
};
use crate::turns::{self, Block, Step};

impl RowSpec {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_uncached<S: TimelineHost>(
        &self,
        s: &S,
        p: &Pal,
        t: &Transcript,
        proj: &Projection,
        fade: f32,
        latest_copy: Option<usize>,
        k: &rune_knobs::Knobs,
    ) -> El {
        ROW_BUILDS.set(ROW_BUILDS.get() + 1);
        let el = match &self.content {
            RowContent::User {
                message,
                above,
                below,
                top,
                fold,
            } => match &t.messages[*message] {
                Message::User { id, text, .. } => {
                    let glow = s
                        .user_glow_at(id)
                        .map_or(0.0, |at| crate::knobs::glow(k, s.clock() - at));
                    let past = s.fold_user_messages()
                        && s.expanded().contains(&crate::fold::key(id))
                        && crate::fold::is_past(&t.session, id);
                    let run = Place {
                        above: *above,
                        below: *below,
                        top: *top,
                        fold: crate::fold::Fold {
                            viewport: fold.viewport,
                            past,
                        },
                    };
                    let bubble = user_bubble(
                        s,
                        p,
                        &t.session,
                        id,
                        text,
                        run,
                        glow,
                        None,
                        crate::user_parts::quotes_on_message(s, p, id, text, false),
                        &prompt_meta(s, t, Some(*message)),
                    );
                    if !s.assistive() {
                        return self.wrap(s, bubble);
                    }
                    return self.wrap_turn(
                        s,
                        turn_of(t, *message),
                        s.more_above(&t.session),
                        text,
                        bubble,
                    );
                }
                _ => unreachable!(),
            },
            RowContent::Pending {
                id,
                pending_key,
                above,
                below,
                top,
                fold,
            } => {
                let item = s
                    .inbox_for(&t.session)
                    .and_then(|i| i.items.iter().find(|i| &i.id == id));
                match item {
                    Some(item) => {
                        let cards =
                            crate::user_parts::quotes_on_message(s, p, id, &item.text, true);
                        let label = if cards.is_some() {
                            item.text.clone()
                        } else {
                            s.pending_steer_label(item)
                        };
                        let past = s.fold_user_messages()
                            && s.expanded().contains(&crate::fold::key(id))
                            && crate::fold::is_past(&t.session, id);
                        let run = Place {
                            above: *above,
                            below: *below,
                            top: *top,
                            fold: crate::fold::Fold {
                                viewport: fold.viewport,
                                past,
                            },
                        };
                        user_bubble(
                            s,
                            p,
                            &t.session,
                            id,
                            &label,
                            run,
                            0.0,
                            Some(pending_key),
                            cards,
                            &prompt_meta(s, t, None),
                        )
                    }
                    None => col(),
                }
            }
            RowContent::Notice {
                message,
                alongside,
                from,
                run,
                pt,
            } => match &t.messages[*message] {
                Message::Notice(n) => {
                    let along_n = alongside.and_then(|j| match &t.messages[j] {
                        Message::Notice(x) => Some(x),
                        _ => None,
                    });
                    let from_n = from.and_then(|j| match &t.messages[j] {
                        Message::Notice(x) => Some(x),
                        _ => None,
                    });
                    col()
                        .w_full()
                        .pt(*pt)
                        .child(crate::turn_errors::notice_with(
                            s, p, n, along_n, from_n, *run,
                        ))
                }
                _ => unreachable!(),
            },
            RowContent::PendingNotice(id, _, pt) => {
                match s
                    .inbox_for(&t.session)
                    .and_then(|i| i.waiting_notices().find(|n| n.id == *id))
                {
                    Some(n) => col().w_full().pt(*pt).child(crate::turn_errors::notice(
                        s,
                        p,
                        n,
                        crate::compaction::Run::default(),
                    )),
                    None => col(),
                }
            }
            RowContent::Error { message, pt } => match &t.messages[*message] {
                Message::Assistant(a) => crate::turn_errors::error(s, p, a).pt(*pt),
                _ => unreachable!(),
            },
            RowContent::Compaction {
                message,
                piece,
                run,
            } => match &t.messages[*message] {
                Message::Compaction(c) => crate::compaction::view(s, p, c, *piece, *run),
                _ => unreachable!(),
            },
            RowContent::PendingFooter => parts::pending_footer_row(s, p),
            RowContent::CompactionQueued(run) => crate::compaction::queued(s, p, *run),
            RowContent::TurnDivider(run) => crate::compaction::divider_of(
                s,
                p,
                text(opencode_i18n::t!("ui.message.interrupted"))
                    .key("label")
                    .font(UI)
                    .color(p.faint),
                *run,
            ),
            RowContent::TurnDiff {
                idle,
                from,
                files,
                pt,
            } => crate::turn_diff::view(s, p, &t.session, t.messages[*idle].id(), from, files, *pt),
            RowContent::TurnTail {
                run,
                reply,
                anchor,
                busy,
                tail,
            } => {
                let (el, fold) =
                    turn_tail(s, p, t, &self.key, run, *reply, *anchor, *busy, *tail, fade);
                return self.wrap_tail(s, el, fold);
            }
            RowContent::TurnFooter {
                reply,
                anchor,
                interrupted,
                sources,
            } => settled_tail(
                s,
                p,
                t,
                *reply,
                *anchor,
                *interrupted,
                *sources,
                reply.is_some() && latest_copy == *reply,
            ),
            RowContent::UserImages { id, pt } => attachments::view(s, p, id)
                .map_or_else(col, |a| col().w_full().child(a))
                .pt(*pt),
            RowContent::ToolImages { start, end, tools } => {
                let (end, _) = proj.turn_bounds(*start, *end, false);
                attachments::tool_images(s, p, &t.messages[*start..end], tools)
            }
            RowContent::TurnText {
                message,
                part,
                live,
                pt,
            } => match &t.messages[*message] {
                Message::Assistant(a) => match &a.parts[*part] {
                    Part::Text { text: body } => {
                        let paced = s.line_hold().paced(&t.session, &a.id, *part);
                        return self.text_row(
                            s,
                            p,
                            t,
                            *message,
                            *part,
                            visible_text(body, paced),
                            fade,
                            *live,
                            *pt,
                            footer_text(t, *message, *part),
                        );
                    }
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            },
            RowContent::Turn {
                start,
                end,
                block,
                kind,
                live,
                pt,
                loc,
                group,
                ..
            } => {
                let (end, live) = proj.turn_bounds(*start, *end, *live);
                let detail = s.timeline_detail();
                let script_diffs = s.full_codemode(&t.session);
                let flatten_cm = s.flatten_code_mode();
                let flat_exec = script_diffs && !flatten_cm;
                match kind {
                    TurnRowKind::Group { after_changes } => {
                        if let Some(at) = group
                            && let Some(last) = at.last()
                            && let Some(steps) = steps_from_locs(
                                at,
                                &t.messages[*start..*start + last.entry as usize + 1],
                                script_diffs,
                            )
                        {
                            let grp_end = *start + last.entry as usize + 1;
                            let extra_after = extra_after_for(&steps, flat_exec && *after_changes);
                            return self.wrap(
                                s,
                                turns::group(
                                    s,
                                    p,
                                    &t.session,
                                    &self.key,
                                    &steps,
                                    at,
                                    *start..grp_end,
                                    live,
                                    fade,
                                    &extra_after,
                                )
                                .pt(*pt),
                            );
                        }
                    }
                    TurnRowKind::Events => {
                        if let Some(at) = group
                            && let Some(last) = at.last()
                            && let Some(steps) = steps_from_locs(
                                at,
                                &t.messages[*start..*start + last.entry as usize + 1],
                                script_diffs,
                            )
                        {
                            return self.wrap(
                                s,
                                turns::events_row(s, p, &t.session, &self.key, &steps).pt(*pt),
                            );
                        }
                    }
                    TurnRowKind::Subagent => {
                        if let Some(at) = loc
                            && let Some(step) = at.step(&t.messages[*start..end], script_diffs)
                        {
                            return self
                                .wrap(s, turns::subagent_row(s, p, &t.session, &step).pt(*pt));
                        }
                    }
                    TurnRowKind::Question => {
                        if let Some(at) = loc
                            && let Some(Step::Tool {
                                id,
                                status,
                                input,
                                metadata,
                                ..
                            }) = at.step(&t.messages[*start..end], script_diffs)
                        {
                            return self.wrap(
                                s,
                                crate::question_row::view(
                                    s, p, &t.session, id, status, input, metadata,
                                )
                                .pt(*pt),
                            );
                        }
                    }
                    TurnRowKind::Thought { thinking } => {
                        if let Some(at) = group
                            && let Some(last) = at.last()
                            && let Some(steps) = steps_from_locs(
                                at,
                                &t.messages[*start..*start + last.entry as usize + 1],
                                script_diffs,
                            )
                        {
                            return self.wrap(
                                s,
                                turns::thought_row(s, p, &steps, live, *thinking, fade, *pt),
                            );
                        }
                    }
                    TurnRowKind::Calls {
                        kind: ckind,
                        after_changes,
                        script_loc,
                    } => {
                        if let Some(at) = group
                            && let Some(last) = at.last()
                        {
                            let slice = &t.messages[*start..*start + last.entry as usize + 1];
                            if let Some(steps) = steps_from_locs(at, slice, script_diffs) {
                                let after = flat_exec && *after_changes;
                                let script_step = script_loc
                                    .filter(|_| flat_exec)
                                    .and_then(|sl| sl.step(slice, script_diffs));
                                let out_after = match &script_step {
                                    Some(st) => turns::output_after_from_script(st, &steps),
                                    None => HashMap::new(),
                                };
                                return self.wrap(
                                    s,
                                    turns::calls_row(
                                        s, p, &t.session, *ckind, &steps, live, after, &out_after,
                                        *pt,
                                    ),
                                );
                            }
                        }
                    }
                    TurnRowKind::Fallback => {}
                }
                let blocks = turns::fold_with_flags(
                    &entries(&t.messages[*start..end], &detail),
                    live,
                    &detail,
                    script_diffs,
                    flatten_cm,
                );
                match blocks.get(*block) {
                    Some(Block::Text {
                        body,
                        live,
                        msg,
                        part,
                        ..
                    }) => {
                        let mi = start + msg;
                        let paced = s.line_hold().paced(&t.session, t.messages[mi].id(), *part);
                        return self.text_row(
                            s,
                            p,
                            t,
                            mi,
                            *part,
                            visible_text(body, paced),
                            fade,
                            *live,
                            *pt,
                            footer_text(t, mi, *part),
                        );
                    }
                    _ => turns::block_row(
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
                }
            }
        };
        self.wrap(s, el)
    }
}
