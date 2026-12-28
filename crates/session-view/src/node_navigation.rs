//! Lightweight conversation-turn navigation beside the shared timeline.
//!
//! The independent rail keeps stable user IDs; only a jump scrolls the body by its projected row.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use opencode_kit::model::{self, Message, Part, ToolStatus, Transcript};
use rune::{El, col, el, text};

use crate::TimelineHost;
use crate::palette::Pal;

mod effects;
mod preview;
mod render;
pub mod usage;
mod rail;
pub use effects::{apply_effect, close_preview, poll_pending};
pub(crate) use preview::PREVIEW_DELAY;
pub use preview::{
    PreviewEffect, PreviewEvent, PreviewPresence, PreviewSource, PreviewState, step_preview,
};
pub use render::{overlay, snapshot};

const DOT: f32 = 6.0;
const PITCH: f32 = DOT + 5.0;
/// The first delivery intentionally exposes the layout source as a state. A future measured map
/// can replace `EqualSpacing` without changing node identity, target rows, or interaction code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode {
    EqualSpacing,
    TranscriptMap,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutSnapshot {
    pub mode: LayoutMode,
    pub generation: u64,
    pub measured: bool,
    pub node_count: usize,
    pub visibility: RailVisibility,
}

/// Describes whether the navigation rail participates in this window's interaction tree.
/// Hidden rails keep the projected node cache available for a wider window while removing their
/// hit targets and focus stops from narrow layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailVisibility {
    Hidden { reason: RailHiddenReason },
    Visible { density: RailDensity },
    Collapsed { reason: RailHiddenReason },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailHiddenReason {
    NarrowWindow,
    ShortSession,
    TouchLayout,
    NoNodes,
    HostClosed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailDensity {
    Normal,
    Compact,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NavigationScope {
    pub source_id: u64,
    pub session_id: String,
    pub service_generation: u64,
}

impl NavigationScope {
    pub fn new(source_id: u64, session_id: impl Into<String>, service_generation: u64) -> Self {
        Self {
            source_id,
            session_id: session_id.into(),
            service_generation,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TargetState {
    Ready {
        row_key: String,
        projection_generation: u64,
    },
    WaitingForProjection {
        message_id: String,
    },
    WaitingForHistory {
        message_id: String,
        request: HistoryRequest,
    },
    Unavailable {
        message_id: String,
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HistoryRequest {
    Pending,
    InFlight,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigationState {
    Idle,
    Requested {
        node_id: String,
        target: TargetState,
    },
    WaitingForProjection {
        node_id: String,
        target: TargetState,
    },
    WaitingForHistory {
        node_id: String,
        target: TargetState,
    },
    Scrolling {
        node_id: String,
        row_key: String,
        projection_generation: u64,
    },
    Settled {
        node_id: String,
        row_key: String,
        projection_generation: u64,
    },
    Unavailable {
        node_id: String,
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigationEvent {
    Request {
        node_id: String,
        target: TargetState,
    },
    TargetChanged {
        node_id: String,
        target: TargetState,
    },
    RowGeometry {
        row_key: String,
    },
    TargetUnavailable {
        node_id: String,
        reason: String,
    },
    ScopeClosed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigationEffect {
    None,
    ScrollToRow(String),
    RequestProjectionRetry,
    RequestHistoryRetry,
    Clear,
}

/// Applies one navigation action. Effects are returned for the host to execute, keeping row
/// scrolling and focus changes out of the state transition itself.
pub fn step_navigation(state: &mut NavigationState, event: NavigationEvent) -> NavigationEffect {
    match event {
        NavigationEvent::Request { node_id, target } => {
            *state = NavigationState::Requested { node_id, target };
            NavigationEffect::None
        }
        NavigationEvent::TargetChanged { node_id, target } => {
            if let (
                NavigationState::Settled {
                    node_id: current,
                    row_key,
                    projection_generation,
                }
                | NavigationState::Scrolling {
                    node_id: current,
                    row_key,
                    projection_generation,
                },
                TargetState::Ready {
                    row_key: next_row,
                    projection_generation: next_generation,
                },
            ) = (&mut *state, &target)
                && current == &node_id
                && row_key == next_row
            {
                // A new projection can append unrelated rows while the reader scrolls.
                // Only a new request or a different target needs another scroll.
                *projection_generation = *next_generation;
                return NavigationEffect::None;
            }
            let resolves = matches!(
                state,
                NavigationState::Requested { node_id: current, .. }
                    | NavigationState::WaitingForProjection { node_id: current, .. }
                    | NavigationState::WaitingForHistory { node_id: current, .. }
                    | NavigationState::Scrolling { node_id: current, .. }
                    | NavigationState::Settled { node_id: current, .. }
                    | NavigationState::Unavailable { node_id: current, .. }
                    if current == &node_id
            );
            if !resolves {
                return NavigationEffect::None;
            }
            *state = match target.clone() {
                TargetState::Ready {
                    row_key,
                    projection_generation,
                } => NavigationState::Scrolling {
                    node_id,
                    row_key: row_key.clone(),
                    projection_generation,
                },
                TargetState::WaitingForProjection { .. } => {
                    NavigationState::WaitingForProjection { node_id, target }
                }
                TargetState::WaitingForHistory { .. } => {
                    NavigationState::WaitingForHistory { node_id, target }
                }
                TargetState::Unavailable { reason, .. } => {
                    NavigationState::Unavailable { node_id, reason }
                }
            };
            match state {
                NavigationState::Scrolling { row_key, .. } => {
                    NavigationEffect::ScrollToRow(row_key.clone())
                }
                NavigationState::WaitingForProjection { .. } => {
                    NavigationEffect::RequestProjectionRetry
                }
                NavigationState::WaitingForHistory { target, .. } => {
                    if matches!(
                        target,
                        TargetState::WaitingForHistory {
                            request: HistoryRequest::InFlight,
                            ..
                        }
                    ) {
                        NavigationEffect::None
                    } else {
                        NavigationEffect::RequestHistoryRetry
                    }
                }
                NavigationState::Unavailable { .. } => NavigationEffect::Clear,
                _ => NavigationEffect::None,
            }
        }
        NavigationEvent::RowGeometry { row_key } => {
            if let NavigationState::Scrolling {
                node_id,
                row_key: target,
                projection_generation,
            } = state
                && target == &row_key
            {
                let node_id = node_id.clone();
                *state = NavigationState::Settled {
                    node_id,
                    row_key,
                    projection_generation: *projection_generation,
                };
            }
            NavigationEffect::None
        }
        NavigationEvent::TargetUnavailable { node_id, reason } => {
            let matches = matches!(
                state,
                NavigationState::Requested { node_id: current, .. }
                    | NavigationState::WaitingForProjection { node_id: current, .. }
                    | NavigationState::WaitingForHistory { node_id: current, .. }
                    | NavigationState::Scrolling { node_id: current, .. }
                    | NavigationState::Settled { node_id: current, .. }
                    if current == &node_id
            );
            if matches {
                *state = NavigationState::Unavailable { node_id, reason };
                NavigationEffect::Clear
            } else {
                NavigationEffect::None
            }
        }
        NavigationEvent::ScopeClosed => {
            *state = NavigationState::Idle;
            NavigationEffect::Clear
        }
    }
}

struct NavigationEntry {
    state: NavigationState,
    pending: Vec<NavigationEffect>,
    projection_generation: u64,
    history_generation: u64,
    geometry_generation: u64,
    current_node: Option<String>,
    current_generation: u64,
    projection_request: Option<(String, u64, u64)>,
    history_request: Option<(String, u64, u64)>,
    scroll_request: Option<(String, u64, u64)>,
    preview: PreviewState,
    rail: rail::Rail,
}

#[derive(Default)]
pub struct NavigationStore {
    repaint: rune::Tracked<()>,
    // Rune only reports layout changes. The same window can switch transcripts or reconnect
    // without resizing the timeline, so its viewport must outlive any one navigation scope.
    viewport: std::cell::Cell<[f32; 2]>,
    highlight: rune::Tracked<rail::Highlight>,
    scroll: Rc<std::cell::Cell<rail::Scroll>>,
    entries: RefCell<HashMap<NavigationScope, NavigationEntry>>,
    active: RefCell<Option<NavigationScope>>,
}

impl NavigationStore {
    fn entry(&self, scope: &NavigationScope) -> std::cell::RefMut<'_, NavigationEntry> {
        std::cell::RefMut::map(self.entries.borrow_mut(), |entries| {
            entries
                .entry(scope.clone())
                .or_insert_with(|| NavigationEntry {
                    state: NavigationState::Idle,
                    pending: Vec::new(),
                    projection_generation: 0,
                    history_generation: 0,
                    geometry_generation: 0,
                    current_node: None,
                    current_generation: 0,
                    projection_request: None,
                    history_request: None,
                    scroll_request: None,
                    preview: PreviewState::Away,
                    rail: rail::Rail::default(),
                })
        })
    }

    fn clear_request_keys(entry: &mut NavigationEntry) {
        entry.projection_request = None;
        entry.history_request = None;
        entry.scroll_request = None;
    }

    fn remember_effect(
        entry: &mut NavigationEntry,
        effect: &NavigationEffect,
        node_id: &str,
        projection_generation: u64,
        history_generation: u64,
    ) {
        match effect {
            NavigationEffect::RequestProjectionRetry => {
                entry.projection_request = Some((
                    node_id.to_owned(),
                    projection_generation,
                    history_generation,
                ));
            }
            NavigationEffect::RequestHistoryRetry => {
                entry.history_request = Some((
                    node_id.to_owned(),
                    projection_generation,
                    history_generation,
                ));
            }
            NavigationEffect::ScrollToRow(row_key) => {
                entry.scroll_request =
                    Some((row_key.clone(), projection_generation, history_generation));
            }
            NavigationEffect::Clear => Self::clear_request_keys(entry),
            NavigationEffect::None => {}
        }
    }

    fn should_queue_effect(
        entry: &mut NavigationEntry,
        effect: &NavigationEffect,
        node_id: &str,
        projection_generation: u64,
        history_generation: u64,
    ) -> bool {
        let key = (
            node_id.to_owned(),
            projection_generation,
            history_generation,
        );
        let duplicate = match effect {
            NavigationEffect::RequestProjectionRetry => {
                entry.projection_request.as_ref() == Some(&key)
            }
            NavigationEffect::RequestHistoryRetry => entry.history_request.as_ref() == Some(&key),
            NavigationEffect::ScrollToRow(row_key) => {
                entry.scroll_request.as_ref()
                    == Some(&(row_key.clone(), projection_generation, history_generation))
            }
            NavigationEffect::Clear | NavigationEffect::None => false,
        };
        if !duplicate {
            Self::remember_effect(
                entry,
                effect,
                node_id,
                projection_generation,
                history_generation,
            );
        }
        !duplicate
    }

    pub fn state(&self, scope: &NavigationScope) -> NavigationState {
        self.entries
            .borrow()
            .get(scope)
            .map_or(NavigationState::Idle, |entry| entry.state.clone())
    }

    fn is_active(&self, scope: &NavigationScope) -> bool {
        self.active.borrow().as_ref() == Some(scope)
    }

    pub fn request(
        &self,
        scope: &NavigationScope,
        node_id: String,
        target: TargetState,
    ) -> NavigationEffect {
        if !self.is_active(scope) {
            return NavigationEffect::None;
        }
        let mut entry = self.entry(scope);
        entry.pending.clear();
        Self::clear_request_keys(&mut entry);
        step_navigation(
            &mut entry.state,
            NavigationEvent::Request {
                node_id: node_id.clone(),
                target: target.clone(),
            },
        );
        let effect = step_navigation(
            &mut entry.state,
            NavigationEvent::TargetChanged { node_id, target },
        );
        let generation = match &entry.state {
            NavigationState::Scrolling {
                projection_generation,
                ..
            } => *projection_generation,
            _ => entry.projection_generation,
        };
        let requested_node = match &entry.state {
            NavigationState::Requested { node_id, .. }
            | NavigationState::WaitingForProjection { node_id, .. }
            | NavigationState::WaitingForHistory { node_id, .. }
            | NavigationState::Scrolling { node_id, .. }
            | NavigationState::Settled { node_id, .. }
            | NavigationState::Unavailable { node_id, .. } => node_id.as_str(),
            NavigationState::Idle => "",
        }
        .to_owned();
        let history_generation = entry.history_generation;
        Self::remember_effect(
            &mut entry,
            &effect,
            &requested_node,
            generation,
            history_generation,
        );
        effect
    }

    /// Makes `scope` the only scope allowed to retain pending navigation work in this store.
    /// Route changes and service replacement therefore discard effects belonging to the old view.
    pub fn activate(&self, scope: &NavigationScope) {
        let previous = self.active.replace(Some(scope.clone()));
        if let Some(previous) = previous.filter(|previous| previous != scope) {
            self.suspend(&previous);
        }
    }

    /// Closes the currently active scope when the host leaves a session route.
    pub fn deactivate(&self) {
        let previous = self.active.take();
        if let Some(previous) = previous {
            self.suspend(&previous);
        }
    }

    pub fn reconcile(
        &self,
        scope: &NavigationScope,
        node_id: String,
        target: TargetState,
        projection_generation: u64,
        history_generation: u64,
    ) -> NavigationEffect {
        if !self.is_active(scope) {
            return NavigationEffect::None;
        }
        let mut entry = self.entry(scope);
        if projection_generation < entry.projection_generation
            || history_generation < entry.history_generation
        {
            return NavigationEffect::None;
        }
        let generation_changed = projection_generation > entry.projection_generation
            || history_generation > entry.history_generation;
        entry.projection_generation = projection_generation;
        entry.history_generation = history_generation;
        let fallback_node = node_id.clone();
        let previous = entry.state.clone();
        let effect = step_navigation(
            &mut entry.state,
            NavigationEvent::TargetChanged { node_id, target },
        );
        let current_node = match &entry.state {
            NavigationState::Requested { node_id, .. }
            | NavigationState::WaitingForProjection { node_id, .. }
            | NavigationState::WaitingForHistory { node_id, .. }
            | NavigationState::Scrolling { node_id, .. }
            | NavigationState::Unavailable { node_id, .. } => node_id.clone(),
            _ => fallback_node,
        };
        if entry.state != previous {
            // Keep a jump awaiting delivery only while it still targets this row.
            let NavigationEntry { state, pending, .. } = &mut *entry;
            pending.retain(|queued| {
                matches!((queued, &*state),
                    (NavigationEffect::ScrollToRow(key), NavigationState::Scrolling {row_key, ..})
                    if key == row_key)
            });
        }
        if !matches!(effect, NavigationEffect::None)
            && (entry.state != previous || generation_changed)
            && Self::should_queue_effect(
                &mut entry,
                &effect,
                &current_node,
                projection_generation,
                history_generation,
            )
        {
            entry.pending.push(effect.clone());
        }
        effect
    }

    pub fn observe_geometry(
        &self,
        scope: &NavigationScope,
        geometry_generation: u64,
        row_key: &str,
    ) {
        if !self.is_active(scope) {
            return;
        }
        let mut entry = self.entry(scope);
        if geometry_generation < entry.geometry_generation {
            return;
        }
        entry.geometry_generation = geometry_generation;
        step_navigation(
            &mut entry.state,
            NavigationEvent::RowGeometry {
                row_key: row_key.to_owned(),
            },
        );
    }

    pub fn set_current(
        &self,
        scope: &NavigationScope,
        geometry_generation: u64,
        node_id: Option<String>,
    ) {
        if !self.is_active(scope) {
            return;
        }
        let mut entry = self.entry(scope);
        if geometry_generation < entry.current_generation {
            return;
        }
        entry.current_generation = geometry_generation;
        entry.current_node = node_id;
    }

    pub fn current(&self, scope: &NavigationScope) -> Option<String> {
        self.entries
            .borrow()
            .get(scope)
            .and_then(|entry| entry.current_node.clone())
    }

    pub fn take_pending(&self, scope: &NavigationScope) -> Vec<NavigationEffect> {
        if !self.is_active(scope) {
            return Vec::new();
        }
        let mut entry = self.entry(scope);
        std::mem::take(&mut entry.pending)
    }

    /// Allows a host to retry an effect that could not be accepted yet, such as a history request
    /// still inside the paging machine's cooldown window.
    pub fn release_effect(&self, scope: &NavigationScope, effect: &NavigationEffect) {
        if !self.is_active(scope) {
            return;
        }
        let mut entry = self.entry(scope);
        match effect {
            NavigationEffect::RequestProjectionRetry => entry.projection_request = None,
            NavigationEffect::RequestHistoryRetry => entry.history_request = None,
            NavigationEffect::ScrollToRow(_) | NavigationEffect::Clear | NavigationEffect::None => {
            }
        }
    }

    /// Requeues a host effect after the host declined it for now. The next frame can retry after
    /// the host's own cooldown or loading state has advanced.
    pub fn retry_effect(&self, scope: &NavigationScope, effect: NavigationEffect) {
        if !self.is_active(scope) || matches!(effect, NavigationEffect::None) {
            return;
        }
        let mut entry = self.entry(scope);
        Self::release_entry_effect(&mut entry, &effect);
        let node_id = match &entry.state {
            NavigationState::Requested { node_id, .. }
            | NavigationState::WaitingForProjection { node_id, .. }
            | NavigationState::WaitingForHistory { node_id, .. }
            | NavigationState::Scrolling { node_id, .. }
            | NavigationState::Settled { node_id, .. }
            | NavigationState::Unavailable { node_id, .. } => node_id.clone(),
            NavigationState::Idle => String::new(),
        };
        let projection_generation = entry.projection_generation;
        let history_generation = entry.history_generation;
        Self::remember_effect(
            &mut entry,
            &effect,
            &node_id,
            projection_generation,
            history_generation,
        );
        entry.pending.push(effect);
    }

    fn release_entry_effect(entry: &mut NavigationEntry, effect: &NavigationEffect) {
        match effect {
            NavigationEffect::RequestProjectionRetry => entry.projection_request = None,
            NavigationEffect::RequestHistoryRetry => entry.history_request = None,
            NavigationEffect::ScrollToRow(_) | NavigationEffect::Clear | NavigationEffect::None => {
            }
        }
    }

    pub fn target_unavailable(
        &self,
        scope: &NavigationScope,
        node_id: String,
        reason: String,
    ) -> NavigationEffect {
        if !self.is_active(scope) {
            return NavigationEffect::None;
        }
        let mut entry = self.entry(scope);
        let effect = step_navigation(
            &mut entry.state,
            NavigationEvent::TargetUnavailable { node_id, reason },
        );
        Self::clear_request_keys(&mut entry);
        if !matches!(effect, NavigationEffect::None) {
            entry.pending.clear();
            entry.pending.push(effect.clone());
        }
        effect
    }

    pub fn close(&self, scope: &NavigationScope) {
        self.suspend(scope);
        rail::step(&mut self.entry(scope).rail, rail::Event::Body);
    }

    fn suspend(&self, scope: &NavigationScope) {
        let mut entry = self.entry(scope);
        rail::step(&mut entry.rail, rail::Event::Suspend);
        step_navigation(&mut entry.state, NavigationEvent::ScopeClosed);
        step_preview(&mut entry.preview, PreviewEvent::Close);
        entry.pending.clear();
        Self::clear_request_keys(&mut entry);
    }

    pub fn preview(&self, scope: &NavigationScope) -> PreviewState {
        self.entries
            .borrow()
            .get(scope)
            .map_or(PreviewState::Away, |entry| entry.preview.clone())
    }

    pub fn preview_enter(
        &self,
        scope: &NavigationScope,
        node_id: String,
        anchor: String,
        source: PreviewSource,
        now: f64,
        delay: f64,
    ) -> PreviewEffect {
        if !self.is_active(scope) {
            return PreviewEffect::None;
        }
        let mut entry = self.entry(scope);
        step_preview(
            &mut entry.preview,
            PreviewEvent::Enter {
                node_id,
                anchor,
                source,
                now,
                delay,
            },
        )
    }

    pub fn preview_leave(
        &self,
        scope: &NavigationScope,
        node_id: String,
        source: PreviewSource,
        now: f64,
    ) -> PreviewEffect {
        if !self.is_active(scope) {
            return PreviewEffect::None;
        }
        let mut entry = self.entry(scope);
        step_preview(
            &mut entry.preview,
            PreviewEvent::Leave {
                node_id,
                source,
                now,
            },
        )
    }

    pub fn poll_preview(&self, scope: &NavigationScope, now: f64) -> PreviewEffect {
        if !self.is_active(scope) {
            return PreviewEffect::None;
        }
        let mut entry = self.entry(scope);
        let (node_id, anchor, due) = match &entry.preview {
            PreviewState::Waiting {
                node_id,
                anchor,
                due,
                ..
            } => (node_id.clone(), anchor.clone(), *due),
            PreviewState::Closing {
                node_id,
                anchor,
                due,
            } => (node_id.clone(), anchor.clone(), *due),
            _ => return PreviewEffect::None,
        };
        if now < due {
            return PreviewEffect::WakeAt(due);
        }
        step_preview(
            &mut entry.preview,
            PreviewEvent::Due {
                node_id,
                anchor,
                now,
            },
        )
    }

    pub fn clear_preview(&self, scope: &NavigationScope) -> PreviewEffect {
        if !self.is_active(scope) {
            return PreviewEffect::None;
        }
        let mut entry = self.entry(scope);
        rail::step(&mut entry.rail, rail::Event::Dismiss);
        rune::Tracked::touch(&self.repaint);
        step_preview(&mut entry.preview, PreviewEvent::Close)
    }
}
