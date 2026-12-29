//! Inbox pins in Desktop’s `navigation.pins` format (packages/app/src/shell/tabs/pins.ts).
//! Preserve old groups on disk and list their sessions in pin order.

use std::collections::{BTreeMap, BTreeSet};

use opencode_kernel::Slot;
use opencode_kit::servers::ServerKey;
use serde_json::{Value, json};

use crate::App;

pub static PINS: Slot<PinsState> = Slot::new();

const GLOBAL: &str = "opencode.global.dat";
const KEY: &str = "navigation.pins";

/// Colors stored on existing groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PinColor {
    Blue,
    Green,
    Orange,
    Purple,
    Pink,
    Cyan,
    Gray,
}

const ALL_COLORS: [PinColor; 7] = [
    PinColor::Blue,
    PinColor::Green,
    PinColor::Orange,
    PinColor::Purple,
    PinColor::Pink,
    PinColor::Cyan,
    PinColor::Gray,
];

impl PinColor {
    pub fn name(self) -> &'static str {
        match self {
            PinColor::Blue => "blue",
            PinColor::Green => "green",
            PinColor::Orange => "orange",
            PinColor::Purple => "purple",
            PinColor::Pink => "pink",
            PinColor::Cyan => "cyan",
            PinColor::Gray => "gray",
        }
    }

    pub fn parse(raw: Option<&str>) -> Option<PinColor> {
        ALL_COLORS.into_iter().find(|c| Some(c.name()) == raw)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PinRef {
    pub server: ServerKey,
    pub session_id: String,
}

impl PinRef {
    pub fn new(server: ServerKey, session_id: impl Into<String>) -> Self {
        Self { server, session_id: session_id.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinGroup {
    pub id: String,
    pub name: String,
    pub color: PinColor,
    pub sessions: Vec<PinRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinItem {
    Session(PinRef),
    Group(PinGroup),
}

/// Persisted `navigation.pins` document (`PinsStateSchema`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinsDoc {
    pub items: Vec<PinItem>,
    pub collapsed: BTreeMap<String, bool>,
}

impl PinsDoc {
    pub fn to_json(&self) -> Value {
        let items: Vec<Value> = self
            .items
            .iter()
            .map(|item| match item {
                PinItem::Session(r) => json!({
                    "type": "session",
                    "server": r.server.as_str(),
                    "sessionId": r.session_id,
                }),
                PinItem::Group(g) => json!({
                    "type": "group",
                    "id": g.id,
                    "name": g.name,
                    "color": g.color.name(),
                    "sessions": g.sessions.iter().map(|r| json!({
                        "server": r.server.as_str(),
                        "sessionId": r.session_id,
                    })).collect::<Vec<_>>(),
                }),
            })
            .collect();
        json!({
            "items": items,
            "collapsed": self.collapsed,
        })
    }

    pub fn from_json(v: &Value) -> Self {
        if !v.is_object() {
            return Self::default();
        }
        let items = v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| match entry["type"].as_str()? {
                "session" => Some(PinItem::Session(PinRef::new(
                    ServerKey::new(entry["server"].as_str()?),
                    entry["sessionId"].as_str()?,
                ))),
                "group" => {
                    let sessions: Vec<PinRef> = entry["sessions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|s| Some(PinRef::new(ServerKey::new(s["server"].as_str()?), s["sessionId"].as_str()?)))
                        .collect();
                    if sessions.is_empty() {
                        return None;
                    }
                    Some(PinItem::Group(PinGroup {
                        id: entry["id"].as_str()?.to_owned(),
                        name: entry["name"].as_str()?.to_owned(),
                        color: PinColor::parse(entry["color"].as_str())?,
                        sessions,
                    }))
                }
                _ => None,
            })
            .collect();
        let collapsed = v["collapsed"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, b)| Some((k.clone(), b.as_bool()?)))
            .collect();
        let mut doc = Self { items, collapsed };
        doc.prune_collapsed();
        doc
    }

    pub fn is_pinned(&self, r: &PinRef) -> bool {
        self.items.iter().any(|item| match item {
            PinItem::Session(s) => s == r,
            PinItem::Group(g) => g.sessions.contains(r),
        })
    }

    /// Every pinned session in the pins' order, a group's among them (`pins.ts` `pinnedRefs`).
    pub fn refs(&self) -> impl Iterator<Item = &PinRef> {
        self.items.iter().flat_map(|item| match item {
            PinItem::Session(r) => std::slice::from_ref(r),
            PinItem::Group(g) => g.sessions.as_slice(),
        })
    }

    pub fn groups(&self) -> impl Iterator<Item = &PinGroup> {
        self.items.iter().filter_map(|item| match item {
            PinItem::Group(g) => Some(g),
            PinItem::Session(_) => None,
        })
    }

    pub fn pin(&mut self, r: PinRef) -> bool {
        if self.is_pinned(&r) {
            return false;
        }
        self.items.push(PinItem::Session(r));
        true
    }

    pub fn unpin(&mut self, r: &PinRef) -> bool {
        if !self.is_pinned(r) {
            return false;
        }
        let mut next = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            match item {
                PinItem::Session(s) if &s == r => {}
                PinItem::Session(s) => next.push(PinItem::Session(s)),
                PinItem::Group(mut g) => {
                    g.sessions.retain(|s| s != r);
                    if !g.sessions.is_empty() {
                        next.push(PinItem::Group(g));
                    }
                }
            }
        }
        self.items = next;
        self.prune_collapsed();
        true
    }

    fn prune_collapsed(&mut self) {
        let ids: BTreeSet<String> = self.groups().map(|g| g.id.clone()).collect();
        self.collapsed.retain(|id, _| ids.contains(id));
    }
}

#[derive(Default)]
pub struct PinsState {
    pub doc: PinsDoc,
}

pub fn state(s: &App) -> &PinsState {
    s.kernel.slots.get(&PINS)
}

fn state_mut(s: &mut App) -> &mut PinsState {
    s.kernel.slots.get_mut(&PINS)
}

pub fn restore(s: &mut App) {
    let doc = crate::storage::json(GLOBAL, KEY).map(|v| PinsDoc::from_json(&v)).unwrap_or_default();
    state_mut(s).doc = doc;
}

fn save(s: &App) {
    if s.persists() {
        crate::storage::set_json(GLOBAL, KEY, &state(s).doc.to_json());
    }
}

pub fn update(s: &mut App, f: impl FnOnce(&mut PinsDoc) -> bool) {
    if f(&mut state_mut(s).doc) {
        save(s);
    }
}
