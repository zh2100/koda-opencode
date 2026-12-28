//! Only live starts establish historical terms. Never apply today's catalog to replayed steps.
use crate::{App, storage};
use opencode_kit::model::{Assistant, ModelRef};
use serde_json::{Value, json};
use session_view::node_navigation::usage::{Rule, custom_service};

pub(crate) static TERMS: opencode_kernel::Slot<Terms> = opencode_kernel::Slot::new();

#[derive(Default)]
pub(crate) enum Terms {
    #[default]
    Closed,
    Loading(String),
    Ready(String),
}

enum Event {
    Close,
    Open(String),
    Loaded(String),
}

fn step(terms: &mut Terms, event: Event) -> Option<String> {
    match event {
        Event::Close => *terms = Terms::Closed,
        Event::Open(ns) => {
            *terms = Terms::Loading(ns.clone());
            return Some(ns);
        }
        Event::Loaded(ns) => *terms = Terms::Ready(ns),
    }
    None
}

fn key(s: &App, sid: &str) -> String {
    let server = crate::servers::runtime::active(s);
    format!("koda.request-rules.v1:{}:{}:{sid}", server.as_str().len(), server.as_str())
}

// Non-boot namespaces must be explicitly hydrated. Keep only the open session on this path;
// StateStore merges individual live writes made while its older rows are being read.
pub(crate) fn poll(s: &mut App) -> bool {
    let state = s.kernel.slots.untracked(&TERMS);
    let event = if let Some(id) = s.active_session_id() {
        let ns = key(s, id);
        match state {
            Terms::Ready(old) if *old == ns => return false,
            _ if storage::is_loaded(&ns) => Event::Loaded(ns),
            Terms::Loading(old) if *old == ns => return false,
            _ => Event::Open(ns),
        }
    } else if matches!(state, Terms::Closed) {
        return false;
    } else {
        Event::Close
    };
    if let Some(ns) = step(s.kernel.slots.get_mut(&TERMS), event) {
        let wake = (*s.waker).clone();
        storage::load_state(
            vec![ns],
            Box::new(move || {
                if let Some(wake) = wake {
                    wake()
                }
            }),
        );
    }
    true
}

pub(crate) fn ready(s: &App, sid: &str) -> bool {
    matches!(s.kernel.slots.get(&TERMS), Terms::Ready(ns) if *ns == key(s, sid))
}

pub(crate) fn forget(s: &App, sid: &str) {
    let ns = key(s, sid);
    storage::with_storage(move |store| {
        store.state().clear(&ns);
        store.commit_soon();
    });
}

pub(crate) fn current(s: &App, model: &ModelRef, service: bool) -> Rule {
    let picker = &s.composer_ext.pickers;
    picker
        .request_rules
        .get(&model.key())
        .cloned()
        .unwrap_or_default()
        .for_model(model, service || picker.special_pricing.contains(&model.provider))
}

pub(crate) fn record(s: &App, ty: &str, d: &Value) {
    let Some(sid) = d["sessionID"].as_str().filter(|v| !v.is_empty()) else {
        return;
    };
    let ns = key(s, sid);
    let Some(mid) = d["assistantMessageID"].as_str().filter(|v| !v.is_empty()) else {
        return;
    };
    let mut prev = storage::json(&ns, mid).unwrap_or(Value::Null);
    if ty == "session.retry.scheduled" {
        prev["retry"] = json!(true);
    } else {
        let model = ModelRef::parse(&d["model"]);
        if model.id.is_empty() || model.provider.is_empty() {
            return;
        }
        let started = d["started"].as_i64();
        if prev["model"] == json!(model) && prev["started"] == json!(started) {
            return;
        }
        if prev["started"].as_i64().zip(started).is_some_and(|(a, b)| a > b) {
            return;
        }
        let rule = current(
            s,
            &model,
            custom_service(d)
                || custom_service(&d["model"])
                || custom_service(&d["agent"])
                || d["agent"]
                    .as_str()
                    .is_some_and(|id| s.composer_ext.pickers.special_agents.contains(id)),
        );
        prev = json!({"model":model,"started":started,"rule":rule,"retry":!prev.is_null()});
    }
    storage::set_json(&ns, mid, &prev);
}

pub(crate) fn historical(s: &App, sid: &str, a: &Assistant) -> Rule {
    let Some(row) = storage::json(&key(s, sid), &a.id) else {
        return Rule::default();
    };
    let mut rule = Rule::default();
    if let Some(m) = &a.model
        && row["model"] == json!(m)
        && row["started"].as_i64().is_none_or(|t| t == a.created)
    {
        rule = serde_json::from_value(row["rule"].clone()).unwrap_or_default();
    }
    rule.ambiguous = row["retry"] == true;
    rule
}
