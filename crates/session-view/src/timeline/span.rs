//! A transcript's rows, projected a span of messages at a time. A span starts at a prompt the
//! turn before it can't run past ([`boundary`]), so its rows depend only on its own messages,\
//! the run under way where it starts ([`run_at`]) and the prompts that begin the next span:
//! [`super::projection`] keeps the spans of a long transcript and projects only the ones that
//! changed, newest first.

mod project_rows;
pub(super) use project_rows::project;

use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;

use opencode_kit::model::{self, InboxItem, Message, Transcript};

use super::{RowContent, RowSpec, TurnMeta, delivery, dividers, rhythm, turn_cache};
use crate::TimelineHost;
use crate::detail::Detail;
use crate::turns::Entry;

/// Pre-spaced row chunks (`Rc<[RowSpec]>`) and per-turn `(start, end, live)` metadata emitted by
/// [`project`].
#[derive(Default)]
pub(super) struct SpanOut {
    pub chunks: Vec<Rc<[RowSpec]>>,
    pub turns: Vec<TurnMeta>,
}

impl SpanOut {
    pub fn flatten(self) -> Vec<RowSpec> {
        let total = self.chunks.iter().map(|c| c.len()).sum();
        let mut out = Vec::with_capacity(total);
        let turns = &self.turns;
        for chunk in self.chunks {
            out.extend(chunk.iter().cloned().map(|mut r| {
                match &mut r.content {
                    RowContent::Turn {
                        start,
                        end,
                        live,
                        shimmers,
                        ..
                    } => {
                        if let Ok(i) = turns.binary_search_by_key(start, |m| m.start) {
                            *end = turns[i].end;
                            *live = turns[i].live;
                            *shimmers &= turns[i].live;
                        }
                    }
                    RowContent::ToolImages { start, end, .. } => {
                        if let Ok(i) = turns.binary_search_by_key(start, |m| m.start) {
                            *end = turns[i].end;
                        }
                    }
                    _ => {}
                }
                r
            }));
        }
        out
    }

    pub fn shift_by(&mut self, by: usize) {
        for chunk in &mut self.chunks {
            *chunk = chunk
                .iter()
                .map(|r| super::projection::shifted(r, by))
                .collect::<Vec<_>>()
                .into();
        }
        for tm in &mut self.turns {
            tm.start += by;
            tm.end += by;
        }
    }
}

pub(super) struct SpanBuilder {
    chunks: Vec<Rc<[RowSpec]>>,
    chunks_rows: usize,
    pub pending: Vec<RowSpec>,
    shell_gaps: Vec<(usize, usize, f32)>,
    turns: Vec<TurnMeta>,
}

impl SpanBuilder {
    fn new() -> Self {
        Self {
            chunks: Vec::new(),
            chunks_rows: 0,
            pending: Vec::new(),
            shell_gaps: Vec::new(),
            turns: Vec::new(),
        }
    }

    fn len(&self) -> usize {
        self.chunks_rows + self.pending.len()
    }

    fn is_empty(&self) -> bool {
        self.chunks_rows == 0 && self.pending.is_empty()
    }

    fn has_prior(&self) -> bool {
        self.chunks_rows > 0
    }

    fn push(&mut self, row: RowSpec) {
        self.pending.push(row);
    }

    pub fn push_turn(&mut self, meta: TurnMeta) {
        self.turns.push(meta);
    }

    pub fn push_chunk(&mut self, chunk: Rc<[RowSpec]>) {
        if !chunk.is_empty() {
            self.chunks_rows += chunk.len();
            self.chunks.push(chunk);
        }
    }

    pub fn flush_pending(&mut self, t: &Transcript) {
        if self.pending.is_empty() {
            self.shell_gaps.clear();
            return;
        }
        space_shells(&mut self.pending, std::mem::take(&mut self.shell_gaps));
        dividers::pair_switches(t, &mut self.pending);
        dividers::stack(t, &mut self.pending);
        rhythm::space(t, &mut self.pending);
        if !self.pending.is_empty() {
            let chunk: Rc<[RowSpec]> = std::mem::take(&mut self.pending).into();
            self.chunks_rows += chunk.len();
            self.chunks.push(chunk);
        }
    }

    fn tail_at(&self, t: &Transcript, first: usize) -> usize {
        let spacer = |r: &RowSpec| match &r.content {
            RowContent::TurnDiff { .. } | RowContent::Compaction { .. } => true,
            RowContent::Notice { message, .. } => {
                matches!(&t.messages[*message], Message::Notice(n) if crate::turn_errors::is_divider(n))
            }
            _ => false,
        };
        let min_p = first.saturating_sub(self.chunks_rows);
        let mut at = self.pending.len();
        while at > min_p && spacer(&self.pending[at - 1]) {
            at -= 1;
        }
        at
    }

    fn bump_shells(&mut self, at_in_pending: usize, by: usize) {
        for g in self.shell_gaps.iter_mut().filter(|g| g.0 >= at_in_pending) {
            g.0 += by;
        }
    }

    fn tail_extra(&self, t: &Transcript, at_in_pending: usize) -> f32 {
        let rev = self.pending[..at_in_pending]
            .iter()
            .rev()
            .chain(self.chunks.iter().rev().flat_map(|c| c.iter().rev()));
        rhythm::tail_extra_iter(t, rev)
    }

    fn finish(mut self, t: &Transcript) -> SpanOut {
        self.flush_pending(t);
        SpanOut {
            chunks: self.chunks,
            turns: self.turns,
        }
    }
}

/// Explicit state of the turn steps currently accumulating inside [`project`].
#[derive(Default)]
enum TurnBuild<'a> {
    #[default]
    Idle,
    Shell {
        start: usize,
        steps: Vec<Entry<'a>>,
    },
    Assistant {
        start: usize,
        prefix_end: usize,
        steps: Vec<Entry<'a>>,
    },
}

impl<'a> TurnBuild<'a> {
    fn is_open(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    fn prefix_range(&self) -> Range<usize> {
        match self {
            Self::Assistant {
                start, prefix_end, ..
            } => *start..*prefix_end,
            Self::Idle | Self::Shell { .. } => 0..0,
        }
    }

    fn steps(&self) -> &[Entry<'a>] {
        match self {
            Self::Idle => &[],
            Self::Shell { steps, .. } | Self::Assistant { steps, .. } => steps,
        }
    }

    fn push(&mut self, start_if_idle: usize, entry: Entry<'a>) {
        match self {
            Self::Idle => {
                *self = Self::Assistant {
                    start: start_if_idle,
                    prefix_end: start_if_idle,
                    steps: vec![entry],
                };
            }
            Self::Shell { steps, .. } | Self::Assistant { steps, .. } => steps.push(entry),
        }
    }

    fn push_if_open(&mut self, entry: Entry<'a>) {
        if let Self::Shell { steps, .. } | Self::Assistant { steps, .. } = self {
            steps.push(entry);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn flush<S: TimelineHost>(
        &mut self,
        s: &S,
        t: &Transcript,
        out: &mut SpanBuilder,
        end: usize,
        live: bool,
        detail: &Detail,
        script_diffs: bool,
        flatten_cm: bool,
        turn_diffs: bool,
    ) {
        match std::mem::take(self) {
            Self::Idle => {}
            Self::Shell { start, steps } => {
                turn_cache::rows(
                    s,
                    t,
                    out,
                    &steps,
                    start,
                    start,
                    end,
                    live,
                    detail,
                    script_diffs,
                    flatten_cm,
                    turn_diffs,
                );
            }
            Self::Assistant {
                start,
                prefix_end,
                steps,
            } => {
                turn_cache::rows(
                    s,
                    t,
                    out,
                    &steps,
                    prefix_end,
                    start,
                    end,
                    live,
                    detail,
                    script_diffs,
                    flatten_cm,
                    turn_diffs,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn flush_extended<S: TimelineHost>(
        &mut self,
        s: &S,
        t: &Transcript,
        out: &mut SpanBuilder,
        extra: Vec<Entry<'a>>,
        end: usize,
        live: bool,
        detail: &Detail,
        script_diffs: bool,
        flatten_cm: bool,
        turn_diffs: bool,
    ) {
        match std::mem::take(self) {
            Self::Idle => {}
            Self::Shell { start, mut steps } => {
                steps.extend(extra);
                turn_cache::rows(
                    s,
                    t,
                    out,
                    &steps,
                    start,
                    start,
                    end,
                    live,
                    detail,
                    script_diffs,
                    flatten_cm,
                    turn_diffs,
                );
            }
            Self::Assistant {
                start,
                prefix_end,
                mut steps,
            } => {
                steps.extend(extra);
                turn_cache::rows(
                    s,
                    t,
                    out,
                    &steps,
                    prefix_end,
                    start,
                    end,
                    live,
                    detail,
                    script_diffs,
                    flatten_cm,
                    turn_diffs,
                );
            }
        }
    }
}

/// What a projection reads from the host, read once for all its spans.
pub(super) struct Inputs<'a> {
    /// The session's run (`TimelineHost::run_state`), whose turn the last span's tail is.
    pub busy: bool,
    pub stopped: bool,
    /// A staged revert's boundary: it hides its message, all after it and the waiting steers.
    pub revert: Option<&'a str>,
    /// The messages shown: those before the revert's boundary.
    pub shown: usize,
    pub pending: Vec<&'a InboxItem>,
    pub queued: Option<&'a str>,
    /// The message Working and the turn's footer belong to.
    pub actions: Option<usize>,
    pub runs_off: bool,
    pub older: bool,
    pub detail: Detail,
    pub turn_diffs: bool,
    pub full_codemode: bool,
    pub flatten_code_mode: bool,
}

impl<'a> Inputs<'a> {
    pub fn read<S: TimelineHost>(s: &'a S, t: &Transcript) -> Inputs<'a> {
        let run = s.run_state(&t.session);
        let busy = run.is_running();
        let stopped = run.stopped();
        let revert = s.session_revert(&t.session);
        let shown = t.visible_len(revert);
        // A later prompt or shell note owns the tail; the previous reply already has its settled
        // footer (`packages/session-ui/src/timeline-next/projection.ts`, per-turn `turnRows`).
        // Notices, compaction and Changed files do not start a new turn.
        let last_turn = t.messages[..shown].iter().rposition(|m| {
            matches!(
                m,
                Message::Assistant(_) | Message::User { .. } | Message::Note { .. }
            )
        });
        let last_assistant = last_turn.filter(|&i| matches!(t.messages[i], Message::Assistant(_)));
        // A steer the transcript already has is a prompt, not Pending, however late the inbox
        // learns it was delivered: it shows once, under its key, as the turn it starts runs.
        let delivered = |id: &str| {
            t.messages[..shown]
                .iter()
                .rev()
                .take(DELIVERED)
                .any(|m| matches!(m, Message::User { id: u, .. } if u == id))
        };
        let pending = if revert.is_some() {
            Vec::new()
        } else {
            s.inbox_for(&t.session)
                .map(|i| i.steering().filter(|i| !delivered(&i.id)).collect())
                .unwrap_or_default()
        };
        // Working, or a compaction waiting to start, sits between the last prompt and the steers.
        let queued = if revert.is_none() {
            s.queued_compaction(&t.session)
        } else {
            None
        };
        // A new session's first prompt has no reply above it yet, and Working (or Interrupted if
        // stopped before the first reply arrives) shows under it all the same.
        let actions = last_assistant.or_else(|| {
            ((busy || stopped) && revert.is_none() && shown > 0)
                .then(|| last_turn.unwrap_or(shown - 1))
        });
        Inputs {
            busy,
            stopped,
            revert,
            shown,
            pending,
            queued,
            actions,
            runs_off: actions.is_some() || queued.is_some(),
            // Not the session's start while older messages remain to land above.
            older: s.more_above(&t.session),
            detail: s.timeline_detail(),
            turn_diffs: s.turn_diffs(),
            full_codemode: s.full_codemode(&t.session),
            flatten_code_mode: s.flatten_code_mode(),
        }
    }
}

/// How far back from the transcript's end a waiting steer is looked for among its prompts.
const DELIVERED: usize = 400;

/// Whether a span can start at prompt `c` of `messages`: the first of its run of prompts, after
/// a message no run of prompts takes in (`delivery::end`), and with no job report after its run,
/// which the turn before it would claim.
pub(super) fn boundary(messages: &[Message], c: usize) -> bool {
    let default_detail = Detail::default();
    let job = |m: Option<&Message>| {
        matches!(
            m,
            Some(Message::Notice(model::Notice {
                kind: model::NoticeKind::Job { .. },
                ..
            }))
        )
    };
    c > 0
        && matches!(messages.get(c), Some(Message::User { .. }))
        && !matches!(messages[c - 1], Message::User { .. })
        && !job(Some(&messages[c - 1]))
        && !job(messages.get(delivery::end(0..0, &[], messages, c, &default_detail)))
}

/// The run under way where message `c` starts (`execution`): its first prompt since the last run
/// ended, and the files its steps changed since.
pub(super) fn run_at(messages: &[Message], c: usize) -> Option<(String, BTreeSet<String>)> {
    let first = run_start(messages, c)?;
    let Message::User { id, .. } = &messages[first] else {
        return None;
    };
    let files = messages[first..c]
        .iter()
        .filter_map(|m| match m {
            Message::Assistant(a) => Some(a.changed.iter().cloned()),
            _ => None,
        })
        .flatten()
        .collect();
    Some((id.clone(), files))
}

/// Where the run under way at message `c` started: its first prompt since the last run ended.
fn run_start(messages: &[Message], c: usize) -> Option<usize> {
    let from = messages[..c]
        .iter()
        .rposition(|m| matches!(m, Message::Notice(n) if n.kind == model::NoticeKind::Idle))
        .map_or(0, |i| i + 1);
    (from..c).find(|&i| matches!(messages[i], Message::User { .. }))
}

/// What keys the run's tail's fades (`RowContent::TurnTail`): the first prompt of the run turn
/// `turn` belongs to, so a steer delivered mid-run (a new turn, the same run) keeps Working
/// fading on its tracks, while a new run lands at once. A shell command's turn is its own.
fn run_key(messages: &[Message], turn: &str) -> String {
    let at = messages
        .iter()
        .rposition(|m| matches!(m, Message::User { id, .. } if id == turn));
    match at
        .and_then(|at| run_start(messages, at + 1))
        .map(|i| &messages[i])
    {
        Some(Message::User { id, .. }) => id.clone(),
        _ => turn.to_owned(),
    }
}

/// A turn whose tail isn't placed yet: its key (its last prompt, else its first message), its
/// first row, its last reply with words, its last assistant step, and whether its last step was
/// interrupted.
struct Open {
    turn: String,
    first: usize,
    reply: Option<usize>,
    last_step: Option<usize>,
    aborted: bool,
}

/// Each shell command's turn takes the room Desktop's TurnGap gives it.
fn space_shells(out: &mut [RowSpec], gaps: Vec<(usize, usize, f32)>) {
    for (at, mi, gap) in gaps {
        if let Some(RowSpec {
            content: RowContent::Turn { start, pt, .. },
            ..
        }) = out.get_mut(at)
            && *start == mi
        {
            *pt = gap;
        }
    }
}
