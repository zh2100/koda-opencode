//! Shared OpenCode session timeline (`p255`).
//!
//! Renders an [`opencode_kit::model::Transcript`] in a virtualized, bottom-following timeline with
//! user bubbles (long-prompt folding, `@` mention badges, quote cards, images, hover copy),
//! assistant turns (Markdown, `genui`, Mermaid diagrams, reasoning, folded tool groups, subagent
//! cards, question rows, inline images, turn errors/retries, compactions, notices, streamed line
//! reveal, Working/Copy/Interrupted tail), linear bottom fade, two-layer live overlay scroll bar,
//! and "Jump to latest", with no OpenCode (Rune)-only shell or side-panel assumptions inside.

mod host;
pub use host::TimelineHost;

pub use opencode_runtime::detail;
pub use opencode_ui::keymap::base as keymap;
pub use opencode_ui::{
    dialog, focus, inline, keycap, odometer, palette, roll, scroller, sheet, themes,
};

pub mod activity;
pub mod agent_start;
pub mod arrivals;
pub mod compaction;
pub mod composer;
pub mod copied;
pub mod diagram;
pub mod disclosure;
pub mod dock;
pub mod experiments;
pub mod fixture;
pub mod fold;
pub mod follow;
pub mod genui;
pub mod images;
pub mod jump;
pub mod knobs;
pub mod line_reveal;
pub mod node_navigation;
pub mod pickers;
pub mod popover;
pub mod question_row;
pub mod recall;
pub mod returning;
pub mod run_state;
pub mod session_chips;
pub mod sources_chip;
pub mod story;
pub mod style;
pub mod subagent_card;
pub mod timeline;
pub mod title;
pub mod tools;
pub mod traits;
pub mod turn_diff;
pub mod turn_errors;
pub mod turns;
pub mod usage;
pub mod user_parts;
pub mod user_quotes;
mod video;
pub mod working;

use opencode_kit::model::Transcript;
use rune::{Cx, El, Tx, Waker};

pub use traits::{TimelineActions, TimelineClock, TimelineStateAccess, TranscriptSource};

/// Bundled per-window state for a host that embeds a session timeline.
#[derive(Default)]
pub struct ViewState {
    pub expanded: disclosure::Disclosures,
    pub copied: copied::Copied,
    pub working: working::Working,
    pub diagram: diagram::Diagrams,
    pub media: images::MediaStore,
    pub line_hold: line_reveal::Hold,
    pub ends: jump::Ends,
    pub composer: composer::ComposerState,
    pub navigation: node_navigation::NavigationStore,
    /// This window's part in display math: its wake and what it has seen finish.
    pub math: rune_kit::math::Client,
}

impl ViewState {
    /// Connects the background waker for media decoding and display math.
    pub fn setup(&mut self, waker: Waker, _headless: bool) {
        self.math.set_waker(waker.clone());
        self.media.set_waker(waker);
    }
}

/// Implements [`TimelineHost`]'s state-accessor pairs by delegating to a [`ViewState`] field.
#[macro_export]
macro_rules! delegate_view_state {
    ($field:ident) => {
        fn expanded(&self) -> &$crate::disclosure::Disclosures {
            &self.$field.expanded
        }
        fn expanded_mut(&mut self) -> &mut $crate::disclosure::Disclosures {
            &mut self.$field.expanded
        }
        fn copied_state(&self) -> &$crate::copied::Copied {
            &self.$field.copied
        }
        fn copied_state_mut(&mut self) -> &mut $crate::copied::Copied {
            &mut self.$field.copied
        }
        fn working_state(&self) -> &$crate::working::Working {
            &self.$field.working
        }
        fn working_state_mut(&mut self) -> &mut $crate::working::Working {
            &mut self.$field.working
        }
        fn diagrams(&self) -> &$crate::diagram::Diagrams {
            &self.$field.diagram
        }
        fn diagrams_mut(&mut self) -> &mut $crate::diagram::Diagrams {
            &mut self.$field.diagram
        }
        fn media_store(&self) -> &$crate::images::MediaStore {
            &self.$field.media
        }
        fn media_store_mut(&mut self) -> &mut $crate::images::MediaStore {
            &mut self.$field.media
        }
        fn line_hold(&self) -> &$crate::line_reveal::Hold {
            &self.$field.line_hold
        }
        fn line_hold_mut(&mut self) -> &mut $crate::line_reveal::Hold {
            &mut self.$field.line_hold
        }
        fn ends(&self) -> &$crate::jump::Ends {
            &self.$field.ends
        }
        fn ends_mut(&mut self) -> &mut $crate::jump::Ends {
            &mut self.$field.ends
        }
        fn navigation_store(&self) -> &$crate::node_navigation::NavigationStore {
            &self.$field.navigation
        }
        fn navigation_store_mut(&mut self) -> &mut $crate::node_navigation::NavigationStore {
            &mut self.$field.navigation
        }
        fn math_client(&self) -> Option<&rune_kit::math::Client> {
            Some(&self.$field.math)
        }
    };
}

/// Full timeline region: virtualized message stack, linear bottom fade, live overlay scroll bar,
/// and floating `pills` + "Jump to latest" button. A session `header` sticks over the
/// timeline's top as rows scroll under it (`timeline::timeline`).
pub fn timeline_area<S: TimelineHost>(
    s: &S,
    p: &palette::Pal,
    id: &str,
    t: Option<&Transcript>,
    pills: Vec<El>,
    header: Option<El>,
) -> El {
    style::set_content_w(s.content_width());
    let lane = jump::lane(!pills.is_empty());
    let top = if header.is_some() {
        style::HEADER_H
    } else {
        0.0
    };
    let body = jump::over(
        s,
        p,
        id,
        timeline::timeline(s, p, id, t, lane, header),
        pills,
        top,
    );
    node_navigation::overlay(s, p, id, t, body, top)
}

/// Read-only session timeline region (`timeline_area` with no composer activity pills).
pub fn read_only<S: TimelineHost>(s: &S, p: &palette::Pal, id: &str, t: Option<&Transcript>) -> El {
    diagram::prepare(s);
    timeline_area(s, p, id, t, Vec::new(), None)
}

/// Modal overlays opened from timeline rows (full-size image viewer, Mermaid diagram lightbox and
/// Execute's View code dialog).
pub fn overlays<S: TimelineHost>(s: &S, p: &palette::Pal, cx: &mut Cx<S>) -> Vec<El> {
    let mut out = Vec::new();
    out.extend(images::viewer(s, p, cx));
    out.extend(diagram::view(s, p, cx));
    out.extend(tools::details_overlay(s, p, cx));
    out
}

/// A press with no modifier key held. A link to another session in the timeline opens only on
/// one: Desktop's `navigate` returns on `altKey || ctrlKey || metaKey || shiftKey`
/// (`tool-renderer.tsx`, `session-timeline-row.tsx`), and its window-open handler refuses the
/// app's own address a modified click would open.
pub(crate) fn plain_click(tx: &Tx) -> bool {
    let m = tx.mods();
    !(m.shift || m.alt || m.ctrl || m.cmd || m.logo)
}

/// Advances all shared timeline animations and timers for one frame.
pub fn poll<S: TimelineHost>(s: &mut S, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    changed |= turn_errors::poll(s, tx);
    changed |= working::sync(s, tx);
    changed |= disclosure::poll(s, now, tx);
    changed |= timeline::projection_poll(s, tx);
    changed |= line_reveal::poll(s, now, tx);
    changed |= copied::poll(s, now, tx);
    changed |= diagram::poll(s, now, tx);
    changed |= images::poll(s, now, tx);
    changed |= poll_math(s);
    changed |= node_navigation::poll_pending(s, tx);
    changed
}

/// True on this window's frame after background LaTeX renders finish, so the rows that drew them
/// (only those: `rune_kit::math::version`) swap from the code fallback to the rendered equation
/// without waiting for user input.
pub fn poll_math<S: TimelineHost>(s: &S) -> bool {
    s.math_client().is_some_and(rune_kit::math::Client::changed)
}

/// All ⌘⇧K knob groups owned by `session-view`.
pub const KNOB_GROUPS: &[rune_knobs::Group] = &[
    knobs::TIMELINE_GROUP,
    disclosure::GROUP,
    knobs::WORKING,
    compaction::GROUP,
    copied::GROUP,
];
