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

// Koda's GPT tiers, matching sidecar/reasoning.js. Provider aliases can name
// a different upstream model, including Koda 1's escaped custom:<vendor>:id.
fn upstream(model: &Value) -> String {
    let raw = model["modelID"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or(model["id"].as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let id = raw.strip_prefix("custom:").and_then(|s| s.split_once(':')).map_or(raw.as_str(), |(_, id)| id);
    let name = id.rsplit('/').next().unwrap_or(id);
    let name = name.rsplit_once("%2f").map_or(name, |(_, suffix)| suffix);
    name.split_once(':').map_or(name, |(name, _)| name).to_owned()
}

fn variant_effort(variant: &Value) -> Option<&str> {
    let settings = &variant["settings"];
    [&variant["body"], &settings["extraBody"]].into_iter()
        .find_map(|body| body["reasoning_effort"].as_str().or(body["reasoning"]["effort"].as_str()))
        .or(settings["reasoning_effort"].as_str())
        .or(settings["reasoningEffort"].as_str())
        .or(settings["reasoning"]["effort"].as_str())
}

const ULTRA_IDS: [&str; 3] = ["ultra", "native-ultra", "koda-ultra"];

impl Pickers {
    // packages/app/src/components/prompt-input-v2.tsx: keep the server's IDs
    // for selection, matching and sending, including legacy `ultra` = xhigh.
    pub(super) fn catalog_efforts(&mut self, key: &str, model: &Value) -> Vec<String> {
        let name = upstream(model);
        let luna = matches!(name.as_str(), "gpt-6-luna" | "gpt-6-luna-fast");
        let gpt = model["type"].as_str().is_none_or(|t| t == "chat") && name.strip_prefix("gpt-")
            .and_then(|s| s.split(['.', '-']).next())
            .and_then(|major| major.parse::<u32>().ok())
            .is_some_and(|major| major >= 6);
        let mut ids: Vec<String> = Vec::new();
        for variant in model["variants"].as_array().into_iter().flatten() {
            let Some(id) = variant["id"].as_str().or(variant.as_str()) else { continue };
            // Only the live host may append the managed choice, in the menu
            // that also explains its cost. Never cache it as a named preset.
            if id == "koda-ultra" {
                continue;
            }
            if id.is_empty() || id == "default" || ids.iter().any(|v| v == id) {
                continue;
            }
            if ULTRA_IDS.contains(&id) {
                let effort = variant_effort(variant);
                if id == "ultra" && effort == Some("xhigh") {
                    self.legacy_xhigh.insert(key.to_owned());
                } else if id == "ultra" || id == "native-ultra" || luna || (gpt && effort.is_some_and(|v| ULTRA_IDS.contains(&v))) {
                    // Even when reusing an old service, never offer its invalid
                    // generated Ultra tier. A valid same-name preset survives.
                    continue;
                }
            }
            ids.push(id.to_owned());
        }
        // Prefer the canonical spelling when both exist. The old service may
        // have only the alias; it must still receive the ID it actually lists.
        if self.legacy_xhigh.contains(key) {
            if gpt && !luna && ids.iter().any(|id| id == "xhigh") {
                self.legacy_xhigh.remove(key);
                ids.retain(|id| id != "ultra");
            } else {
                ids.retain(|id| id != "xhigh");
            }
        }
        if gpt && !luna {
            self.ultra_compat.insert(key.to_owned(), name);
        } else if !self.legacy_xhigh.contains(key) && ids.iter().any(|id| id == "ultra") {
            ids.retain(|id| id != "native-ultra");
        }
        ids
    }

    pub fn effort_label(&self, key: &str, variant: &str) -> String {
        let provider = key.split_once(':').map_or(key, |(provider, _)| provider);
        if ULTRA_IDS.contains(&variant) {
            if variant == "ultra" && self.legacy_xhigh.contains(key) {
                return variant_label(provider, "xhigh");
            }
            if self.ultra_compat.contains_key(key) {
                if let Some(model) = self.models.iter().find(|m| m.key == key)
                    && !model.variants.iter().any(|id| id == variant)
                {
                    return if self.available_effort(model, variant).is_empty() {
                        opencode_i18n::t!("common.default").to_owned()
                    } else {
                        variant_label(provider, "xhigh")
                    };
                }
                return format!("{variant} ({provider})");
            }
        }
        variant_label(provider, variant)
    }

    /// Keep the upstream family when the local model ID is an alias.
    pub fn cached_effort_model_id(&self, model: &Model) -> Option<&str> {
        self.ultra_compat.get(&model.key).map(String::as_str).filter(|id| *id != model.id)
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

    pub(super) fn available_effort(&self, model: &Model, id: &str) -> String {
        if model.variants.iter().any(|v| v == id) && !ULTRA_IDS.contains(&id) {
            return id.to_owned();
        }
        // Archived Ultra selections may still exist in stored drafts or
        // sessions. Migrate them only to the provider-supported xhigh tier;
        // never send an Ultra alias back to a provider.
        if ULTRA_IDS.contains(&id) {
            return model.variants.iter().any(|v| v == "xhigh").then(|| "xhigh".to_owned()).unwrap_or_default();
        }
        let legacy = self.legacy_xhigh.contains(&model.key);
        // packages/app/src/providers/models/variant.ts validates against the
        // target catalog. Koda additionally migrates retired GPT IDs here for
        // both chosen and inherited selections, without writing preferences.
        let id = match id {
            "xhigh" if legacy && !model.variants.iter().any(|v| v == "xhigh") => "",
            _ if ULTRA_IDS.contains(&id) && self.ultra_compat.contains_key(&model.key) => {
                if legacy { "ultra" } else { "xhigh" }
            }
            "native-ultra" if !legacy => "ultra",
            _ => id,
        };
        model.variants.iter().find(|v| v.as_str() == id).cloned().unwrap_or_default()
    }

    /// Validate explicit choices too (packages/app/src/providers/models/variant.ts
    /// `resolveModelVariant`), once the server has listed this particular model.
    pub(super) fn resolve_effort(&self, model: &mut ModelRef) {
        // A stored Ultra selection is historical data after the feature archive.
        // Normalize it before any catalog lookup so a stale or partial catalog
        // can never put an Ultra selector back on the wire.
        if ULTRA_IDS.contains(&model.variant.as_str()) {
            model.variant = self
                .models
                .iter()
                .find(|m| m.id == model.id && m.provider == model.provider)
                .filter(|m| m.variants.iter().any(|v| v == "xhigh"))
                .map(|_| "xhigh".to_owned())
                .unwrap_or_default();
        }
        if !model.variant.is_empty()
            && let Some(m) = self.models.iter().find(|m| m.id == model.id && m.provider == model.provider)
        {
            model.variant = self.available_effort(m, &model.variant);
        }
    }

    /// The desktop sends the resolved ID, so the plugin cannot distinguish a
    /// migrated choice from a user's explicit custom `xhigh`. Validate only
    /// migrations here, leaving the original presets usable as configured.
    pub fn effort_conflicts(&self, requested: &ModelRef, live: &Value) -> bool {
        let key = requested.key();
        if !self.ultra_compat.contains_key(&key) { return false; }
        let mut resolved = requested.clone();
        self.resolve_effort(&mut resolved);
        if resolved.variant == requested.variant || resolved.variant.is_empty() { return false; }
        let variant = live["variants"].as_array().into_iter().flatten()
            .find(|v| v["id"] == resolved.variant);
        let Some(v) = variant else { return true };
        let pkg = live["package"].as_str().unwrap_or_default();
        let chat = pkg.ends_with("/openai-compatible") || pkg.ends_with("/chat");
        let responses = pkg.ends_with("/responses") || pkg.ends_with("-responses") || pkg.ends_with("/openai");
        let settings = &v["settings"];
        let base = &live["settings"];
        let bodies = [&v["body"], &live["body"], &settings["extraBody"], &base["extraBody"]];
        let raw_chat = bodies.iter().find_map(|b| b["reasoning_effort"].as_str());
        let raw_responses = bodies.iter().find_map(|b| b["reasoning"]["effort"].as_str());
        let flat = settings["reasoning_effort"].as_str().or(base["reasoning_effort"].as_str());
        let nested = settings["reasoning"]["effort"].as_str().or(base["reasoning"]["effort"].as_str());
        let effort = settings["reasoningEffort"].as_str().or(base["reasoningEffort"].as_str());
        variant_effort(v) != Some("xhigh")
            || (chat && (nested.is_some() || raw_responses.is_some()))
            || (responses && (flat.is_some() || raw_chat.is_some()))
            || [raw_chat, raw_responses, flat, nested, effort].into_iter().flatten().any(|v| v != "xhigh")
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
        self.available_effort(m, self.preferred_effort(agent, key, draft))
    }

    /// The requested ID before catalog validation, including a saved choice while
    /// the model list is still loading. A missing ID can mean different things on
    /// an old service and in the launch cache.
    pub(super) fn preferred_effort(&self, agent: &str, key: &str, draft: bool) -> &str {
        let base = self.standard_key(key);
        let configured = self.configured_effort(agent, key, &base, draft);
        // A draft passes over a sibling speed's saved effort when one is configured
        // (`composer/selection.ts` `siblingFallback`).
        let saved = self.saved_effort(key, &base, !draft || configured.is_none());
        saved.or(configured).unwrap_or_default()
    }

    pub(super) fn needs_effort_catalog(&self, model: &ModelRef) -> bool {
        ULTRA_IDS.contains(&model.variant.as_str()) || (model.variant == "xhigh" && self.legacy_xhigh.contains(&model.key()))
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
