//! Which effort ("variant") a model runs with when nobody chose one. Desktop reference:
//! `providers/models/variant.ts` (`resolveModelVariant`, `getConfiguredAgentVariant`),
//! `providers/models/models.tsx` (`getVariant`), and the two places that ask them: a new
//! session's draft (`composer/selection.ts` `variant`) and an open session
//! (`providers/models/selection.tsx` `variant`).
//!
//! The two ask differently since opencode#66107, which changed the draft's alone. In a draft a
//! model's speeds take the effort its agent or the config names for the model, and an effort
//! saved under another of its speeds is passed over when one is named. An open session asks by
//! the model itself and reads every speed's saved effort.

use opencode_kit::model::ModelRef;
use serde_json::Value;

use super::{Model, Pickers, variant_label};

/// What a selection says about its model's effort (`variant.ts` `VariantSelection`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effort {
    /// One was chosen, or the server names it: the model's `variant`, "" for Default.
    #[default]
    Chosen,
    /// None was chosen: the model runs with the effort saved for it, else the one its agent
    /// or the config names. The selection's `variant` is what that came to when it was kept;
    /// [`super::PickerHost::selection`] reads it again.
    Inherited,
}

impl Pickers {
    // packages/app/src/components/prompt-input-v2.tsx: keep the server's IDs
    // for selection, matching and sending, including legacy `ultra` = xhigh.
    pub(super) fn catalog_efforts(&mut self, key: &str, model: &Value) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for variant in model["variants"].as_array().into_iter().flatten() {
            let Some(id) = variant["id"].as_str().or(variant.as_str()) else { continue };
            if id.is_empty() || id == "default" || ids.iter().any(|v| v == id) {
                continue;
            }
            if id == "ultra" {
                let effort = variant["body"]["reasoning_effort"].as_str()
                    .or(variant["body"]["reasoning"]["effort"].as_str())
                    .or(variant["settings"]["reasoningEffort"].as_str())
                    .or(variant["settings"]["reasoning"]["effort"].as_str());
                if effort == Some("xhigh") {
                    self.legacy_xhigh.insert(key.to_owned());
                }
            }
            ids.push(id.to_owned());
        }
        let legacy = self.legacy_xhigh.contains(key);
        if legacy {
            ids.retain(|id| id != "xhigh");
        } else if ids.iter().any(|id| id == "ultra") {
            ids.retain(|id| id != "native-ultra");
        }
        // A later config overlay or a cached catalog can still include a native
        // Ultra for Luna. Keep the legacy alias for xhigh distinct from it.
        let id = model["modelID"].as_str().or(model["id"].as_str()).unwrap_or_default();
        let name = id.rsplit('/').next().unwrap_or(id).split(':').next().unwrap_or(id);
        if name.eq_ignore_ascii_case("gpt-6-luna") || name.eq_ignore_ascii_case("gpt-6-luna-fast") {
            ids.retain(|id| id != "native-ultra" && (legacy || id != "ultra"));
        }
        ids
    }

    pub fn effort_label(&self, key: &str, variant: &str) -> String {
        let provider = key.split_once(':').map_or(key, |(provider, _)| provider);
        if variant == "ultra" && self.legacy_xhigh.contains(key) {
            return variant_label(provider, "xhigh");
        }
        variant_label(provider, variant)
    }

    /// Cache only the disambiguating value. Other variant settings and headers
    /// may be sensitive and are never needed to paint the launch catalog.
    pub fn cached_efforts(&self, model: &Model) -> Vec<Value> {
        model.variants.iter().map(|id| {
            if id == "ultra" && self.legacy_xhigh.contains(&model.key) {
                serde_json::json!({ "id": id, "settings": { "reasoningEffort": "xhigh" } })
            } else {
                serde_json::json!({ "id": id })
            }
        }).collect()
    }

    fn available_effort(&self, model: &Model, id: &str) -> String {
        let legacy = self.legacy_xhigh.contains(&model.key);
        let id = match id {
            "xhigh" if legacy => "ultra",
            "native-ultra" if !legacy && !model.variants.iter().any(|v| v == id) => "ultra",
            _ => id,
        };
        model.variants.iter().find(|v| v.as_str() == id).cloned().unwrap_or_default()
    }

    /// Validate explicit choices too (packages/app/src/providers/models/variant.ts
    /// `resolveModelVariant`), once the server has listed this particular model.
    pub(super) fn resolve_effort(&self, model: &mut ModelRef) {
        if !model.variant.is_empty()
            && let Some(m) = self.models.iter().find(|m| m.id == model.id && m.provider == model.provider)
        {
            model.variant = self.available_effort(m, &model.variant);
        }
    }

    /// The effort the agent `agent` names for the model `key`, else the config's (`variant.ts`
    /// `getConfiguredAgentVariant`, asked of the agent and then of the config): only where
    /// that one names the model too. In a `draft` the model's speeds take what is named for
    /// the model (opencode#66107).
    fn configured_effort(&self, agent: &str, key: &str, base: &str, draft: bool) -> Option<&str> {
        let names =
            |m: &&ModelRef| !m.variant.is_empty() && (m.key() == key || (draft && m.key() == base));
        [self.agent_models.get(agent), self.configured.as_ref()]
            .into_iter()
            .flatten()
            .find(names)
            .map(|m| m.variant.as_str())
    }

    /// The effort the model `key` runs with under `agent` when none was chosen, "" for its
    /// default (`variant.ts` `resolveModelVariant` for an inherited selection): the saved one
    /// before the configured one, and only an effort the model has.
    pub(crate) fn inherited_effort(&self, agent: &str, key: &str, draft: bool) -> String {
        let Some(m) = self
            .models
            .iter()
            .find(|m| m.key == key)
            .filter(|m| !m.variants.is_empty())
        else {
            return String::new();
        };
        let base = m
            .speed
            .as_ref()
            .map_or_else(|| key.to_owned(), |s| format!("{}:{}", m.provider, s.base));
        let configured = self.configured_effort(agent, key, &base, draft);
        // A draft passes over a sibling speed's saved effort when one is configured
        // (`composer/selection.ts` `siblingFallback`).
        let saved = self.saved_effort(key, &base, !draft || configured.is_none());
        self.available_effort(m, saved.or(configured).unwrap_or_default())
    }

    /// The effort saved for the model `key`, whose standard model is `base` (`models.tsx`
    /// `getVariant`): a model's speeds share its effort, saved under the standard model.
    /// Preferences saved before they did may name one of its speeds instead (opencode#65982):
    /// the model itself is read after the standard one, and with `siblings` its other speeds
    /// after that, in the catalog's order.
    fn saved_effort(&self, key: &str, base: &str, siblings: bool) -> Option<&str> {
        let saved = self.prefs.variant(base).or_else(|| self.prefs.variant(key));
        if saved.is_some() || !siblings {
            return saved;
        }
        self.models
            .iter()
            .filter(|m| {
                m.speed
                    .as_ref()
                    .is_some_and(|s| format!("{}:{}", m.provider, s.base) == base)
            })
            .find_map(|m| self.prefs.variant(&m.key))
    }
}
