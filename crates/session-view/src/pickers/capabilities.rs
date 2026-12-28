use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The server's `capabilities.input` (a list, or Desktop's `{ text: true, … }`) in Desktop's
/// order (`details.tsx:13`).
pub(super) fn inputs(m: &Value) -> Vec<String> {
    let input = &m["capabilities"]["input"];
    let has = |kind: &str| {
        input.as_array().map_or_else(
            || input[kind].as_bool().unwrap_or(false),
            |list| list.iter().any(|v| v == kind),
        )
    };
    ["text", "image", "pdf", "audio", "video"]
        .into_iter()
        .filter(|k| has(k))
        .map(str::to_owned)
        .collect()
}

pub(super) fn outputs(m: &Value) -> Vec<String> {
    let output = &m["capabilities"]["output"];
    let has = |kind: &str| {
        output.as_array().map_or_else(
            || output[kind].as_bool().unwrap_or(false),
            |list| list.iter().any(|v| v == kind),
        )
    };
    ["text", "image", "audio", "video", "pdf"]
        .into_iter()
        .filter(|k| has(k))
        .map(str::to_owned)
        .collect()
}

/// OpenCode's models that cost nothing (Desktop's `isFreeModel`): the untiered cost's input is 0.
pub(super) fn is_free(m: &Value) -> bool {
    m["providerID"] == "opencode"
        && m["cost"]
            .as_array()
            .and_then(|c| c.iter().find(|c| c.get("tier").is_none()).or(c.first()))
            .is_none_or(|c| c["input"].as_f64() == Some(0.0))
}

/// Desktop's default model list (`models.tsx:128-140` `visible`): each provider's newest model
/// in a family released in the last six months, OpenCode's free models, and models with no
/// release date. A search finds the rest. `time.released` 0 is no date
/// (`global-sync/utils.ts:122`), so a configured model the server knows no date for stays listed.
pub(super) fn shown_models(models: &[&Value], now_ms: i64) -> HashSet<String> {
    const SIX_MONTHS: f64 = 6.0 * 30.436875 * 24.0 * 3600.0 * 1000.0;
    let key = |m: &Value| {
        format!(
            "{}:{}",
            m["providerID"].as_str().unwrap_or(""),
            m["id"].as_str().unwrap_or("")
        )
    };
    let free = |m: &Value| is_free(m);
    let mut out = HashSet::new();
    let mut newest: HashMap<String, (i64, String)> = HashMap::new();
    for m in models {
        let Some(released) = m["time"]["released"].as_f64().filter(|r| *r != 0.0) else {
            out.insert(key(m));
            continue;
        };
        if free(m) {
            out.insert(key(m));
        }
        if (now_ms as f64 - released).abs() >= SIX_MONTHS {
            continue;
        }
        let family = format!(
            "{}/{}/{}",
            m["providerID"].as_str().unwrap_or(""),
            m["family"].as_str().unwrap_or(""),
            free(m)
        );
        // A tie keeps the first listed.
        if newest
            .get(&family)
            .is_none_or(|(t, _)| released as i64 > *t)
        {
            newest.insert(family, (released as i64, key(m)));
        }
    }
    out.extend(newest.into_values().map(|(_, k)| k));
    out
}
