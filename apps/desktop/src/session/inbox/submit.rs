//! The composer's submit, as far as Rune's needs a lifecycle (`composer/machine.ts`
//! `ComposerSubmitState`): a send pressed while a session is
//! still opening (`App::opening`, its page held on the old one) is held rather than dropped. It
//! goes through when the session has opened, and is cancelled, its words left in the composer,
//! when the draft changes first or the window goes elsewhere (`hold.changed`, `unmounted`).

use rune::Tx;
use rune::machine::{Attempt, Effects, Seq};

use crate::connect::{PickerList, picker_reads};
use crate::pickers::PickerHost;
use crate::send::SubmitMode;
use crate::{App, Route};
use opencode_kit::model::ModelRef;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Catalog {
    Waiting,
    Ready,
    Conflict,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    /// Enter (or ⌘⏎ / Alt+⏎) on `draft` in `route`'s composer while it opened.
    Held { attempt: Attempt, mode: SubmitMode, draft: String, route: Route },
    /// Koda: a cached Ultra ID can refer to a different preset on the live service.
    Checking { mode: SubmitMode, draft: String, route: Route, directory: String, model: ModelRef, deadline: f64 },
}

#[derive(Default)]
pub struct Submit {
    pub state: State,
    seq: Seq,
}

pub enum Event {
    Pressed { mode: SubmitMode, draft: String, route: Route },
    /// What the window shows now, after a frame: the draft, the route, and whether the session
    /// still opens.
    Settled { draft: String, route: Route, opening: bool },
    Check { mode: SubmitMode, draft: String, route: Route, directory: String, model: ModelRef, now: f64 },
    Catalog { draft: String, route: Route, directory: String, model: Option<ModelRef>, status: Catalog, now: f64 },
}

#[derive(Debug, PartialEq)]
pub enum Effect {
    Submit { mode: SubmitMode },
    WakeAt(f64),
    Retry,
    Conflict,
}

impl Submit {
    pub fn step(&mut self, event: Event) -> Effects<Effect> {
        match (&self.state, event) {
            (State::Idle, Event::Check { mode, draft, route, directory, model, now }) => {
                let deadline = now + 5.0;
                self.state = State::Checking { mode, draft, route, directory, model, deadline };
                Effects::one(Effect::WakeAt(deadline))
            }
            (
                State::Checking { mode, draft, route, directory, model, deadline },
                Event::Catalog { draft: text, route: at, directory: dir, model: current, status, now },
            ) => {
                let effects = if *draft != text || *route != at || *directory != dir || current.as_ref() != Some(model) {
                    Effects::none()
                } else if now >= *deadline {
                    Effects::one(Effect::Retry)
                } else if status == Catalog::Conflict {
                    Effects::one(Effect::Conflict)
                } else if status == Catalog::Ready {
                    Effects::one(Effect::Submit { mode: *mode })
                } else {
                    return Effects::none();
                };
                self.state = State::Idle;
                effects
            }
            (State::Idle, Event::Pressed { mode, draft, route }) => {
                self.state = State::Held { attempt: self.seq.next(), mode, draft, route };
                Effects::none()
            }
            (State::Held { mode, draft, route, .. }, Event::Settled { draft: now, route: at, opening }) => {
                if *draft != now || *route != at {
                    self.state = State::Idle;
                    return Effects::none();
                }
                if opening {
                    return Effects::none();
                }
                let mode = *mode;
                self.state = State::Idle;
                Effects::one(Effect::Submit { mode })
            }
            _ => Effects::none(),
        }
    }
}

impl App {
    /// Like packages/app/src/composer/submit.ts's hold, leave the draft intact
    /// until the choice can be applied. Normal efforts need no additional read.
    pub(crate) fn hold_effort(&mut self, mode: SubmitMode, tx: &mut Tx) -> bool {
        if matches!(self.queue.submit.state, State::Checking { .. }) { return true; }
        if !self.live() { return false; }
        let Some(model) = self.pending_effort_model() else { return false };
        // Archived Ultra selections are historical data. `selection()` already migrates them to
        // the model's supported effort (or Default when the catalog is cold), so they must not
        // hold an ordinary prompt while a catalog refresh catches up. Only a host that actually
        // exposes the managed Ultra choice needs the admission-time catalog check.
        if model.variant.contains("ultra") && !self.picker_ultra(&self.selection().agent, &model) {
            return false;
        }
        picker_reads::ensure_active(self, &[PickerList::Models], true, tx);
        match effort_catalog(self, &model) {
            Catalog::Ready => {
                if self.picker_ultra(&self.selection().agent, &model)
                    && model.variant.contains("ultra")
                    && self.selection().model.variant != model.variant
                {
                    crate::status_toast::say(self, opencode_i18n::t!("rune.effort.noDelegation"), opencode_i18n::t!("rune.effort.ultraFallback"));
                }
                return false;
            }
            Catalog::Conflict => {
                conflict(self);
                return true;
            }
            Catalog::Waiting => {}
        }
        let event = Event::Check {
            mode, draft: self.composer.text.clone(), route: (*self.route).clone(),
            directory: self.composer_directory(), model, now: *self.clock,
        };
        for effect in self.queue.submit.step(event) {
            if let Effect::WakeAt(at) = effect { tx.wake_at(at); }
        }
        true
    }

    /// Holds a send pressed while the session opens. True when it was held.
    pub(crate) fn hold_submit(&mut self, mode: SubmitMode) -> bool {
        if self.opening.is_none() {
            return false;
        }
        let event = Event::Pressed { mode, draft: self.composer.text.clone(), route: (*self.route).clone() };
        self.queue.submit.step(event);
        true
    }
}

fn conflict(s: &mut App) {
    crate::status_toast::say(s, opencode_i18n::t!("rune.send.nothingSent"), opencode_i18n::t!("rune.send.effortConflict"));
}

fn effort_catalog(s: &App, model: &ModelRef) -> Catalog {
    let Some(models) = picker_reads::active_models(s) else { return Catalog::Waiting };
    let Some(live) = models.iter().find(|m| m["providerID"] == model.provider && m["id"] == model.id) else {
        return Catalog::Waiting;
    };
    let pickers = &s.composer_ext.pickers;
    if !pickers.models.iter().any(|m| m.provider == model.provider && m.id == model.id) {
        return Catalog::Waiting;
    }
    if pickers.effort_conflicts(model, live) { Catalog::Conflict } else { Catalog::Ready }
}

/// Each frame: a held send goes through once the session has opened, or ends when its draft or
/// route changed. True when it went.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let event = match &s.queue.submit.state {
        State::Idle => return false,
        State::Held { .. } => Event::Settled { draft: s.composer.text.clone(), route: (*s.route).clone(), opening: s.opening.is_some() },
        State::Checking { model, .. } => Event::Catalog {
            draft: s.composer.text.clone(), route: (*s.route).clone(), directory: s.composer_directory(),
            model: if s.kernel.slots.get(&crate::add_menu::ADD_MENU).shell() { None } else { s.pending_effort_model() },
            status: effort_catalog(s, model), now: *s.clock,
        },
    };
    let mut sent = false;
    for effect in s.queue.submit.step(event) {
        match effect {
            Effect::Submit { mode } => s.submit_mode(mode, tx),
            Effect::Retry => crate::status_toast::say(s, opencode_i18n::t!("rune.send.nothingSent"), opencode_i18n::t!("rune.send.effortUnavailable")),
            Effect::Conflict => conflict(s),
            Effect::WakeAt(at) => tx.wake_at(at),
        }
        sent = true;
    }
    sent
}
