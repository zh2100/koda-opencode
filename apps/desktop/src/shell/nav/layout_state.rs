//! Narrow-window state and the collapsed Inbox sidebar’s hover peek (`sidebar-peek-machine.ts`).

use std::cell::{Cell, RefCell};
use std::time::Duration;

use opencode_kernel::Slot;
use rune::Tx;

use crate::App;

/// Tracked sidebar hover-peek state, stored in its own slot so peek transitions never invalidate
/// regions that only read `App::layout` (`Narrow`), such as `timeline-fade`,
/// `session-header`, `composer-dock`, and `sidebar-contents`.
pub static PEEK: Slot<SidebarPeekState> = Slot::new();

/// Untracked pointer samples, knob dwell, and queued hover events for the sidebar peek machine so
/// hovering `peek-edge` / `peek-corridor` never bumps any tracked version.
#[derive(Default)]
pub(crate) struct PeekInput {
    pointer: Cell<PeekPointer>,
    dwell: Cell<f64>,
    queued: RefCell<Vec<PeekEvent>>,
}

pub(crate) static PEEK_INPUT: Slot<PeekInput> = Slot::new();

/// How long the pointer may stray past the sidebar and toggle before the peek closes.
pub const PEEK_GRACE: f64 = 0.1;
/// The slide out's fallback, when its spring never reports landing.
pub const PEEK_LEAVE_TIMEOUT: f64 = 0.8;
/// A dock from a peek's fallback, when the docked sidebar's flight never reports landing.
pub const PEEK_HANDOFF_TIMEOUT: f64 = 1.0;

/// The collapsed Inbox sidebar's hover peek (`sidebar-peek-machine.ts`). Only
/// resting at the window's start edge brings it: the toggle docks the sidebar and never peeks
/// it. Each timed phase holds its deadline on `App::clock`, so a late timer from an earlier
/// phase finds nothing to do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SidebarPeekState {
    #[default]
    Idle,
    /// The docked sidebar closed with the pointer at the edge: no peek until it leaves the edge,
    /// or closing it there would bring it straight back.
    Suppressed,
    Dwelling { due_at: f64 },
    Peeking,
    Grace { due_at: f64 },
    Leaving { restore_focus: bool, due_at: f64 },
    HandingOff { due_at: f64 },
}

/// What the peek hears from the shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeekEvent {
    /// The pointer entered or left the start edge's zone. `can_peek`: the sidebar is closed and
    /// nothing holds the pointer elsewhere. `held`: a menu or a rename holds an open peek.
    Edge { inside: bool, can_peek: bool, held: bool },
    /// The pointer entered or left the corridor over the sidebar and its toggle.
    Corridor { inside: bool, held: bool },
    /// What the machine hears of the pointer, which `Shell::peek_event` makes from the two zones:
    /// `can_start_edge`, it rests at the edge and a peek may start; `keep_open`, it's within
    /// the corridor, or the peek is held.
    Pointer { can_start_edge: bool, keep_open: bool },
    /// A press, drag or resize: cancels a dwell, leaves an open peek alone.
    Interrupt,
    Escape,
    Blur,
    /// Keyboard focus left the sidebar, its toggle and its menus.
    FocusLeft,
    DockOpened,
    DockClosed,
    /// The docked sidebar's flight landed, after a hand-off.
    DockSettled,
    /// The slide out landed.
    LeaveSettled,
    /// The sidebar is gone, as when the window becomes narrow.
    Disabled,
}

/// Where the pointer last was, by the peek's two zones.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PeekPointer {
    at_edge: bool,
    can_peek: bool,
    in_corridor: bool,
    held: bool,
}

impl PeekPointer {
    fn heard(&mut self, event: PeekEvent) -> PeekEvent {
        match event {
            PeekEvent::Edge { inside, can_peek, held } => (self.at_edge, self.can_peek, self.held) = (inside, can_peek, held),
            PeekEvent::Corridor { inside, held } => (self.in_corridor, self.held) = (inside, held),
            _ => return event,
        }
        PeekEvent::Pointer { can_start_edge: self.can_start_edge(), keep_open: self.keep_open() }
    }

    fn can_start_edge(self) -> bool {
        self.at_edge && self.can_peek
    }

    fn keep_open(self) -> bool {
        self.in_corridor || self.held
    }
}

/// What a transition reads beside its event: the edge's dwell (`sidebar::PEEK_DELAY`), and
/// whether the pointer rests at the edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PeekCx {
    pub dwell: f64,
    pub at_edge: bool,
}

impl SidebarPeekState {
    /// Whether the sidebar shows as a peek: sliding in, open, sliding out, or handing off to
    /// the dock.
    pub fn shown(self) -> bool {
        matches!(self, Self::Peeking | Self::Grace { .. } | Self::Leaving { .. } | Self::HandingOff { .. })
    }

    /// Whether the peek is out over the panel, not sliding away or docking.
    pub fn open(self) -> bool {
        matches!(self, Self::Peeking | Self::Grace { .. })
    }

    pub fn handed_off(self) -> bool {
        matches!(self, Self::HandingOff { .. })
    }

    /// The next deadline, for a wake.
    pub fn due(self) -> Option<f64> {
        match self {
            Self::Dwelling { due_at } | Self::Grace { due_at } | Self::Leaving { due_at, .. } | Self::HandingOff { due_at } => Some(due_at),
            Self::Idle | Self::Suppressed | Self::Peeking => None,
        }
    }

    /// Applies `event` at `now`: Desktop's `transitionSidebarPeek`, without its toggle trigger.
    pub fn on(&mut self, event: PeekEvent, now: f64, cx: PeekCx) {
        use PeekEvent as E;
        let leaving = |restore_focus| Self::Leaving { restore_focus, due_at: now + PEEK_LEAVE_TIMEOUT };
        let handing_off = Self::HandingOff { due_at: now + PEEK_HANDOFF_TIMEOUT };
        let next = match (*self, event) {
            (_, E::Disabled) => Self::Idle,
            (Self::Idle | Self::Dwelling { .. }, E::DockClosed) if cx.at_edge => Self::Suppressed,
            (Self::Idle, E::Pointer { can_start_edge: true, .. }) => Self::Dwelling { due_at: now + cx.dwell },
            (Self::Suppressed, E::Pointer { .. }) if !cx.at_edge => Self::Idle,
            (Self::Suppressed, E::DockOpened) => Self::Idle,
            (Self::Dwelling { .. }, E::Pointer { can_start_edge: false, .. }) => Self::Idle,
            (Self::Dwelling { .. }, E::Interrupt | E::Escape | E::Blur | E::DockOpened | E::DockClosed) => Self::Idle,
            (Self::Peeking, E::Pointer { keep_open: false, .. }) => Self::Grace { due_at: now + PEEK_GRACE },
            (Self::Grace { .. }, E::Pointer { keep_open: true, .. }) => Self::Peeking,
            (Self::Peeking | Self::Grace { .. }, E::Escape) => leaving(true),
            (Self::Peeking | Self::Grace { .. }, E::Blur | E::FocusLeft | E::DockClosed) => leaving(false),
            (Self::Peeking | Self::Grace { .. }, E::DockOpened) => handing_off,
            // Back at the edge while it slides out: it turns around at once.
            (Self::Leaving { .. }, E::Pointer { can_start_edge: true, .. }) => Self::Peeking,
            (Self::Leaving { .. }, E::DockOpened) => handing_off,
            (Self::Leaving { .. }, E::LeaveSettled) => Self::Idle,
            (Self::HandingOff { .. }, E::DockClosed) => leaving(false),
            (Self::HandingOff { .. }, E::DockSettled) => Self::Idle,
            (state, _) => state,
        };
        *self = next;
    }

    /// Runs out a deadline that has passed. `ready`: the pointer still rests at the edge;
    /// `keep_open`: it's back within the corridor when the grace ends. True on a change.
    fn tick(&mut self, now: f64, ready: bool, keep_open: bool) -> bool {
        if self.due().is_none_or(|at| now + 1e-9 < at) {
            return false;
        }
        *self = match *self {
            Self::Dwelling { .. } if ready => Self::Peeking,
            Self::Grace { .. } if keep_open => Self::Peeking,
            Self::Grace { .. } => Self::Leaving { restore_focus: false, due_at: now + PEEK_LEAVE_TIMEOUT },
            _ => Self::Idle,
        };
        true
    }
}

/// The sidebar peek lives in its own slot to avoid invalidating narrow-window regions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shell {
    /// The narrow window's layout, views and drawers (`narrow`).
    pub narrow: crate::narrow::Narrow,
}

impl App {
    /// The collapsed sidebar's hover-peek state (reads the dedicated `PEEK` slot).
    pub fn peek_state(&self) -> SidebarPeekState {
        *self.kernel.slots.get(&PEEK)
    }

    /// Sets the sidebar hover-peek state directly (used by scenes), touching the slot only on change.
    pub fn set_peek_state(&mut self, next: SidebarPeekState) {
        if *self.kernel.slots.untracked(&PEEK) != next {
            *self.kernel.slots.get_mut(&PEEK) = next;
        }
    }

    /// The peek hears `event` at `now`; the edge and the corridor update the untracked pointer
    /// sample and reach the machine as a `Pointer`, bumping `PEEK` only when its state changes.
    pub fn peek_event(&mut self, event: PeekEvent, now: f64) {
        let input = self.kernel.slots.untracked(&PEEK_INPUT);
        let mut pointer = input.pointer.get();
        let event = pointer.heard(event);
        input.pointer.set(pointer);
        let cx = PeekCx { dwell: input.dwell.get(), at_edge: pointer.at_edge };
        let prev = *self.kernel.slots.untracked(&PEEK);
        let mut next = prev;
        next.on(event, now, cx);
        if next != prev {
            *self.kernel.slots.get_mut(&PEEK) = next;
        }
    }

    /// Hands the peek `event`, applied on the next poll at its clock: handlers don't see the
    /// clock, and a dwell must count from now.
    pub fn queue_peek(&mut self, event: PeekEvent, tx: &mut Tx) {
        if !self.shows_sidebar() {
            return;
        }
        self.kernel.slots.untracked(&PEEK_INPUT).queued.borrow_mut().push(event);
        tx.wake_after(Duration::ZERO);
    }
}

/// Runs out the machines' deadlines on the poll clock, and wakes for the next one.
pub fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let dwell = f64::from(s.diag.knobs.get(&crate::view::PEEK_DELAY));
    let due = |at: Option<f64>| at.is_some_and(|at| now + 1e-9 >= at);
    let input = s.kernel.slots.untracked(&PEEK_INPUT);
    input.dwell.set(dwell);
    let queued = std::mem::take(&mut *input.queued.borrow_mut());
    let mut pointer = input.pointer.get();
    let prev_peek = *s.kernel.slots.untracked(&PEEK);
    let mut next_peek = prev_peek;
    for event in queued {
        let event = pointer.heard(event);
        let cx = PeekCx { dwell, at_edge: pointer.at_edge };
        next_peek.on(event, now, cx);
    }
    input.pointer.set(pointer);
    if due(next_peek.due()) {
        let _ = next_peek.tick(now, pointer.can_start_edge(), pointer.keep_open());
    }
    let peek_changed = next_peek != prev_peek;
    if peek_changed {
        *s.kernel.slots.get_mut(&PEEK) = next_peek;
    }

    if let Some(at) = next_peek.due() {
        tx.wake_after(Duration::from_secs_f64((at - now).max(0.0)));
    }
    peek_changed
}
