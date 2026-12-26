//! Settings search (`settings/search.tsx`, `search-index.ts`, `search-results.ts`,
//! `search-machine.ts`): the rail's field finds pages, every row of every page, the servers and
//! their projects, and what plugins' manifests and pages declare. Its results take the page
//! list's place in the rail, grouped under sticky headers; opening one shows its page, scrolls
//! its row to the middle and lights it for 1.8 s, while the results stay beside it. ⌘F
//! (`settings.search.focus`) focuses the field; Escape clears it, then leaves Settings. The same
//! index answers the command palette's Settings results ([`palette`], [`reveal`]).

use opencode_i18n::{key, t};
use opencode_kit::servers::ServerKey;
use opencode_ui::keymap::{self, Bind};
use rune::{Icon, Key, KeyEvent, TextEdit, Tx};

use crate::host::SettingsHost;
use crate::pages::{self, ExtensionsTab, Page};

mod view;

pub use view::{field, results};

/// How many results show before "Narrow your search" (`shown`'s 60).
const SHOWN: usize = 60;
/// How long a revealed row stays lit before starting its fade.
const REVEAL_LIT_S: f64 = 0.05;
/// How long a revealed row stays lit (`settings-search-reveal`).
const REVEAL_S: f64 = 1.8;

/// One thing settings search finds.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub description: String,
    pub keywords: String,
    /// What it belongs to: a server's name, a plugin's, or nothing for the app's own.
    pub owner: String,
    /// Where it is, as the result names it: "Preferences / General", "Appearance".
    pub where_: String,
    pub page: Page,
    /// The row it reveals (`data-action`), none for a page.
    pub target: Option<String>,
    pub subtab: Option<ExtensionsTab>,
    /// A page of its own ("Pages").
    pub top: bool,
    /// A server or a project rather than a setting.
    pub entity: bool,
    pub project: Option<String>,
    pub icon: &'static Icon,
    /// The server whose page it's on, when Settings lists more than one: opening it shows that
    /// server's pages.
    pub server: Option<ServerKey>,
}

/// The rail's search: its field, the lit and opened results, and the row being revealed.
#[derive(Default)]
pub struct Find {
    pub query: TextEdit,
    /// The result the arrows light, by id.
    pub highlighted: Option<String>,
    /// The result opened last (`aria-current`), by id.
    pub selected: Option<String>,
    /// The target id opened from search or palette, kept for the visit so collapsible sections
    /// (such as Settings > Browser > Advanced) can auto-reveal the target row.
    pub revealed_target: Option<String>,
    /// The row a result or the palette opened, lit then faded on the app's clock.
    reveal: Reveal,
    /// In narrow layouts, selecting a result collapses the results overlay until the query is edited or refocused.
    pub collapsed_narrow: bool,
}

/// Three-phase highlight-then-fade timer for the row opened from search or the command palette.
#[derive(Clone, Debug, Default, PartialEq)]
enum Reveal {
    #[default]
    Idle,
    /// First frame draws it lit until `fade_at`; `end_at` carries when the subsequent fade ends.
    Lit {
        target: String,
        fade_at: f64,
        end_at: f64,
    },
    /// Fading out until `end_at`.
    Fading { target: String, end_at: f64 },
}

enum RevealEvent {
    Start { target: String, now: f64 },
    Tick { now: f64 },
    Clear,
}

enum RevealEffect {
    None,
    Changed {
        wake_after: Option<std::time::Duration>,
    },
}

impl Reveal {
    fn step(&mut self, event: RevealEvent) -> RevealEffect {
        match (std::mem::take(self), event) {
            (_, RevealEvent::Start { target, now }) => {
                *self = Self::Lit {
                    target,
                    fade_at: now + REVEAL_LIT_S,
                    end_at: now + REVEAL_S + 0.1,
                };
                RevealEffect::Changed {
                    wake_after: Some(std::time::Duration::from_millis(50)),
                }
            }
            (Self::Idle, RevealEvent::Clear | RevealEvent::Tick { .. }) => RevealEffect::None,
            (Self::Lit { .. } | Self::Fading { .. }, RevealEvent::Clear) => {
                RevealEffect::Changed { wake_after: None }
            }
            (
                Self::Lit {
                    target,
                    fade_at,
                    end_at,
                },
                RevealEvent::Tick { now },
            ) => {
                if now > fade_at {
                    *self = Self::Fading { target, end_at };
                    RevealEffect::Changed {
                        wake_after: Some(std::time::Duration::from_secs_f64(REVEAL_S + 0.1)),
                    }
                } else {
                    *self = Self::Lit {
                        target,
                        fade_at,
                        end_at,
                    };
                    RevealEffect::None
                }
            }
            (Self::Fading { target, end_at }, RevealEvent::Tick { now }) => {
                if now > end_at {
                    RevealEffect::Changed { wake_after: None }
                } else {
                    *self = Self::Fading { target, end_at };
                    RevealEffect::None
                }
            }
        }
    }
}

/// Whether the rail shows results instead of its pages.
pub fn active(s: &dyn SettingsHost) -> bool {
    !s.settings_pages().find.query.text.trim().is_empty()
}

/// Target entry id opened from settings search or palette for the current visit.
pub fn revealed_target(s: &dyn SettingsHost) -> Option<&str> {
    s.settings_pages().find.revealed_target.as_deref()
}

/// Whether row `target` is being revealed: `Some(true)` while lit, `Some(false)` while it fades.
pub fn reveal_of(s: &dyn SettingsHost, target: &str) -> Option<bool> {
    match &s.settings_pages().find.reveal {
        Reveal::Lit { target: t, .. } if t == target => Some(true),
        Reveal::Fading { target: t, .. } if t == target => Some(false),
        _ => None,
    }
}

/// Clears the search, as Escape or closing Settings does.
pub fn clear(s: &mut dyn SettingsHost) {
    let find = &mut s.settings_pages_mut().find;
    let focused = find.query.focused;
    *find = Find::default();
    find.query.focused = focused;
}

/// A page opened from the rail ends the reveal, as another view does.
pub fn leave(s: &mut dyn SettingsHost) {
    s.settings_pages_mut().find.revealed_target = None;
    s.settings_pages_mut().find.reveal.step(RevealEvent::Clear);
}

/// Starts the lit row's fade after its first frame, and drops it once faded.
pub fn poll(s: &mut dyn SettingsHost, tx: &mut Tx) -> bool {
    let now = s.clock();
    let open = s.settings_open();
    match &s.settings_pages().find.reveal {
        Reveal::Idle => return false,
        Reveal::Lit { fade_at, .. } if open && now <= *fade_at => {
            tx.wake_after(std::time::Duration::from_millis(50));
            return false;
        }
        Reveal::Fading { end_at, .. } if open && now <= *end_at => return false,
        _ => {}
    }
    let event = if !open {
        RevealEvent::Clear
    } else {
        RevealEvent::Tick { now }
    };
    match s.settings_pages_mut().find.reveal.step(event) {
        RevealEffect::Changed { wake_after } => {
            if let Some(d) = wake_after {
                tx.wake_after(d);
            }
            true
        }
        RevealEffect::None => false,
    }
}

mod catalog;
mod index;
mod interactions;
pub use index::index;
pub use interactions::{active_index, category, category_label, key, open, palette, rank, reveal, shown};
