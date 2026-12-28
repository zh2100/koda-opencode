use rune::color::{hex, srgb_decode, srgb_encode};
use rune::{Color, Easing, El, LoopSpec, TextStyle, el, text};

use super::{Relabel, finishing};
use crate::TimelineHost;
use crate::knobs::{
    WORKING_BAND, WORKING_DIRECTION, WORKING_INTENSITY, WORKING_PACE, WORKING_PAUSE,
    WORKING_PERIOD, WORKING_SOFTNESS, WORKING_SPEED, WORKING_UNIT, secs,
};
use crate::palette::Pal;
use crate::style::UI;

/// The label alone, as wide as its `words`, as Desktop's Working is. Hidden, it is drawn still:
/// its loops would keep waking frames. On the active session's last lane (`morph`) new words
/// take its one slot once the old are out ([`WordMorph`]), so it changes width only out of sight.
pub fn row<S: TimelineHost>(
    s: &S,
    p: &Pal,
    session: &str,
    live: bool,
    words: &'static str,
    drum_key: Option<&str>,
) -> El {
    let Some(key) = drum_key else {
        return rune::row()
            .w(width(words))
            .h(LINE)
            .center_y()
            .child(label_str(s, p, session, live, true, words));
    };
    // Only the live face sweeps: it keeps one node across new words, so the light carries on
    // over them. A face rolling out is a fresh node whose loops would only wait unseen.
    opencode_ui::drum::Drum::new(format!("status/{key}"), words, UI, p.muted)
        .reduced(s.reduced_motion())
        .face(&|w, is_live| label_str(s, p, session, live, is_live, w))
        .build()
}

/// Desktop's Working lane under a turn (`h-9 pt-3`): its row is the bottom 24 of 36.
/// Official's `StatusLane` (`timeline-next.css:523-541`) lays the 16 pt label flush at its top
/// gap without the extra 4 pt centering of a 24 pt box (`LANE_TEXT_TOP`).
pub const LANE_PAD: f32 = 12.0;
pub const LANE_TEXT_TOP: f32 = 11.0;
pub const H: f32 = 24.0;
pub const LANE: f32 = LANE_PAD + H;
/// The status line's height (`--line-height-compact`).
pub const LINE: f32 = 16.0;
/// Room remaining below the 16 pt status line inside `LANE` (36 - 11 - 16 = 9 pt).
pub const LANE_TEXT_BOTTOM: f32 = LANE - LANE_TEXT_TOP - LINE;
/// The lane's row (`timeline-status-lane`: flex, centred, 8 apart): the status line and what
/// sits beside it, the background hint's 24 pt button centred on the line and reaching 4 past it.
pub const ROW_TOP: f32 = LANE_TEXT_TOP - (H - LINE) / 2.0;

/// Desktop's reply Copy in that lane (`text-part-copy-wrapper`): a 20 pt square holding a 14 pt
/// glyph in its middle, 8 pt under the reply's last line, pulled 2 pt toward the text edge when
/// it leads the footer (`message-part.css:607-609`, `margin-inline-start: -2px`).
pub const COPY: f32 = 20.0;
pub const COPY_GLYPH: f32 = 14.0;
pub const COPY_AT: (f32, f32) = (-2.0, 8.0);

/// A label's width at the row's 13 px Inter.
pub fn width(label: &str) -> f32 {
    rune::text::measure(label, &[], UI, None).0
}

/// The label in its ink (Working's weak ink while `on`), with the sweep over it when `sweep`
/// too, unless motion is reduced.
fn label_str<S: TimelineHost>(
    s: &S,
    p: &Pal,
    session: &str,
    on: bool,
    sweep: bool,
    words: &str,
) -> El {
    let (weak, strong) = colors(p);
    let ink = if on { weak } else { p.muted };
    let base = rune::row()
        .key("label")
        .w_full()
        .h(LINE)
        .child(text(words.to_owned()).key("a").font(UI).color(ink));
    if !on || !sweep || words.is_empty() || s.reduced_motion() {
        return base;
    }
    let clock = s.working_state().poll_clock();
    let run = Run {
        since: s
            .working_state()
            .since
            .get(session)
            .copied()
            .unwrap_or(clock),
        now: clock,
    };
    let lit = weak.mix(strong, s.knobs().get(&WORKING_INTENSITY));
    let w = width(words);
    let mut b = band_of(s, words);
    // The sweep's finishing pass is the active session's (`sync`): another session drawn
    // beside it keeps its own rhythm. The pass carries on over the words the slot shows now,
    // never the words it showed before.
    let relabeled = if s.active_session_id() == Some(session) {
        s.working_state().relabeled
    } else {
        Relabel::Steady
    };
    if let Relabel::Finishing { old, at, band } = relabeled {
        let was = band_of(s, old);
        if ((clock - run.since) / was.period).floor() == ((at - run.since) / was.period).floor() {
            b = finishing(was, band, w, run.since, at);
        }
    }
    base.child(sheen(run, words, UI, lit, b))
}

/// Another running label in the Working label's light (Desktop's `TextShimmer`, as a running
/// tool's title has it). Its sweep starts as it mounts, as a CSS animation does: the first pass
/// comes in from the left at once rather than waiting out of sight for a shared rhythm. Still
/// in its weak ink when motion is reduced (Rune holds an endless slide at its midpoint, which
/// would park the light mid-word).
pub fn shimmer<S: TimelineHost>(s: &S, p: &Pal, words: &str, font: TextStyle) -> El {
    let (weak, strong) = colors(p);
    let base = text(words.to_owned()).key("label").font(font).color(weak);
    if s.reduced_motion() {
        return rune::row().child(base);
    }
    let lit = weak.mix(strong, s.knobs().get(&WORKING_INTENSITY));
    let w = rune::text::measure(words, &[], font, None).0;
    sweep(
        Run {
            since: 0.0,
            now: 0.0,
        },
        words,
        font,
        base,
        lit,
        band(s, w),
    )
}

/// Where a run is: when it started and the app clock now.
#[derive(Clone, Copy)]
pub struct Run {
    pub since: f64,
    pub now: f64,
}

impl Run {
    /// The delay that starts a loop mounting now in step with the run. A loop that mounts
    /// mid-pass waits for the next.
    pub fn delay(self, period: f64) -> f64 {
        let d = (-(self.now - self.since) / period).rem_euclid(1.0) * period;
        if d > period - 1e-6 { 0.0 } else { d }
    }
}

/// A sweep: a band `width` wide whose left edge goes from `x0` to `x1` once a `period`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub width: f32,
    /// The soft part of each edge.
    pub soft: f32,
    pub x0: f32,
    pub x1: f32,
    pub period: f64,
}

/// The sweep over a label `w` wide. The band leaves the label entirely before it comes round;
/// a pause is more travel past the end, out of sight.
pub fn band<S: TimelineHost>(s: &S, w: f32) -> Band {
    band_for(s, w, s.knobs().get(&WORKING_SPEED))
}

/// The status line's sweep over `words`: "Waiting for shell" runs faster than the knob's speed.
/// Every reading of a label's rhythm (the sweep drawn, the pass a new label finishes, when that
/// pass ends) goes through here, so they agree.
pub(super) fn band_of<S: TimelineHost>(s: &S, words: &str) -> Band {
    let waiting = words == opencode_i18n::t!("session.timeline.status.waitingShell");
    band_for(
        s,
        width(words),
        if waiting {
            WAITING_SPEED
        } else {
            s.knobs().get(&WORKING_SPEED)
        },
    )
}

/// "Waiting for shell"'s sweep speed, in points a second.
const WAITING_SPEED: f32 = 190.0;

fn band_for<S: TimelineHost>(s: &S, w: f32, speed: f32) -> Band {
    let k = s.knobs();
    let width = (if k.get(&WORKING_UNIT) > 0.5 {
        w * k.get(&WORKING_BAND) / 100.0
    } else {
        k.get(&WORKING_BAND)
    })
    .max(4.0);
    let span = w + width;
    let pass = if k.get(&WORKING_PACE) > 0.5 {
        f64::from(span / speed.max(20.0))
    } else {
        secs(k, &WORKING_PERIOD)
    };
    let period = pass + secs(k, &WORKING_PAUSE);
    let soft = k.get(&WORKING_SOFTNESS) * width / 2.0;
    let x0 = -width;
    let x1 = x0 + span * (period / pass) as f32;
    let (x0, x1) = if k.get(&WORKING_DIRECTION) > 0.5 {
        (w - x0 - width, w - x1 - width)
    } else {
        (x0, x1)
    };
    Band {
        width,
        soft,
        x0,
        x1,
        period,
    }
}

/// The rest of a pass a new label `w` wide interrupted `at` of the way through: the band
/// carries on from where it was, at its old size, speed and period. Only if that wouldn't
/// clear the new words before the pass ends does it speed up, just enough to: it never jumps,
/// and the next pass is the new label's, in the run's rhythm.
pub(super) fn finish_pass(was: Band, w: f32, at: f32) -> Band {
    let here = was.x0 + at * (was.x1 - was.x0);
    let speed = was.x1 - was.x0;
    let left = (1.0 - at).max(1e-3);
    let slope = if speed >= 0.0 {
        speed.max((w - here) / left)
    } else {
        speed.min((-was.width - here) / left)
    };
    Band {
        x0: here - at * slope,
        x1: here + (1.0 - at) * slope,
        ..was
    }
}

/// A soft-edged window of the lit `words` sliding over the weak label: the window travels, and
/// the lit copy inside it slides back so it stays on the label.
fn sweep(run: Run, words: &str, font: TextStyle, base: El, lit: Color, b: Band) -> El {
    rune::row()
        .child(base)
        .child(sheen(run, words, font, lit, b))
}

/// The sweep's window over a label laid out at its parent's start.
fn sheen(run: Run, words: &str, font: TextStyle, lit: Color, b: Band) -> El {
    let w = b.width;
    let delay = run.delay(b.period);
    let spec = |a: f32, c: f32| LoopSpec {
        delay,
        ..LoopSpec::slide(b.period, [a, 0.0], [c, 0.0]).easing(Easing::LINEAR)
    };
    let copy = el()
        .key("lit")
        .absolute(0.0, 0.0)
        .w(w)
        .h_full()
        .looping(spec(-b.x0 / w, -b.x1 / w))
        .child(
            text(words.to_owned())
                .font(font)
                .color(lit)
                .absolute(0.0, 0.0),
        );
    el().key("sheen")
        .absolute(0.0, 0.0)
        .w(w)
        .h_full()
        .clip_fade(b.soft, 0.0, b.soft, 0.0)
        .looping(spec(b.x0 / w, b.x1 / w))
        .child(copy)
}

/// Desktop's `--text-weak` and `--text-strong` (white at 42.2% and 93.6% on dark), each solved
/// to the opaque colour a browser blends over the page in sRGB.
pub fn colors(p: &Pal) -> (Color, Color) {
    if p.theme > 0 {
        return (p.muted, p.text);
    }
    if !p.dark {
        return (
            hex("#8f8f8f").unwrap_or(p.muted),
            hex("#171717").unwrap_or(p.text),
        );
    }
    let bg = p.bg_base;
    let over = |a: f32| {
        let c = |b: f32| srgb_decode(srgb_encode(b) + (1.0 - srgb_encode(b)) * a);
        Color {
            r: c(bg.r),
            g: c(bg.g),
            b: c(bg.b),
            a: 1.0,
        }
    };
    (over(0.422), over(0.936))
}
