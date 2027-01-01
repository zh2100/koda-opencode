//! The composer's agent, model and effort. Desktop reference: `DialogSelectModel`
//! (`providers/models/select-dialog.tsx`, [`dialog`]), ComposerEditorSelect and
//! `providers/models/selection.tsx`, with its model search in
//! `providers/models/search.ts` ([`search`]). A session runs with what the
//! server last said (`session.agent`, `session.model`); a pick is remembered per session and
//! rides on its next prompt, which switches the session first (`Server::send`). Once the server
//! says it runs with the pick, the memory goes, as Desktop's `reconcile` does.
//!
//! The state is [`Pickers`]; a host implements [`PickerHost`] for the session it shows, mounts
//! [`view::layer`] over its window and calls [`hover::poll`] each frame.

mod capabilities;
use capabilities::{inputs, is_free, outputs, shown_models};

pub mod choices;
pub mod dialog;
pub mod drawer;
pub mod effort;
pub mod flyout;
pub mod go_meter;
mod host;
pub mod hover;
pub mod manage;
pub use opencode_ui::provider_mark as mark;
pub mod menu;
pub mod prefs;
pub mod speed;
pub use opencode_search::model_search as search;
pub mod view;
pub mod workspace;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub use opencode_kit::model::{AttachmentInput, Model};
use opencode_kit::model::{ModelRef, capitalize};
use rune::TextEdit;
use serde_json::Value;

use crate::popover::Highlight;

pub use choices::{Choice, DRAFT};
pub use effort::Effort;
pub use flyout::EffortFlyout;
pub use go_meter::{GoMeterStatus, GoRow, GoUsage, GoWindow, GoWindowKind};
pub use host::PickerHost;
pub use hover::ModelHover;
pub use prefs::ModelPrefs;
pub use workspace::{CONSOLE_INTEGRATION, WorkspaceAccount, WorkspaceHeaderInfo, WorkspaceRole};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Agent,
    Model,
    Effort,
    Speed,
    Project,
}

pub const ADD_PROJECT_KEY: &str = "+add";

/// The model list's buttons beside its search (`select-dialog.tsx:1010-1034`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelAction {
    /// `+`: Connect an integration.
    Connect,
    /// The sliders: Manage models.
    Manage,
}

impl ModelAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Connect => opencode_i18n::t!("command.provider.connect"),
            Self::Manage => opencode_i18n::t!("dialog.model.manage"),
        }
    }
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Model => "model",
            Self::Effort => "effort",
            Self::Speed => "speed",
            Self::Project => "project",
        }
    }

    /// Its trigger's and menu's name: Choose model, Choose agent, Choose model variant, Choose model speed.
    pub fn choose_label(self) -> &'static str {
        match self {
            Self::Agent => opencode_i18n::t!("ui.promptInput.chooseAgent"),
            Self::Model => opencode_i18n::t!("ui.promptInput.chooseModel"),
            Self::Effort => opencode_i18n::t!("ui.promptInput.chooseVariant"),
            Self::Speed => opencode_i18n::t!("ui.promptInput.chooseSpeed"),
            Self::Project => opencode_i18n::t!("session.new.project.trigger.tooltip"),
        }
    }
}

/// Normalizes a model variant (`""` and `"default"` both mean no variant chosen).
pub fn normalized_variant(variant: &str) -> &str {
    if variant == "default" { "" } else { variant }
}

enum AgentLabel {
    Trigger,
    Menu,
}

/// Keep the agent ID as the selection key, as in packages/desktop/crates/opencode-pickers/src/{host,view}.rs.
/// Koda uses shorter Chinese names on the composer button than in the menu.
fn agent_label(agent: &str, placement: AgentLabel) -> String {
    let (short, full) = match (opencode_i18n::locale().id(), agent) {
        ("zh", "build") => ("执行", "执行模式"),
        ("zh", "plan") => ("规划", "规划模式"),
        ("zht", "build") => ("執行", "執行模式"),
        ("zht", "plan") => ("規劃", "規劃模式"),
        _ => return capitalize(agent),
    };
    match placement {
        AgentLabel::Trigger => short.to_owned(),
        AgentLabel::Menu => full.to_owned(),
    }
}

/// Koda's effort names (packages/app/src/context/model-variant.ts). A custom
/// provider's ID says nothing about the reasoning tiers of its models.
pub fn variant_label(provider: &str, variant: &str) -> String {
    let locale = opencode_i18n::locale().id();
    let traditional = locale == "zht";
    let chinese = traditional || locale == "zh";
    match variant {
        "none" if chinese => if traditional { "關閉" } else { "关闭" },
        "minimal" if chinese => "最低",
        "low" if chinese => if traditional { "輕度" } else { "轻度" },
        "medium" if chinese => "中",
        "high" if chinese => "高",
        "xhigh" if chinese => if traditional { "極高" } else { "极高" },
        "low" if provider == "openai" => "Light",
        "xhigh" => "Extra High",
        "max" => "Max",
        "ultra" | "native-ultra" | "koda-ultra" => "Extra High",
        _ => return capitalize(variant),
    }
    .to_owned()
}

/// Whether two model refs name the same provider, model id, and effort variant
/// (`packages/core/src/session/session.ts` `switchModel`: `variant ?? "default"`).
pub fn same_model(a: &ModelRef, b: &ModelRef) -> bool {
    a.id == b.id
        && a.provider == b.provider
        && normalized_variant(&a.variant) == normalized_variant(&b.variant)
}

/// An agent and its model. `effort` says whether the model's `variant` was chosen or is the one
/// the model inherits.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub model: ModelRef,
    pub agent: String,
    pub effort: Effort,
}

/// Picks by session ("draft" for a new one), each installed as its own edit: picking again
/// starts a new one even when it revisits the same model and effort, so a send can release the
/// edit it carried and leave a later pick, or the same pick again, alone.
#[derive(Default)]
pub struct Selections(HashMap<String, Arc<Selection>>);

impl Selections {
    pub fn insert(&mut self, scope: String, pick: Selection) {
        self.0.insert(scope, Arc::new(pick));
    }

    pub fn get(&self, scope: &str) -> Option<&Selection> {
        self.0.get(scope).map(Arc::as_ref)
    }

    pub fn remove(&mut self, scope: &str) {
        self.0.remove(scope);
    }

    /// The edit a prompt carries, for its admission to release: only when the prompt names the
    /// agent or model this session's pick holds. A pick that chose no effort holds its model at
    /// whichever effort the prompt went out with.
    pub fn submitted(
        &self,
        scope: &str,
        agent: Option<&str>,
        model: Option<&ModelRef>,
    ) -> Option<Arc<Selection>> {
        let pick = self.0.get(scope)?;
        let holds = |m: &ModelRef| {
            m.id == pick.model.id
                && m.provider == pick.model.provider
                && (pick.effort == Effort::Inherited
                    || normalized_variant(&m.variant) == normalized_variant(&pick.model.variant))
        };
        ((agent.is_some() || model.is_some())
            && agent.is_none_or(|a| a == pick.agent)
            && model.is_none_or(holds))
        .then(|| Arc::clone(pick))
    }

    /// The edit `edit` is still the one held: the server runs with it, so it goes and the
    /// session follows changes made elsewhere. A later pick stays, even one that chose the same
    /// model again.
    pub fn admitted(&mut self, scope: &str, edit: &Arc<Selection>) -> bool {
        if !self
            .0
            .get(scope)
            .is_some_and(|held| Arc::ptr_eq(held, edit))
        {
            return false;
        }
        self.0.remove(scope);
        true
    }
}

#[derive(Clone, Default)]
pub struct Item {
    pub key: String,
    pub label: String,
    /// The group's identity, which keeps its rows under one header: a provider's id, or
    /// Favorites and Recent.
    pub group: String,
    /// What the header says where that differs from the identity: a provider's name.
    pub heading: String,
    /// Faint after the label: a model's provider in Favorites and Recent.
    pub note: String,
    pub free: bool,
    pub latest: bool,
    /// Whether this row's section heads or follows inside the Console OpenCode group (`opencode#66848`).
    pub workspace: Option<WorkspaceRole>,
}

impl Item {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Item {
        Item {
            key: key.into(),
            label: label.into(),
            ..Item::default()
        }
    }
}

pub const FAVORITES: &str = "Favorites";
pub const RECENT: &str = "Recent";
pub const FREE: &str = "Free";

#[derive(Default)]
pub struct Pickers {
    pub models: Vec<Model>,
    /// Provider/model keys whose wire ID `ultra` actually selects `xhigh`.
    legacy_xhigh: HashSet<String>,
    /// Upstream GPT names for which retired Koda Ultra IDs fall back to Extra High.
    ultra_compat: HashMap<String, String>,
    /// Explicit choices made in the effort menu, keyed by draft/session. A
    /// server model ref alone cannot establish how the person chose it.
    ultra_choices: HashMap<String, String>,
    /// Provider names by id from the server's `/api/provider` (`console-openai-test` is
    /// "Anomaly / RITB"): what a model's group header says, and what a search matches.
    pub providers: HashMap<String, String>,
    /// `/api/provider`'s ids in its order: the connected providers (`global-sync/utils.ts`
    /// `normalizeProviderList`).
    pub provider_order: Vec<String>,
    /// Each provider's `integrationID` from `/api/provider`, used to group Console workspace
    /// providers together (`providers/catalog/console.ts` `consoleProviderGroup`).
    pub provider_integrations: HashMap<String, String>,
    /// Open popover menu from the model picker's OpenCode header (Account switcher or Go usage).
    pub header_menu: workspace::HeaderMenu,
    /// The `model` the config names (`/api/config`, `configured.ts`).
    pub configured: Option<ModelRef>,
    /// Context windows in tokens by `provider:id`, from the fixture or the server's `/api/model`.
    pub limits: HashMap<String, u64>,
    pub request_rules: HashMap<String, crate::node_navigation::usage::Rule>,
    pub special_pricing: std::collections::HashSet<String>,
    pub special_agents: std::collections::HashSet<String>,
    /// Input token prices per 1M tokens by `provider:id` (`model.cost.input`, `usage/limits.ts`, `opencode#66845`).
    pub input_costs: HashMap<String, f64>,
    /// The `provider:id` of models whose tokens cost money (any `cost` tier above 0).
    pub paid: HashSet<String>,
    pub agents: Vec<String>,
    /// Each agent's configured model (`/api/agent`'s `model`), which it switches to when picked.
    pub agent_models: HashMap<String, ModelRef>,
    /// Explicit state machine for the open overlay (`Closed | Model | Menu`).
    pub menu: menu::State,
    pub search: TextEdit,
    pub(crate) active: Highlight,
    /// Picks by session id ("draft" for a new session), until the server runs with them.
    pub selections: Selections,
    /// Last model this client asked the server to switch each session to, until a matching
    /// `session.model.selected` echoes it (`packages/app/src/composer/submit.ts` `switched`).
    pub(crate) last_switched: HashMap<String, ModelRef>,
    /// The model each agent last had, by session ("draft" for a new one) then agent, so
    /// switching back to an agent brings its model back ([`choices`]).
    pub(crate) choices: HashMap<String, HashMap<String, Choice>>,

    /// Efforts chosen with ← → on a model's row in the open list, which picking it applies
    /// (Desktop's staged variant). Opening the list clears them.
    pub(crate) staged: HashMap<String, String>,
    /// The lit model's efforts beside its row: when they open on hover, and which option the
    /// pointer lights in them.
    pub hover: hover::Hover,
    pub prefs: ModelPrefs,
    /// Manage models, while it's open.
    pub manage: Option<manage::Manage>,
    manage_scratch: TextEdit,
    /// Whether the pointer is currently over the composer box (used to reveal the default effort
    /// chip without lighting on prompt keyboard focus, `editor.css:87`).
    pub composer_hovered: bool,
}

fn wall_ms() -> i64 {
    // session-view does not depend on opencode-platform; rune::time::SystemTime is wasm32-safe for model release age checks.
    #[allow(clippy::disallowed_methods)]
    rune::time::SystemTime::now()
        .duration_since(rune::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Pickers {
    /// Swaps every server-scoped catalog field (models, providers, integrations, limits, pricing,
    /// config, and agents) between two server halves without copying.
    pub fn swap_server_catalog(&mut self, other: &mut Self) {
        use std::mem::swap;
        swap(&mut self.models, &mut other.models);
        swap(&mut self.legacy_xhigh, &mut other.legacy_xhigh);
        swap(&mut self.ultra_compat, &mut other.ultra_compat);
        swap(&mut self.providers, &mut other.providers);
        swap(&mut self.provider_order, &mut other.provider_order);
        swap(
            &mut self.provider_integrations,
            &mut other.provider_integrations,
        );
        swap(&mut self.configured, &mut other.configured);
        swap(&mut self.limits, &mut other.limits);
        swap(&mut self.request_rules, &mut other.request_rules);
        swap(&mut self.special_pricing, &mut other.special_pricing);
        swap(&mut self.special_agents, &mut other.special_agents);
        swap(&mut self.input_costs, &mut other.input_costs);
        swap(&mut self.paid, &mut other.paid);
        swap(&mut self.agents, &mut other.agents);
        swap(&mut self.agent_models, &mut other.agent_models);
    }

    /// Records that this client sent `switchModel` for `session` to `model`
    /// (`packages/app/src/composer/submit.ts` `switched`).
    pub fn note_switched(&mut self, session: &str, model: ModelRef) {
        self.last_switched.insert(session.to_owned(), model);
    }

    /// Clears `last_switched` for `session` once the server echoes that same model.
    pub fn confirm_switched(&mut self, session: &str, model: &ModelRef) {
        if self
            .last_switched
            .get(session)
            .is_some_and(|last| same_model(last, model))
        {
            self.last_switched.remove(session);
        }
    }

    /// Resolves `pick` with its model's inherited effort when none was explicitly chosen.
    pub fn resolve_selection(&self, mut pick: Selection, draft: bool) -> Selection {
        if pick.effort == Effort::Inherited {
            pick.model.variant = self.inherited_effort(&pick.agent, &pick.model.key(), draft);
        } else {
            self.resolve_effort(&mut pick.model);
        }
        pick
    }

    /// A session need not name its agent, so a pick and the server's confirmation compare
    /// through the same default (`packages/app/src/providers/models/selection.tsx:425-430`,
    /// `packages/app/src/providers/models/agent.ts:5-7`). The server puts the configured
    /// `default_agent` first in `/api/agent` (`packages/core/src/agent.ts:53-70`), falling back
    /// to `build` and then the first selectable primary agent; when the agent picker is hidden,
    /// `build` is preferred when available.
    pub fn effective_agent<'a>(&'a self, agent: &'a str, show_agent: bool) -> &'a str {
        if !agent.is_empty() {
            return agent;
        }
        if !show_agent && self.agents.iter().any(|a| a == "build") {
            return "build";
        }
        self.agents.first().map_or("build", String::as_str)
    }

    pub(crate) fn manage_search_mut(&mut self) -> &mut TextEdit {
        match &mut self.manage {
            Some(m) => &mut m.search,
            None => &mut self.manage_scratch,
        }
    }

    /// Which picker overlay is currently open (`None` when `State::Closed`).
    pub fn open(&self) -> Option<Kind> {
        self.menu.kind()
    }

    pub fn load(&mut self, fixture: &Value) {
        self.legacy_xhigh.clear();
        self.ultra_compat.clear();
        self.models = fixture["models"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| {
                let s = |key: &str| v[key].as_str().unwrap_or("").to_owned();
                let (provider, id) = (s("provider"), s("id"));
                let key = format!("{provider}:{id}");
                let variants = self.catalog_efforts(&key, v);
                Model {
                    key,
                    id,
                    provider,
                    api_url: s("apiURL"),
                    group: s("group"),
                    name: s("name"),
                    variants,
                    hidden: false,
                    free: false,
                    latest: false,
                    inputs: inputs(v),
                    outputs: outputs(v),
                    tools: v["capabilities"]["tools"].as_bool().unwrap_or(false),
                    speed: speed::parse(&v["speed"]),
                }
            })
            .collect();
        speed::settle(&mut self.models);
        self.load_limits(&fixture["models"]);
        // A fixture may name its providers too, as the server's `/api/provider` does.
        self.load_providers(&fixture["providers"]);
        self.agents = fixture["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }

    /// The server's `/api/provider`: the name a model's group header says, where `/api/model`
    /// only names the provider by id. A provider the list leaves out, or names as its id, keeps
    /// its id; the groups stay keyed by the id. A list that names nothing leaves
    /// the headers as they are, and a fixture may give one too.
    pub fn load_providers(&mut self, providers: &Value) {
        self.special_pricing = providers.as_array().into_iter().flatten()
            .filter(|p| crate::node_navigation::usage::custom_service(p))
            .filter_map(|p| p["id"].as_str().map(str::to_owned)).collect();
        self.provider_order = providers
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["id"].as_str())
            .map(str::to_owned)
            .collect();
        self.providers = providers
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let (id, name) = (p["id"].as_str()?, p["name"].as_str()?);
                (!name.is_empty() && name != id).then(|| (id.to_owned(), name.to_owned()))
            })
            .collect();
        self.provider_integrations = providers
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let (id, integration) = (p["id"].as_str()?, p["integrationID"].as_str()?);
                (!integration.is_empty()).then(|| (id.to_owned(), integration.to_owned()))
            })
            .collect();
        if self.providers.is_empty() {
            return;
        }
        // The provider list may land after the models do.
        for m in &mut self.models {
            m.group = self
                .providers
                .get(&m.provider)
                .cloned()
                .unwrap_or_else(|| m.provider.clone());
        }
    }

    /// The OpenCode integration's provider ids, by id over every provider so a search that hides
    /// `"opencode"` still keeps them together (`packages/app/src/providers/models/picker-sections.ts`).
    pub(crate) fn console_provider_ids(&self) -> HashSet<String> {
        workspace::console_provider_group(self)
            .map(|g| g.provider_ids)
            .unwrap_or_default()
    }

    /// The server's `/api/model` and `/api/agent` lists: variants are `{ id }` objects there.
    /// Deprecated models are left out, as Desktop leaves them out of its catalog.
    pub fn load_live(&mut self, models: &Value, agents: &Value) {
        self.load_models(models);
        self.load_agents(agents);
    }

    pub fn load_models(&mut self, models: &Value) {
        let now = wall_ms();
        let s = |v: &Value, key: &str| v[key].as_str().unwrap_or("").to_owned();
        let listed: Vec<&Value> = models
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| {
                v["enabled"].as_bool().unwrap_or(true) && v["status"].as_str() != Some("deprecated")
            })
            .collect();
        let shown = shown_models(&listed, now);
        let names = self.providers.clone();
        self.legacy_xhigh.clear();
        self.ultra_compat.clear();
        self.models = listed
            .iter()
            .map(|v| {
                let (id, provider) = (s(v, "id"), s(v, "providerID"));
                let key = format!("{provider}:{id}");
                let name = s(v, "name");
                let variants = self.catalog_efforts(&key, v);
                Model {
                    speed: speed::parse(&v["experimental"]["speed"]),
                    hidden: !shown.contains(&key),
                    free: is_free(v),
                    latest: name.contains("(latest)"),
                    inputs: inputs(v),
                    outputs: outputs(v),
                    tools: v["capabilities"]["tools"].as_bool().unwrap_or(false),
                    api_url: v["api"]["url"]
                        .as_str()
                        .or(v["settings"]["baseURL"].as_str())
                        .unwrap_or("")
                        .to_owned(),
                    key,
                    id,
                    group: names
                        .get(&provider)
                        .cloned()
                        .unwrap_or_else(|| provider.clone()),
                    provider,
                    name: name.replace("(latest)", "").trim().to_owned(),
                    variants,
                }
            })
            .collect();
        speed::settle(&mut self.models);
        self.load_limits(models);
    }

    pub fn load_agents(&mut self, agents: &Value) {
        self.special_agents = agents.as_array().into_iter().flatten()
            .filter(|a| crate::node_navigation::usage::custom_service(a))
            .filter_map(|a| a["id"].as_str().map(str::to_owned)).collect();
        let s = |v: &Value, key: &str| v[key].as_str().unwrap_or("").to_owned();
        let agents: Vec<&Value> = agents
            .as_array()
            .into_iter()
            .flatten()
            .filter(|a| {
                a["mode"].as_str() != Some("subagent") && !a["hidden"].as_bool().unwrap_or(false)
            })
            .collect();
        self.agents = agents
            .iter()
            .filter_map(|a| a["id"].as_str())
            .map(str::to_owned)
            .collect();
        self.agent_models = agents
            .iter()
            .filter_map(|a| {
                let m = &a["model"];
                let model = ModelRef {
                    id: s(m, "id"),
                    provider: s(m, "providerID"),
                    variant: s(m, "variant"),
                };
                (!model.id.is_empty()).then(|| (s(a, "id"), model))
            })
            .collect();
    }

    /// The server's `/api/config` documents: the last that names a `model` decides, as
    /// "provider/model" or `{ providerID, model, variant }` (`configured.ts`).
    pub fn load_config(&mut self, config: &Value) {
        let list = config.as_array().or_else(|| config["data"].as_array());
        let last = list
            .into_iter()
            .flatten()
            .rfind(|e| e["type"] == "document" && !e["info"]["model"].is_null());
        self.configured = last
            .map(|e| &e["info"]["model"])
            .and_then(|m| match m.as_str() {
                Some(s) => s.split_once('/').map(|(provider, id)| ModelRef {
                    id: id.to_owned(),
                    provider: provider.to_owned(),
                    variant: String::new(),
                }),
                None => Some(ModelRef {
                    id: m["model"].as_str().unwrap_or("").to_owned(),
                    provider: m["providerID"].as_str().unwrap_or("").to_owned(),
                    variant: m["variant"].as_str().unwrap_or("").to_owned(),
                }),
            });
    }

    /// Whether any connected provider beyond keyless free OpenCode Zen models is available
    /// (`providers/catalog/providers.ts:96-109`).
    pub fn has_paid_provider(&self) -> bool {
        let connected = |id: &str| {
            self.provider_order.is_empty() || self.provider_order.iter().any(|p| p == id)
        };
        self.provider_order.iter().any(|id| id != "opencode")
            || self
                .models
                .iter()
                .any(|m| connected(&m.provider) && (m.provider != "opencode" || !m.free))
    }

    /// Desktop's model when neither the session nor its agent names one (`selection.tsx:366-404`):
    /// the configured model, else the most recent pick, else the first model of the first
    /// connected provider, each only while a connected provider lists it.
    pub fn fallback_model(&self) -> Option<ModelRef> {
        let connected = |provider: &str| {
            self.provider_order.is_empty() || self.provider_order.iter().any(|p| p == provider)
        };
        let find = |provider: &str, id: &str| {
            self.models
                .iter()
                .find(|m| m.provider == provider && m.id == id && connected(provider))
        };
        let pick = |m: &Model| ModelRef {
            id: m.id.clone(),
            provider: m.provider.clone(),
            variant: String::new(),
        };
        let configured = self
            .configured
            .clone()
            .filter(|c| find(&c.provider, &c.id).is_some());
        configured
            .or_else(|| {
                self.prefs
                    .recent
                    .iter()
                    .find_map(|k| k.split_once(':').and_then(|(p, id)| find(p, id)))
                    .map(pick)
            })
            .or_else(|| match self.provider_order.is_empty() {
                true => self.models.first().map(pick),
                false => self
                    .provider_order
                    .iter()
                    .find_map(|p| self.models.iter().find(|m| m.provider == *p))
                    .map(pick),
            })
    }

    /// Reads `limit.context` from a list of models, keyed by `provider` or `providerID`.
    pub fn load_limits(&mut self, models: &Value) {
        self.request_rules.clear();
        for m in models.as_array().into_iter().flatten() {
            let provider = m["providerID"]
                .as_str()
                .or(m["provider"].as_str())
                .unwrap_or("");
            if let Some(id) = m["id"].as_str() {
                self.request_rules.insert(format!("{provider}:{id}"), crate::node_navigation::usage::Rule::catalog(m));
            }
            if let (Some(id), Some(n)) = (m["id"].as_str(), m["limit"]["context"].as_u64()) {
                self.limits.insert(format!("{provider}:{id}"), n);
            }
            // Desktop's `showCost`: any tier's input, output or cache costs something.
            let costs = m["cost"]
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![m["cost"].clone()]);
            if let (Some(id), Some(input)) = (
                m["id"].as_str(),
                costs
                    .iter()
                    .find(|c| c.get("tier").is_none())
                    .or(costs.first())
                    .and_then(|c| c["input"].as_f64()),
            ) {
                self.input_costs.insert(format!("{provider}:{id}"), input);
            }
            let paid = costs.iter().any(|c| {
                [
                    &c["input"],
                    &c["output"],
                    &c["cache"]["read"],
                    &c["cache"]["write"],
                ]
                .iter()
                .any(|v| v.as_f64().is_some_and(|x| x > 0.0))
            });
            if let (Some(id), true) = (m["id"].as_str(), paid) {
                self.paid.insert(format!("{provider}:{id}"));
            }
        }
    }

    /// Lights the row `key` (Desktop's `list.setActive`).
    pub fn activate(&mut self, key: String) {
        self.active.set(key);
    }

    /// The pointer moved onto row `key` (`list-machine.ts` `pointer.move`).
    pub fn point(&mut self, key: String) {
        self.active
            .step(crate::popover::HighlightEvent::Pointer(key));
    }

    /// The search's text changed: a new query lights its first row (`list-machine.ts`
    /// `query.change`, whose answer opens on `keys[0]`).
    pub fn query_changed(&mut self) {
        self.active
            .step(crate::popover::HighlightEvent::QueryChanged);
    }

    /// Picking the model `key` now runs it with `effort` ("" for its default).
    pub fn stage_effort(&mut self, key: &str, effort: &str) {
        self.staged.insert(key.to_owned(), effort.to_owned());
    }

    /// Whether the model is listed: as Manage models set it, else as Desktop lists it by default
    /// (`models.tsx:128-140`).
    pub fn visible(&self, m: &Model) -> bool {
        self.prefs.visibility(&m.key).unwrap_or(!m.hidden)
    }

    /// Whether the model reads images and PDFs itself (`capabilities.input`), as Desktop's composer
    /// asks the selected model (`destination.ts:25`, `session/composer/controller.ts:79`); neither
    /// for a model the server doesn't list.
    pub fn attachment_input(&self, m: &ModelRef) -> AttachmentInput {
        let has = |kind: &str| {
            self.models.iter().any(|x| {
                x.id == m.id && x.provider == m.provider && x.inputs.iter().any(|i| i == kind)
            })
        };
        AttachmentInput {
            image: has("image"),
            pdf: has("pdf"),
        }
    }

    pub fn model_name(&self, m: &ModelRef) -> String {
        self.models
            .iter()
            .find(|x| x.id == m.id && x.provider == m.provider)
            .map_or_else(|| m.display(), |x| x.name.clone())
    }

    /// The provider before the model's name in the composer (`composerProviderName`): its
    /// name, or its id when the server doesn't name it; none for OpenCode's own models.
    pub fn provider_label(&self, m: &ModelRef) -> Option<String> {
        if m.provider.is_empty() || m.provider == "opencode" {
            return None;
        }
        Some(
            self.providers
                .get(&m.provider)
                .cloned()
                .unwrap_or_else(|| m.provider.clone()),
        )
    }
}
