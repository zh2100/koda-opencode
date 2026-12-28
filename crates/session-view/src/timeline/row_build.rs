//! Per-row memoized element builders for [`RowSpec::build`].
//!
//! Every `RowContent::Turn` variant (`Group`, `Events`, `Subagent`, `Question`, `Thought`, `Calls`)
//! reconstructs its own `Step`s directly from `loc` / `group: Rc<Vec<Loc>>` over its narrow message
//! span, eliminating whole-turn `turns::fold_with_flags` on row build, and keys its `rune::memo` on
//! its own slice rather than the growing turn's `*end`.

use std::hash::{Hash, Hasher};

use opencode_kit::model::{self, Message, Part, Transcript};
use rune::{El, col};

use super::group_hash::{RowMemoContext, has_async_markdown};
use super::{
    EAGER_ROWS, Place, Projection, ROW_BUILDS, RowContent, RowSpec, footer_text, parts, prompt_dir,
    prompt_meta, reply_hover, rhythm, settled_tail, turn_of, turn_tail, user_bubble,
};
use crate::TimelineHost;
use crate::detail::Category;
use crate::palette::Pal;
use crate::run_state::{LiveActivity, TurnTailState};

mod turn;
mod uncached;

// Like PacedMarkdown (packages/session-ui/src/message/message-content.tsx), key the
// Markdown on the text shown. A delta can arrive before another word is revealed.
fn visible_text(body: &str, paced: Option<usize>) -> &str {
    paced.and_then(|n| body.get(..n)).unwrap_or(body)
}

impl RowSpec {
    /// The room under what the row shows: to the row below, and over a divider's words.
    pub(crate) fn room_under<S: TimelineHost>(&self, s: &S) -> f32 {
        self.under
            + self
                .divider
                .map_or(0.0, |beside| crate::compaction::side(s, beside))
    }

    /// The visible text of part `part` of message `mi`. The text a turn's footer copies
    /// shares its tail's hover (`reply_hover`), the tail being a row of its own under it.
    #[allow(clippy::too_many_arguments)]
    fn text_row<S: TimelineHost>(
        &self,
        s: &S,
        p: &Pal,
        t: &Transcript,
        mi: usize,
        part: usize,
        body: &str,
        fade: f32,
        live: bool,
        pt: f32,
        footer: bool,
    ) -> El {
        let message = t.messages[mi].id();
        let prompt = prompt_dir(t, mi);
        let trim_bottom = rhythm::prose_bottom_trim(body);
        let md_el =
            super::markdown_view_find(s, p, &self.key, body, fade, live, Some(message), prompt);
        let md_el = if trim_bottom > 0.0 {
            md_el.mb(-trim_bottom)
        } else {
            md_el
        };
        let words = col().w_full().pt(pt).child(md_el);
        let row = self.wrap(s, words);
        match reply_hover(t, mi, part, live, footer) {
            Some(group) => row
                .hover_group_shared(group)
                .hover_motion(crate::style::INSTANT, crate::style::INSTANT),
            None => row,
        }
    }

    #[allow(clippy::too_many_lines)]
    pub fn build<S: TimelineHost>(
        &self,
        s: &S,
        p: &Pal,
        t: &Transcript,
        proj: &Projection,
        fade: f32,
        latest_copy: Option<usize>,
    ) -> El {
        let eager = EAGER_ROWS.get();
        let k = s.knobs();
        let cx = RowMemoContext::new(self, s, p, t);
        if !eager {
            match &self.content {
                RowContent::TurnText {
                    message,
                    part,
                    live,
                    pt,
                } => {
                    if let Message::Assistant(a) = &t.messages[*message]
                        && let Some(Part::Text { text: body }) = a.parts.get(*part)
                    {
                        let paced = s.line_hold().paced(&t.session, &a.id, *part);
                        let body = visible_text(body, paced);
                        let may_ui = crate::genui::may_have_ui(body, *live);
                        let ui_on = may_ui && s.code_block_lang("ui");
                        let dw = if body.contains("mermaid") || ui_on {
                            crate::genui::width(s).to_bits()
                        } else {
                            0
                        };
                        let line = (crate::experiments::version_key(k), paced);
                        let has_fence = rhythm::may_have_fence(body);
                        let copied = has_fence.then(|| crate::copied::current(s));
                        let wrap = has_fence.then(|| {
                            let default = s.wrap_code_blocks();
                            let overrides = s
                                .code_wrap_overrides()
                                .filter(|m| !m.is_empty())
                                .map(|m| {
                                    let mut v: Vec<(String, bool)> = m
                                        .iter()
                                        .filter(|(k, _)| {
                                            k.strip_prefix(self.key.as_str()).is_some_and(|rest| {
                                                rest.starts_with(':')
                                                    || rest.starts_with("-md-")
                                                    || rest.starts_with("-v-")
                                            })
                                        })
                                        .map(|(k, &on)| (k.clone(), on))
                                        .collect();
                                    v.sort();
                                    v
                                })
                                .unwrap_or_default();
                            (default, overrides)
                        });
                        let has_math = rune_kit::math::may_have_math(body);
                        if has_math && let Some(m) = s.math_client() {
                            m.hold();
                        }
                        let math_gen = has_math.then(|| rune_kit::math::version(&self.key));
                        let footer = footer_text(t, *message, *part);
                        let favicons = footer
                            && k.get(&crate::knobs::SOURCES_ENABLED) > 0.5
                            && k.get(&crate::knobs::SOURCES_ICONS) > 0.5;
                        let pictures = (body.contains("![") || body.contains("://") || favicons)
                            .then(|| {
                                let m = s.media_store();
                                let directory =
                                    s.active_session_id().and_then(|id| s.session_directory(id));
                                (
                                    m.markdown.version(),
                                    m.viewing.as_ref().map(|v| v.id.clone()),
                                    directory,
                                    favicons,
                                )
                            });
                        let own = reply_hover(t, *message, *part, *live, footer);
                        let chips = body
                            .contains("ses_")
                            .then(|| crate::session_chips::version(s, body));
                        let code = (!*live && body.contains('`')).then(|| s.code_links_version());
                        let videos =
                            (!*live && opencode_kit::path::mentions_video(body)).then(|| {
                                (
                                    s.media_store().videos.version(),
                                    s.active_session_id().and_then(|id| s.session_directory(id)),
                                )
                            });
                        let ver = (
                            cx.base,
                            body,
                            [*live, ui_on],
                            [pt.to_bits(), fade.to_bits()],
                            dw,
                            s.diagrams().hidden_in(body),
                            line,
                            (
                                copied,
                                wrap,
                                math_gen,
                                pictures,
                                footer,
                                chips,
                                own,
                                (code, videos),
                            ),
                        );
                        return rune::memo(self.key.clone(), ver, || {
                            ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                            if has_math {
                                return rune_kit::math::collect(&self.key, || {
                                    self.text_row(
                                        s, p, t, *message, *part, body, fade, *live, *pt, footer,
                                    )
                                });
                            }
                            self.text_row(s, p, t, *message, *part, body, fade, *live, *pt, footer)
                        });
                    }
                }
                RowContent::Turn { .. } => {
                    if let Some(row) = self.memo_turn(s, p, t, proj, fade, cx) {
                        return row;
                    }
                }
                RowContent::User {
                    message,
                    above,
                    below,
                    top,
                    fold,
                } => {
                    if let Message::User { id, text, .. } = &t.messages[*message]
                        && s.user_glow_at(id).is_none()
                        && !s.user_menu_open_on(id)
                        && model::user_comments(id).is_empty()
                        && opencode_kit::mention::user_mentions(id).is_empty()
                        && !text.contains("ses_")
                    {
                        let prompt = crate::fold::key(id);
                        let open = s.expanded().contains(&prompt);
                        let fold_user = s.fold_user_messages();
                        let past = fold_user && open && crate::fold::is_past(&t.session, id);
                        let resolved_fold = crate::fold::Fold {
                            viewport: fold.viewport,
                            past,
                        };
                        let shutting = crate::disclosure::is_shutting(s, &prompt);
                        let quotes = s.expanded().stamp(&format!("quote-open:{id}:"));
                        let meta = prompt_meta(s, t, Some(*message));
                        let (turn, more) = if s.assistive() {
                            (turn_of(t, *message), s.more_above(&t.session))
                        } else {
                            ((0, 0), false)
                        };
                        let ver = (
                            cx.base,
                            id.as_str(),
                            text.as_str(),
                            [
                                *above,
                                *below,
                                past,
                                fold_user,
                                open,
                                shutting,
                                s.smooth_timeline(),
                                s.assistive(),
                            ],
                            quotes,
                            [fold.viewport.to_bits(), top.to_bits()],
                            s.user_status_version(id),
                            &meta,
                            (turn, more),
                        );
                        return rune::memo(self.key.clone(), ver, || {
                            ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                            let run = Place {
                                above: *above,
                                below: *below,
                                top: *top,
                                fold: resolved_fold,
                            };
                            self.wrap_turn(
                                s,
                                turn,
                                more,
                                text,
                                user_bubble(
                                    s, p, &t.session, id, text, run, 0.0, None, None, &meta,
                                ),
                            )
                        });
                    }
                }
                RowContent::TurnFooter {
                    reply,
                    anchor,
                    interrupted,
                    sources,
                } => {
                    let keep_copy = reply.is_some() && latest_copy == *reply;
                    let meta = reply.map(|i| parts::reply_meta(s, t, i));
                    let chip = reply
                        .filter(|_| *sources && !*interrupted)
                        .and_then(|i| parts::sources_of(s, t, i));
                    let favicons = (chip.is_some() && k.get(&crate::knobs::SOURCES_ICONS) > 0.5)
                        .then(|| s.media_store().markdown.version());
                    let footer_ver = s.message_footer_version();
                    let footer_info = (footer_ver != 0)
                        .then(|| super::tail::turn_footer_info(t, reply.unwrap_or(*anchor), true))
                        .flatten();
                    let ids = (t.messages[*anchor].id(), reply.map(|i| t.messages[i].id()));
                    let ver = (
                        cx.base,
                        ids,
                        [*interrupted, *sources, keep_copy],
                        crate::copied::current(s),
                        (meta, chip),
                        (favicons, footer_ver, footer_info),
                    );
                    return rune::memo(self.key.clone(), ver, || {
                        ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                        self.wrap(
                            s,
                            settled_tail(
                                s,
                                p,
                                t,
                                *reply,
                                *anchor,
                                *interrupted,
                                *sources,
                                keep_copy,
                            ),
                        )
                    });
                }
                RowContent::TurnTail {
                    run,
                    reply,
                    anchor,
                    busy,
                    tail,
                } => {
                    let session = t.session.as_str();
                    let anchor_msg = &t.messages[*anchor];
                    let has_text = reply.is_some();
                    let copy_id = t.messages[reply.unwrap_or(*anchor)].id();
                    let is_active = s.active_session_id() == Some(session);
                    let tk = format!("{session}\u{0}{run}");
                    let draining = reply
                        .is_some_and(|i| s.line_hold().is_draining(session, t.messages[i].id()));
                    let settling = s.working_state().is_settling(session, run);
                    let raw_busy = *busy || draining;
                    let eff_busy = raw_busy || settling;
                    let run_st = s.run_state(session);
                    let tail_state = if settling && !raw_busy {
                        TurnTailState::Live(
                            s.working_state()
                                .settling_activity(session)
                                .unwrap_or(LiveActivity::Working),
                        )
                    } else {
                        TurnTailState::of(run_st, eff_busy, anchor_msg)
                    };
                    let shown = !eff_busy && has_text;
                    let interrupted = matches!(tail_state, TurnTailState::Interrupted);
                    let detail = s.timeline_detail();
                    let fades_mask = super::tail::sync_fades(
                        s,
                        session,
                        &tk,
                        tail_state,
                        &detail,
                        shown,
                        interrupted,
                        has_text,
                    );
                    let footer_vis = fades_mask.is_some_and(|m| m[2]);
                    let words = crate::working::status(s, session, run_st);
                    let is_thinking =
                        matches!(tail_state, TurnTailState::Live(LiveActivity::Thinking));
                    let mut live_thought_async = false;
                    let live_thought_ver = (is_thinking
                        && detail.placement(Category::Thinking)
                            == crate::detail::Placement::Grouped)
                        .then(|| {
                            let revert = s.session_revert(session);
                            let lt = crate::working::live_thoughts(
                                &t.messages[..t.visible_len(revert)],
                                &detail,
                            )?;
                            let default_open = detail.expanded(Category::Thinking);
                            let open = lt.has_details
                                && crate::disclosure::is_open(s, &lt.key, default_open);
                            let closing = lt.has_details
                                && !open
                                && crate::disclosure::is_shutting(s, &lt.key);
                            if open || closing {
                                if lt
                                    .parts
                                    .iter()
                                    .any(|pt| rune_kit::math::may_have_math(pt.body))
                                    && let Some(m) = s.math_client()
                                {
                                    m.hold();
                                }
                                live_thought_async =
                                    lt.parts.iter().any(|pt| has_async_markdown(pt.body));
                            }
                            let body_hash = (open || closing).then(|| {
                                let mut h = std::hash::DefaultHasher::new();
                                fade.to_bits().hash(&mut h);
                                for part in &lt.parts {
                                    (part.body, part.streaming).hash(&mut h);
                                }
                                h.finish()
                            });
                            Some((lt.key, lt.heading, lt.has_details, open, closing, body_hash))
                        })
                        .flatten();
                    if !live_thought_async {
                        let launch_ver = is_active.then(|| {
                            let f = &s.working_state().fades;
                            (
                                self.key
                                    .strip_prefix("tail-")
                                    .is_some_and(|turn| f.launched(turn)),
                                f.launches(),
                            )
                        });
                        let retry_stamp =
                            matches!(tail_state, TurnTailState::Live(LiveActivity::Retrying))
                                .then(|| {
                                    crate::run_state::open_retry(t, s.session_revert(session))
                                        .map(|r| crate::turn_errors::retry_copy_for(s, r))
                                })
                                .flatten();
                        let sources_on = k.get(&crate::knobs::SOURCES_ENABLED) > 0.5;
                        let sources = (sources_on && !interrupted)
                            .then(|| reply.and_then(|i| parts::sources_of(s, t, i)))
                            .flatten();
                        let favicons = (sources.is_some()
                            && k.get(&crate::knobs::SOURCES_ICONS) > 0.5)
                            .then(|| s.media_store().markdown.version());
                        let last_text = reply.and_then(|i| parts::last_reply_text(&t.messages[i]));
                        let copy_y = parts::footer_top(last_text, sources.is_some());
                        let footer = super::tail::lane_footer(
                            last_text,
                            has_text,
                            interrupted,
                            sources.is_some(),
                        );
                        let meta = reply
                            .filter(|_| shown || interrupted || footer_vis)
                            .map(|i| parts::reply_meta(s, t, i));
                        let copied = crate::copied::is_copied(s, &format!("copy-{copy_id}"));
                        let footer_ver = s.message_footer_version();
                        let footer_info = (footer_ver != 0)
                            .then(|| {
                                super::tail::turn_footer_info(t, reply.unwrap_or(*anchor), !*busy)
                            })
                            .flatten();
                        let tail_geom = (
                            [
                                tail.to_bits(),
                                copy_y.to_bits(),
                                footer.to_bits(),
                                crate::knobs::actions_tail(k).duration.to_bits(),
                            ],
                            crate::knobs::working_knobs_stamp(k),
                        );
                        let working_ver = (
                            s.working_state().since(session).map(f64::to_bits),
                            s.working_state().label(),
                            is_active.then(|| s.working_state().transition_gen()),
                        );
                        let ver = (
                            cx.turn(s, detail, s.full_codemode(session), s.flatten_code_mode()),
                            run.as_str(),
                            copy_id,
                            [*busy, draining, settling, has_text, is_active, copied],
                            (run_st, tail_state, words, fades_mask, working_ver),
                            tail_geom,
                            (
                                live_thought_ver,
                                launch_ver,
                                retry_stamp,
                                sources,
                                favicons,
                                meta,
                            ),
                            (
                                s.turn_tail_extra_version(session),
                                footer_ver,
                                footer_info,
                                (footer_ver != 0).then_some(eff_busy),
                            ),
                        );
                        return rune::memo(self.key.clone(), ver, || {
                            ROW_BUILDS.set(ROW_BUILDS.get() + 1);
                            let (el, fold) = turn_tail(
                                s, p, t, &self.key, run, *reply, *anchor, *busy, *tail, fade,
                            );
                            self.wrap_tail(s, el, fold)
                        });
                    }
                }
                _ => {}
            }
        }
        self.build_uncached(s, p, t, proj, fade, latest_copy, k)
    }
}
