//! First-window Koda startup presentation.

use std::time::Duration;

use rune::Tx;

use crate::workspace::lifecycle::launch::Phase;
use crate::App;

/// The visible startup presentation for the first live window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum State {
    Loading { progress: u8 },
    Completing { until: f64 },
    Ready,
}

impl Default for State {
    fn default() -> Self { Self::Loading { progress: 0 } }
}

impl State {
    pub(crate) fn progress(self) -> u8 {
        match self {
            Self::Loading { progress } => progress,
            Self::Completing { .. } | Self::Ready => 100,
        }
    }

    pub(crate) fn visible(self) -> bool {
        !matches!(self, Self::Ready)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Waiting,
    Probing,
    Offline,
    Connected,
}

#[derive(Clone, Copy, Debug)]
struct Effects {
    changed: bool,
    wake_after: Option<Duration>,
}

/// One explicit transition for the startup presentation. The server launch machine remains the
/// source of truth for readiness. This machine only turns its phases into a user-facing progress
/// value and keeps the completed 100% frame visible for a short, deterministic interval.
fn step(state: &mut State, stage: Stage, now: f64) -> Effects {
    match state {
        State::Ready => Effects { changed: false, wake_after: None },
        State::Completing { until } if now >= *until => {
            *state = State::Ready;
            Effects { changed: true, wake_after: None }
        }
        State::Completing { until } => Effects {
            changed: false,
            wake_after: Some(Duration::from_secs_f64((*until - now).max(0.0))),
        },
        State::Loading { progress } => {
            let target = match stage {
                Stage::Waiting => 4,
                Stage::Probing => 72,
                Stage::Offline => return Effects { changed: false, wake_after: None },
                Stage::Connected => {
                    *state = State::Completing { until: now + 0.28 };
                    return Effects { changed: true, wake_after: Some(Duration::from_millis(280)) };
                }
            };
            let next = (*progress).saturating_add(3).min(target);
            let changed = next != *progress;
            *progress = next;
            Effects { changed, wake_after: Some(Duration::from_millis(50)) }
        }
    }
}

fn stage(s: &App) -> Option<Stage> {
    let phase = s.launch.phase(crate::servers::runtime::active(s).as_str())?;
    Some(match phase {
        Phase::Waiting { .. } => Stage::Waiting,
        Phase::Probing { again: None, .. } => Stage::Probing,
        Phase::Offline { .. } | Phase::Unlisted | Phase::Probing { again: Some(_), .. } => Stage::Offline,
        Phase::Connected => Stage::Connected,
    })
}

/// The progress shown by the first live window, or none for fixtures and already-ready windows.
pub(crate) fn progress(s: &App) -> Option<u8> {
    // Leave the recovery actions in packages/app/src/session/route.tsx and Home accessible
    // while the launch machine retries. Only a real connection can complete startup.
    (s.live() && stage(s)? != Stage::Offline && s.launch.startup.visible()).then(|| s.launch.startup.progress())
}

/// Advances the first-window startup presentation from the actual local service phase.
pub(crate) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    if !s.live() {
        return false;
    }
    let Some(stage) = stage(s) else { return false };
    let effects = step(&mut s.launch.startup, stage, *s.clock);
    if let Some(delay) = effects.wake_after {
        tx.wake_after(delay);
    }
    effects.changed
}
