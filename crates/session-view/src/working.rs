//! The Working row under a running turn: Desktop's label, with a smooth sweep
//! of light across the words, tuned by the Working knobs (⌘⇧K, Working).
//!
//! The sweep is loops the renderer runs by itself, so nothing lays out again per frame. Its
//! rhythm is keyed to the run rather than to when a node mounted: [`sync`] notes when each
//! session's run started, and a loop that mounts mid-run waits for its place (a slide's
//! `delay`). A new label keeps the same nodes (the drum's live face keeps one key), so their
//! loops carry on at the same phase (`LoopTrack::retime`) and the light never goes dark.
//!
//! Under Reduce Motion the label stands still: Rune holds an endless slide at its midpoint
//! (`LoopTrack::offset`), which would leave the light parked mid-word.
//!
//! The active session's last lane fades Working and Interrupted on [`Fade`] tracks: what the
//! server brings lands in a commit no input caused, which mounts and unmounts at once. Its
//! words change in one slot ([`WordMorph`]), and "Waiting for shell" or Thinking holds a moment
//! when the run drops back to Working ([`Hold`]), so calls and thoughts back to back don't flap
//! the line.

mod label;
pub use label::{
    Band, COPY, COPY_AT, COPY_GLYPH, H, LANE, LANE_PAD, LANE_TEXT_BOTTOM, LANE_TEXT_TOP, LINE,
    ROW_TOP, Run, band, colors, row, shimmer, width,
};
use label::{band_of, finish_pass};

use std::collections::HashMap;

mod fade;
mod heading;
pub use fade::{Fade, Fades};
pub use heading::{STAGGER as HEADING_STAGGER, heading_row, heading_row_with, reasoning_heading};

use crate::TimelineHost;
use crate::run_state::{LiveActivity, SessionRunState};

/// Explicit turn-end handoff state machine synchronizing `Working -> Copy` with the streaming
/// reply row's `GrowTrack` visual landing (`El::on_growth_settled`), capped at 280 ms.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Handoff {
    #[default]
    Idle,
    /// Turn is actively running or Adaptive Drip is still draining buffered bytes.
    Active {
        session: String,
        run_key: String,
        saw_reply: bool,
    },
    /// Server & Drip finished; waiting for `El::on_growth_settled` (max 280 ms safety cap) so
    /// `Working -> Copy` runs on a completely still frame.
    Settling {
        session: String,
        run_key: String,
        deadline: f64,
    },
    /// Visual ink landed (or unpinned / Esc / Reduced Motion / tool-only bypassed settling).
    Settled { session: String, run_key: String },
}

/// Hard upper bound (seconds) waiting for `El::on_growth_settled` before releasing `Copy`.
const SETTLE_CAP: f64 = 0.28;

#[derive(Default)]
pub struct Working {
    /// When each session's current run started, on the app clock: a session listed is live.
    since: HashMap<String, f64>,
    /// A label in place of "Working" (the storybook's L).
    label: Option<&'static str>,
    /// The sweep across a change of label.
    relabeled: Relabel,
    /// The active session's status words while it runs, as [`sync`] last saw them: when they
    /// change mid-run ("Working" to "Waiting for shell"), the sweep's pass finishes over them.
    shown: Option<(String, &'static str)>,
    /// Working's words and Interrupted fading on the active session's last lane.
    pub fades: Fades,
    /// "Waiting for shell" holding after its call returned.
    hold: Hold,
    /// Synchronized turn-end handoff state for the active session's last lane.
    handoff: Handoff,
    /// Last live activity seen on the active session while settling, so `Handoff::Settling`
    /// never flashes `"Working"` during the 280 ms settle window.
    last_activity: Option<(String, LiveActivity)>,
    /// Non-invalidating snapshot of the latest poll/callback app clock so fade exits and
    /// remounted sweeps always start from the current frame time without reading `s.clock()`
    /// (`Tracked<f64>`) inside view memos.
    poll_clock: std::cell::Cell<f64>,
    /// Last retry `(attempt, at_ms, countdown_secs)` drawn on this window's open session (`turn_errors::poll`).
    pub(crate) retry_shown: Option<(u32, i64, i64)>,
    /// Monotonic counter incremented whenever the active session's `Working` state transitions
    /// (`sync`, `relabel`, `on_growth_settled`).
    transitions: u64,
}

/// How long "Waiting for shell" or Thinking holds once the run drops back to plain Working:
/// the next call or thought usually follows within a few hundred milliseconds, and Working
/// shown for less than this only flickers between them. Anything else the run moves on to
/// (Thinking, a shell, a wait on the user, a retry, the turn ending) shows at once.
const HOLD: f64 = 0.45;

/// The active session's status words held over a short gap between calls.
#[derive(Clone, Debug, Default, PartialEq)]
enum Hold {
    #[default]
    Steady,
    /// `session`'s call returned: `words` show until `until` on the app clock, unless the run
    /// moves on to something other than Working first.
    Holding {
        session: String,
        words: &'static str,
        until: f64,
    },
}

/// What [`sync`] saw for the active session: the words its run reads as now (`raw`), and the
/// words the line showed (`shown`), each with its session, at `now`.
struct HoldSeen<'a> {
    raw: Option<(&'a str, &'static str)>,
    shown: Option<(&'a str, &'static str)>,
    now: f64,
}

/// The hold after `seen`, and the words the line shows: a drop from Waiting for shell back to
/// Working holds the old words for [`HOLD`], so shells back to back read as one steady state
/// rather than flashing Working between them. Thinking has its own live row, so it never holds
/// in the status lane.
fn hold_step(hold: &Hold, seen: HoldSeen) -> (Hold, Option<&'static str>) {
    let working = opencode_i18n::t!("session.timeline.status.working");
    let held = [opencode_i18n::t!("session.timeline.status.waitingShell")];
    match (hold, seen.raw) {
        (_, None) => (Hold::Steady, None),
        (
            Hold::Holding {
                session,
                words,
                until,
            },
            Some((id, now)),
        ) if session == id && now == working && seen.now < *until => (hold.clone(), Some(*words)),
        (Hold::Steady, Some((id, now)))
            if now == working
                && seen
                    .shown
                    .is_some_and(|(at, was)| at == id && held.contains(&was)) =>
        {
            let words = seen.shown.map_or(working, |(_, was)| was);
            (
                Hold::Holding {
                    session: id.to_owned(),
                    words,
                    until: seen.now + HOLD,
                },
                Some(words),
            )
        }
        (_, Some((_, now))) => (Hold::Steady, Some(now)),
    }
}

/// The sweep across a change of the label's words (Kit's design: Desktop's `TextShimmer` starts
/// a new text's sweep afresh, `text-shimmer/machine.ts` has no such phase).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Relabel {
    #[default]
    Steady,
    /// The words changed from `old` at `at` on the app clock: the sweep's pass then under way
    /// carries on from where it was ([`finish_pass`]) until it ends. `band` is the rest of that
    /// pass once the words changed again within it, set from where the band was then; `None`
    /// finishes the pass `old` was in over whatever words show.
    Finishing {
        old: &'static str,
        at: f64,
        band: Option<Band>,
    },
}

/// What a working session waits on the user for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Waiting {
    Approval,
    Answer,
}

/// The status line's words under a working turn (`timeline-next/status.ts`'s `timelineStatus`,
/// [`LiveActivity::words`]): the active session's held words while they hold, else Working
/// unless the turn waits on the user, on a shell command or on its subagents. The subagent wait
/// is this app's own: official's status line goes with its session's own run, and here a session
/// whose subagents still run stays live under it (`TimelineHost::is_session_live`), where Working
/// read as the model thinking while nothing in the session itself ran.
pub fn status<S: TimelineHost>(s: &S, session: &str, run: SessionRunState) -> &'static str {
    if !run.is_running() {
        return words_of(s, run);
    }
    match &s.working_state().hold {
        Hold::Holding {
            session: at, words, ..
        } if at == session => words,
        _ => words_of(s, run),
    }
}

/// The run's own words, with no hold: the host's while it starts the session, then the
/// storybook's label (its L), then the activity's.
fn words_of<S: TimelineHost>(s: &S, run: SessionRunState) -> &'static str {
    match run.activity() {
        Some(LiveActivity::Preparing(words)) => words,
        activity => s.working_state().label.unwrap_or_else(|| {
            activity.map_or(
                opencode_i18n::t!("session.timeline.status.working"),
                LiveActivity::words,
            )
        }),
    }
}

/// Whether the running turn ends in thoughts (`message-timeline.tsx:495-500` `liveThought`): the
/// thought the model is writing, or the finished thoughts the turn ends on while nothing else
/// shows after them (`turns::fold_with`, anomalyco/opencode#66349). Where thoughts group, the
/// tail's status line reads Thinking; where they stand apart, their row stands in for it. For a
/// session that is busy: read from the turn's last parts, never a fold of the turn, as each poll
/// asks.
pub fn thinking<S: TimelineHost>(s: &S, session: &str) -> bool {
    let detail = s.timeline_detail();
    if detail.placement(crate::detail::Category::Thinking) == crate::detail::Placement::Hidden {
        return false;
    }
    let revert = s.session_revert(session);
    s.with_transcript(session, |t| {
        crate::turns::ends_in_thought(&t.messages[..t.visible_len(revert)], &detail)
    }) == Some(true)
}

/// Trailing live reasoning parts of the active turn (`packages/session-ui/src/timeline-next/projection.ts`:
/// `trailingThoughts`, `TimelineRow.Thinking`), owned by `TurnTail` when `Category::Thinking` is
/// `Placement::Grouped` so clicking `Thinking <heading>` expands the live thoughts in place under
/// the same disclosure key (`r-{msg}-{ordinal}`) they keep once settled.
pub struct LiveThoughts<'a> {
    pub key: String,
    pub parts: Vec<crate::style::ThoughtPart<'a>>,
    pub heading: Option<String>,
    pub has_details: bool,
}

/// Collects the consecutive trailing reasoning parts at the end of `messages`, matching
/// `turns::ends_in_thought` and official's `trailingThoughts`.
pub fn live_thoughts<'a>(
    messages: &'a [opencode_kit::model::Message],
    detail: &crate::detail::Detail,
) -> Option<LiveThoughts<'a>> {
    use opencode_kit::model::{Message, NoticeKind, Part};
    let mut found: Vec<(&'a str, usize, &'a str, bool)> = Vec::new();
    'walk: for m in messages.iter().rev() {
        let a = match m {
            Message::Assistant(a) => a,
            Message::Notice(n)
                if n.kind == NoticeKind::Idle
                    || crate::detail::notice_placement(n, detail)
                        == crate::detail::Placement::Hidden =>
            {
                continue;
            }
            _ => break,
        };
        let mut ordinal = a
            .parts
            .iter()
            .filter(|p| matches!(p, Part::Reasoning { .. }))
            .count();
        for part in a.parts.iter().rev() {
            match part {
                Part::Text { text } if text.trim().is_empty() => {}
                Part::Reasoning {
                    text, completed, ..
                } => {
                    ordinal = ordinal.saturating_sub(1);
                    found.push((&a.id, ordinal, text.as_str(), completed.is_none()));
                }
                Part::Tool {
                    name,
                    input,
                    status,
                    metadata,
                    ..
                } if crate::activity::rules::rule(name, input).hidden
                    || (crate::activity::rules::stopped(status, metadata)
                        && input.as_object().is_none_or(|o| o.is_empty())) => {}
                _ => break 'walk,
            }
        }
    }
    if found.is_empty() {
        return None;
    }
    found.reverse();
    let (msg, idx, _, _) = found[0];
    let parts: Vec<crate::style::ThoughtPart<'a>> = found
        .into_iter()
        .map(|(_, _, body, streaming)| crate::style::ThoughtPart { body, streaming })
        .collect();
    let has_details = parts.iter().any(|p| !p.body.trim().is_empty());
    let heading = parts.iter().rev().find_map(|p| reasoning_heading(p.body));
    Some(LiveThoughts {
        key: format!("r-{msg}-{idx}"),
        parts,
        heading,
        has_details,
    })
}

impl Working {
    /// Current poll/callback app clock, readable during view without subscribing to 60 Hz `clock`.
    pub fn poll_clock(&self) -> f64 {
        self.poll_clock.get()
    }

    /// Monotonic generation of `Working` state transitions.
    pub fn transition_gen(&self) -> u64 {
        self.transitions
    }

    pub fn label(&self) -> &'static str {
        self.label
            .unwrap_or(opencode_i18n::t!("session.timeline.status.working"))
    }
    /// When `session`'s run started, while the host counts it live; the sweep keeps its rhythm
    /// from then.
    pub fn since(&self, session: &str) -> Option<f64> {
        self.since.get(session).copied()
    }
    /// Shows `label` from `now` on (app clock).
    pub fn relabel(&mut self, label: &'static str, now: f64) {
        if self.relabeled == Relabel::Steady {
            self.relabeled = Relabel::Finishing {
                old: self.label(),
                at: now,
                band: None,
            };
        }
        self.label = Some(label);
        self.poll_clock.set(now);
        self.transitions = self.transitions.wrapping_add(1);
    }
    /// True while `(session, run_key)` is waiting on `El::on_growth_settled` after stream end.
    pub fn is_settling(&self, session: &str, run_key: &str) -> bool {
        matches!(&self.handoff, Handoff::Settling { session: s, run_key: r, .. } if s == session && r == run_key)
    }
    /// Last live activity seen for `session`, preserved across `Handoff::Settling`.
    pub fn settling_activity(&self, session: &str) -> Option<LiveActivity> {
        self.last_activity
            .as_ref()
            .and_then(|(s, a)| (s == session).then_some(*a))
    }
}

/// Called from `El::on_growth_settled_tx` on the exact frame a streaming reply row's `GrowTrack`
/// finishes landing and its bottom feather reaches 0. Releases `Handoff::Settling -> Settled`.
pub fn on_growth_settled<S: TimelineHost>(s: &mut S, tx: &mut rune::Tx) {
    let should_release = matches!(s.working_state().handoff, Handoff::Settling { .. });
    if !should_release {
        return;
    }
    let clock = s.clock();
    let w = s.working_state_mut();
    w.poll_clock.set(clock);
    if let Handoff::Settling {
        session, run_key, ..
    } = std::mem::take(&mut w.handoff)
    {
        w.handoff = Handoff::Settled { session, run_key };
        w.transitions = w.transitions.wrapping_add(1);
        tx.wake_after(std::time::Duration::from_secs_f64(f64::from(
            fade::FADE_OUT,
        )));
    }
}

/// Active turn's `(run_key, reply_id, has_prose)` for synchronizing `Handoff` in `working::sync`.
fn active_turn_info<S: TimelineHost>(
    s: &S,
    session: &str,
) -> Option<(String, Option<String>, bool)> {
    let revert = s.session_revert(session);
    s.with_transcript(session, |t| {
        let vis = &t.messages[..t.visible_len(revert)];
        let last_user = vis.iter().rposition(|m| matches!(m, opencode_kit::model::Message::User { .. }))?;
        let idle = vis[..last_user]
            .iter()
            .rposition(|m| matches!(m, opencode_kit::model::Message::Notice(n) if n.kind == opencode_kit::model::NoticeKind::Idle))
            .map_or(0, |i| i + 1);
        let run_start = (idle..=last_user).find(|&i| matches!(vis[i], opencode_kit::model::Message::User { .. })).unwrap_or(last_user);
        let run_key = vis[run_start].id().to_owned();
        let reply_id = vis[last_user + 1..].iter().rev().find_map(|m| match m {
            opencode_kit::model::Message::Assistant(a)
                if a.parts.iter().any(|p| matches!(p, opencode_kit::model::Part::Text { text } if !text.trim().is_empty())) =>
            {
                Some(a.id.clone())
            }
            _ => None,
        });
        let has_prose = reply_id.is_some();
        Some((run_key, reply_id, has_prose))
    })
    .flatten()
}

/// After the frame's events: starts the clock of each run that began and drops those that
/// ended, and ends a pass a new label interrupted once it's over. True when what's drawn
/// changed. It asks `tx` to wake when a fade finishes leaving, a finishing pass ends, or a
/// status hold expires, so none waits on input that never comes.
pub fn sync<S: TimelineHost>(s: &mut S, tx: &mut rune::Tx) -> bool {
    // Every poll comes here: with every live session counted, none ended, the active one's
    // words as they were, no finishing pass over and no fade out, nothing below changes, so
    // the state isn't written (a write marks it changed for every view that reads it).
    let clock = s.clock();
    s.working_state().poll_clock.set(clock);
    let active_sid = s.active_session_id().map(str::to_owned);
    let turn_info = active_sid.as_deref().and_then(|id| active_turn_info(s, id));
    let active_live = active_sid
        .as_deref()
        .is_some_and(|id| s.is_session_live(id));
    let active_draining = active_sid
        .as_deref()
        .zip(turn_info.as_ref().and_then(|(_, r, _)| r.as_deref()))
        .is_some_and(|(id, mid)| s.line_hold().is_draining(id, mid));
    let active_has_prose = turn_info.as_ref().is_some_and(|(_, _, p)| *p);
    let separate_thinking = s
        .timeline_detail()
        .placement(crate::detail::Category::Thinking)
        == crate::detail::Placement::Separate;
    let raw = s
        .active_session_id()
        .filter(|id| s.is_session_live(id))
        .and_then(|id| {
            let run = s.run_state(id);
            // Where Thinking stands apart, `Block::Thought { live: true }` stands in for the status lane.
            (!(separate_thinking && run.activity() == Some(LiveActivity::Thinking)))
                .then(|| (id, words_of(s, run)))
        });
    let w = s.working_state();
    let (mut hold, mut held) = hold_step(
        &w.hold,
        HoldSeen {
            raw,
            shown: w.shown.as_ref().map(|(id, x)| (id.as_str(), *x)),
            now: clock,
        },
    );
    // Clear "Waiting for shell" hold immediately once prose streams or the run stops.
    if active_has_prose
        && matches!(hold, Hold::Holding { .. })
        && raw.is_some_and(|(_, w)| w == opencode_i18n::t!("session.timeline.status.working"))
    {
        hold = Hold::Steady;
        held = raw.map(|(_, w)| w);
    }
    let next_handoff = match (&w.handoff, active_sid.as_deref(), turn_info.as_ref()) {
        (_, Some(sid), Some((rk, _, has_prose))) if active_live || active_draining => {
            Handoff::Active {
                session: sid.to_owned(),
                run_key: rk.clone(),
                saw_reply: *has_prose,
            }
        }
        (
            Handoff::Active {
                session,
                run_key,
                saw_reply,
            },
            Some(sid),
            Some((rk, _, has_prose)),
        ) if session == sid && run_key == rk => {
            let pinned = s.ends().at_end(sid);
            let stopped = s.is_session_stopped(sid);
            let reduced = s.reduced_motion();
            if (*saw_reply || *has_prose) && pinned && !stopped && !reduced {
                Handoff::Settling {
                    session: sid.to_owned(),
                    run_key: rk.clone(),
                    deadline: clock + SETTLE_CAP,
                }
            } else {
                Handoff::Settled {
                    session: sid.to_owned(),
                    run_key: rk.clone(),
                }
            }
        }
        (
            Handoff::Settling {
                session,
                run_key,
                deadline,
            },
            Some(sid),
            Some((rk, _, _)),
        ) if session == sid && run_key == rk => {
            if clock >= *deadline
                || !s.ends().at_end(sid)
                || s.is_session_stopped(sid)
                || s.reduced_motion()
            {
                Handoff::Settled {
                    session: sid.to_owned(),
                    run_key: rk.clone(),
                }
            } else {
                w.handoff.clone()
            }
        }
        (Handoff::Settled { session, run_key }, Some(sid), Some((rk, _, _)))
            if session == sid && run_key == rk =>
        {
            w.handoff.clone()
        }
        _ => Handoff::Idle,
    };
    let words = raw.zip(held).map(|((id, _), words)| (id, words));
    let same_words = w.shown.as_ref().map(|(a, x)| (a.as_str(), *x)) == words;
    let mut quiet = same_words
        && hold == w.hold
        && next_handoff == w.handoff
        && !w.fades.due(clock)
        && pass_end(s, w).is_none_or(|end| clock < end)
        && w.since.keys().all(|id| s.is_session_live(id));
    if quiet {
        s.for_each_tracked_session(|id| {
            quiet &= w.since.contains_key(id) || !s.is_session_live(id)
        });
    }
    if quiet {
        arm(s, clock, tx);
        return false;
    }
    // New words on the same run: the pass under way carries on from where it was rather than
    // the sweep starting afresh (`Relabel::Finishing`), so its light never jumps.
    let relabel = match (&w.shown, words) {
        (Some((a, old)), Some((b, new))) if a == b && old != &new => {
            Some(relabeled(s, w, b, old, new, clock))
        }
        _ => None,
    };
    let shown = words.map(|(id, words)| (id.to_owned(), words));
    let live_activity = active_sid
        .as_deref()
        .filter(|id| s.is_session_live(id))
        .and_then(|id| s.run_state(id).activity());
    let mut working = std::mem::take(s.working_state_mut());
    let handoff_changed = working.handoff != next_handoff;
    let hold_changed = working.hold != hold;
    let words_changed = working.shown != shown;
    let fades_settled = working.fades.settle(clock);
    let next_activity = match (active_sid.as_deref(), live_activity) {
        (Some(sid), Some(act)) => Some((sid.to_owned(), act)),
        _ if matches!(next_handoff, Handoff::Idle | Handoff::Settled { .. }) => None,
        _ => working.last_activity.clone(),
    };
    let activity_changed = working.last_activity != next_activity;
    let mut active_changed =
        words_changed || hold_changed || handoff_changed || fades_settled || activity_changed;
    let mut changed = words_changed || hold_changed || handoff_changed || fades_settled;
    working.last_activity = next_activity;
    working.shown = shown;
    working.hold = hold;
    working.handoff = next_handoff;
    // Advance fades in background when a turn settles while scrolled offscreen so scrolling back
    // never replays a stale Working -> Copy transition.
    if handoff_changed
        && let Handoff::Settled {
            ref session,
            ref run_key,
        } = working.handoff
        && !s.ends().at_end(session)
    {
        let tk = format!("{session}\u{0}{run_key}");
        working.fades.working.show(&tk, false, clock, true);
        working
            .fades
            .footer
            .show(&tk, active_has_prose, clock, true);
    }
    if let Some(next) = relabel {
        active_changed |= working.relabeled != next;
        working.relabeled = next;
    }
    let prev_active_since = active_sid
        .as_deref()
        .and_then(|id| working.since.get(id).copied());
    let runs = working.since.len();
    working.since.retain(|id, _| s.is_session_live(id));
    changed |= working.since.len() != runs;
    s.for_each_tracked_session(|id| {
        if !working.since.contains_key(id) && s.is_session_live(id) {
            working.since.insert(id.to_owned(), clock);
            changed = true;
        }
    });
    if pass_end(s, &working).is_some_and(|end| clock >= end) {
        // The new words' passes run from the end of the one they interrupted, where the
        // band is out of sight: a row that mounts again picks up the same rhythm.
        if let (Some(id), Some(end)) = (
            s.active_session_id(),
            pass_end(s, &working).filter(|end| end.is_finite()),
        ) {
            working.since.insert(id.to_owned(), end);
        }
        working.relabeled = Relabel::Steady;
        active_changed = true;
        changed = true;
    }
    active_changed |= active_sid
        .as_deref()
        .and_then(|id| working.since.get(id).copied())
        != prev_active_since;
    working.poll_clock.set(clock);
    if active_changed {
        working.transitions = working.transitions.wrapping_add(1);
    }
    *s.working_state_mut() = working;
    if changed {
        // The lane this builds may start a fade out (`Fade::show`) or a change of words
        // (`WordMorph::show`): the poll after the soonest could end asks for its end.
        tx.wake_after(std::time::Duration::from_secs_f64(f64::from(fade::FADE)));
    }
    arm(s, clock, tx);
    changed
}

/// When the pass a new label interrupted ends, on the app clock, while one is finishing:
/// at once (`NEG_INFINITY`) when the active session has no run to count it from.
fn pass_end<S: TimelineHost>(s: &S, w: &Working) -> Option<f64> {
    let Relabel::Finishing { old, at, .. } = w.relabeled else {
        return None;
    };
    let Some(since) = s
        .active_session_id()
        .and_then(|id| w.since.get(id).copied())
    else {
        return Some(f64::NEG_INFINITY);
    };
    let period = band_of(s, old).period;
    Some(since + (((at - since) / period).floor() + 1.0) * period)
}

/// The sweep after the active `session`'s words change from `old` to `new` at `clock`. A
/// steady sweep starts finishing its pass over the new words. One already finishing (the words
/// changed twice in a pass, as Working between two shell calls does) carries on from where its
/// band is now, so a wider label never throws it sideways.
fn relabeled<S: TimelineHost>(
    s: &S,
    w: &Working,
    session: &str,
    old: &'static str,
    new: &str,
    clock: f64,
) -> Relabel {
    let Relabel::Finishing {
        old: first,
        at,
        band,
    } = w.relabeled
    else {
        return Relabel::Finishing {
            old,
            at: clock,
            band: None,
        };
    };
    let Some(since) = w.since.get(session).copied() else {
        return w.relabeled;
    };
    let was = band_of(s, first);
    let now = finishing(was, band, width(old), since, at);
    Relabel::Finishing {
        old: first,
        at,
        band: Some(finish_pass(
            now,
            width(new),
            pass_phase(clock, since, was.period),
        )),
    }
}

/// The rest of the pass `was` was on when its words changed `at`, over words `w` wide (or the
/// `band` a later change set it to).
fn finishing(was: Band, band: Option<Band>, w: f32, since: f64, at: f64) -> Band {
    band.unwrap_or_else(|| finish_pass(was, w, pass_phase(at, since, was.period)))
}

/// How far through its pass a sweep counted from `since` is at `t`, from 0 to 1.
fn pass_phase(t: f64, since: f64, period: f64) -> f32 {
    ((t - since) / period).rem_euclid(1.0) as f32
}

/// Asks `tx` to wake when the next fade finishes leaving, the finishing pass ends, or the status
/// hold expires.
fn arm<S: TimelineHost>(s: &S, clock: f64, tx: &mut rune::Tx) {
    let w = s.working_state();
    let hold = match w.hold {
        Hold::Holding { until, .. } => Some(until),
        Hold::Steady => None,
    };
    let settle = match w.handoff {
        Handoff::Settling { deadline, .. } => Some(deadline),
        _ => None,
    };
    let due = [w.fades.leaving_until(), pass_end(s, w), hold, settle]
        .into_iter()
        .flatten()
        .fold(f64::INFINITY, f64::min);
    if due.is_finite() {
        tx.wake_after(std::time::Duration::from_secs_f64((due - clock).max(0.0)));
    }
}
