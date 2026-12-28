//! Build history in bounded batches. Publish all the rows together, so the virtual list
//! only has to collect their keys once and the reader keeps the same scroll anchor.

use super::{
    Inputs, Kept, Message, Session, TimelineHost, Transcript, assemble, older, span, stamp_all,
    stamps_of,
};
use opencode_kit::model::Part;

// Count both per-message work (folding, allocating rows) and text scans. These are
// soft limits: `older` always extends the batch to a safe conversation boundary.
const MESSAGES: usize = 512;
const TEXT_BYTES: usize = 2 * 1024 * 1024;

fn batch_size(messages: &[Message]) -> usize {
    let mut remaining = TEXT_BYTES;
    for (i, message) in messages.iter().rev().take(MESSAGES).enumerate() {
        let parts: &[Part] = match message {
            Message::User { text, .. } => {
                remaining = remaining.saturating_sub(text.len());
                &[]
            }
            Message::Assistant(a) => &a.parts,
            Message::Note { step, text, .. } => {
                remaining = remaining.saturating_sub(text.len());
                &step.parts
            }
            _ => &[],
        };
        for part in parts {
            if let Part::Text { text } | Part::Reasoning { text, .. } = part {
                remaining = remaining.saturating_sub(text.len());
            }
        }
        if remaining == 0 {
            return i + 1;
        }
    }
    MESSAGES.min(messages.len())
}

#[derive(Default)]
pub(super) enum Fill {
    #[default]
    Idle,
    /// Spans in descending message order, each stamped at projection time.
    Climbing(Vec<Kept>),
}

pub(super) enum Event {
    Invalidate,
    Projected(Kept),
}

impl Fill {
    /// Hosts may provide a transcript version but no edit offset. Discarding the climb
    /// on every such delta would prevent long histories from ever becoming available.
    pub(super) fn still_valid(&self, t: &Transcript, inp: &Inputs, visible: usize) -> bool {
        let Self::Climbing(spans) = self else {
            return true;
        };
        let messages = &t.messages[..inp.shown];
        if spans.first().is_none_or(|sp| sp.range.end != visible)
            || !span::boundary(messages, visible)
            || spans
                .iter()
                .any(|sp| !span::boundary(messages, sp.range.start))
        {
            return false;
        }
        let ranges = spans.iter().map(|sp| sp.range.clone()).collect::<Vec<_>>();
        let mut stamps = vec![0; spans.len()];
        stamps_of(t, inp, &ranges, 0, &mut stamps);
        spans
            .iter()
            .zip(stamps)
            .all(|(sp, stamp)| sp.stamp == stamp)
    }

    fn top(&self, visible: usize) -> usize {
        match self {
            Self::Idle => visible,
            Self::Climbing(spans) => spans.last().map_or(visible, |sp| sp.range.start),
        }
    }

    /// A newly projected span either waits for its predecessors or completes the batch.
    pub(super) fn step(&mut self, event: Event) -> Option<Vec<Kept>> {
        let Event::Projected(span) = event else {
            *self = Self::Idle;
            return None;
        };
        let mut spans = match std::mem::take(self) {
            Self::Idle => Vec::new(),
            Self::Climbing(spans) => spans,
        };
        let start = span.range.start;
        spans.push(span);
        if start > 0 {
            *self = Self::Climbing(spans);
            return None;
        }
        spans.reverse();
        Some(spans)
    }
}

pub(super) fn fill<S: TimelineHost>(
    s: &S,
    t: &Transcript,
    inp: &Inputs,
    mut k: Session,
) -> (Session, bool) {
    let messages = &t.messages[..inp.shown];
    let top = k.fill.top(k.top());
    let range = older(messages, top, batch_size(&messages[..top]));
    let mut span = Kept {
        stamp: 0,
        out: span::project(s, t, inp, range.clone(), false),
        range,
    };
    stamp_all(t, inp, std::slice::from_mut(&mut span));
    let Some(mut spans) = k.fill.step(Event::Projected(span)) else {
        return (k, false);
    };
    spans.append(&mut k.spans);
    k.spans = spans;
    k.top = messages.first().map(|m| m.id().to_owned());
    (assemble(t, inp, k), true)
}
