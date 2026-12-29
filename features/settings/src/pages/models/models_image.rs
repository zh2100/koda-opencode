//! Settings > Models > Image generation, matching the reference image-generation card.

use opencode_i18n::t;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::popup::{self, Item, Menu, MenuButton as _, PopupHost};
use opencode_ui::widgets::button;
use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{ButtonVariant, Switch, TextInput};
use serde_json::{Value, json};

use super::{BODY, NAME, catalog};
use crate::host::{ProviderRow, SettingsHost};
use crate::jobs::{SettingsJob, SettingsRequest};

#[derive(Clone, Debug)]
pub struct Config {
    pub enabled: bool,
    pub automatic: bool,
    pub limit: u32,
    pub model: String,
    pub api: String,
}

impl Default for Config {
    fn default() -> Self {
        Self { enabled: false, automatic: false, limit: 2, model: String::new(), api: String::new() }
    }
}

impl Config {
    pub fn from_value(value: Value) -> Self {
        let model = value["model"].as_str().unwrap_or_default().to_owned();
        // OpenAI-compatible image models use the Images API. Older Koda builds saved the
        // independent model without this field, so infer it on read and persist it on the next
        // save instead of silently falling back to the conversation provider.
        let api = value["api"]
            .as_str()
            .filter(|api| !api.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| model.rsplit('/').next().filter(|id| id.starts_with("gpt-image")).map_or_else(String::new, |_| "openai-images".to_owned()));
        Self {
            enabled: value["enabled"].as_bool().unwrap_or(false),
            automatic: value["automaticIllustrations"].as_bool().unwrap_or(false),
            limit: value["taskRequestLimit"].as_u64().unwrap_or(2).clamp(1, 10) as u32,
            model,
            api,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut value = json!({
            "enabled": self.enabled,
            "automaticIllustrations": self.enabled && self.automatic,
            "taskRequestLimit": self.limit.clamp(1, 10),
        });
        if !self.model.trim().is_empty() { value["model"] = json!(self.model.trim()); }
        if !self.api.trim().is_empty() { value["api"] = json!(self.api.trim()); }
        value
    }
}

#[derive(Default)]
pub enum State {
    #[default]
    Idle,
    Loading { key: opencode_kit::servers::ServerKey },
    Ready { key: opencode_kit::servers::ServerKey, config: Config, model: rune::TextEdit, limit: rune::TextEdit, api: rune::TextEdit },
    Saving { key: opencode_kit::servers::ServerKey, config: Config },
    Failed { key: opencode_kit::servers::ServerKey, config: Config, message: String },
}

impl State {
    pub fn load_started(&mut self, key: opencode_kit::servers::ServerKey) {
        *self = Self::Loading { key };
    }

    pub fn loaded(&mut self, key: opencode_kit::servers::ServerKey, value: Result<Value, String>) {
        *self = match value {
            Ok(value) => {
                let config = Config::from_value(value);
                Self::Ready { key, limit: rune::TextEdit::new(&config.limit.to_string()), api: rune::TextEdit::new(&config.api), model: rune::TextEdit::new(&config.model), config }
            }
            Err(message) => Self::Failed { key, config: Config::default(), message },
        };
    }

    pub fn model(&self) -> Option<&rune::TextEdit> {
        match self { Self::Ready { model, .. } => Some(model), _ => None }
    }

    pub fn model_mut(&mut self) -> Option<&mut rune::TextEdit> {
        match self { Self::Ready { model, .. } => Some(model), _ => None }
    }

    pub fn limit_mut(&mut self) -> Option<&mut rune::TextEdit> {
        match self { Self::Ready { limit, .. } => Some(limit), _ => None }
    }

    pub fn limit(&self) -> Option<&rune::TextEdit> {
        match self { Self::Ready { limit, .. } => Some(limit), _ => None }
    }

    pub fn api_mut(&mut self) -> Option<&mut rune::TextEdit> {
        match self { Self::Ready { api, .. } => Some(api), _ => None }
    }

    pub fn api(&self) -> Option<&rune::TextEdit> {
        match self { Self::Ready { api, .. } => Some(api), _ => None }
    }

    pub fn config(&self) -> Option<&Config> {
        match self { Self::Ready { config, .. } => Some(config), _ => None }
    }

    pub fn config_mut(&mut self) -> Option<&mut Config> {
        match self { Self::Ready { config, .. } => Some(config), _ => None }
    }

    pub fn save(&mut self) -> Option<(opencode_kit::servers::ServerKey, Value)> {
        let Self::Ready { key, config, model, limit, api } = std::mem::take(self) else { return None };
        let mut config = config;
        config.model = model.text.trim().to_owned();
        config.limit = limit.text.trim().parse::<u32>().unwrap_or(config.limit).clamp(1, 10);
        config.api = api.text.trim().to_owned();
        let value = config.to_value();
        let result = Some((key.clone(), value.clone()));
        *self = Self::Saving { key, config };
        result
    }

    pub fn saved(&mut self, key: opencode_kit::servers::ServerKey, result: Result<(), String>) {
        let current = std::mem::take(self);
        let config = match current {
            Self::Saving { config, .. } | Self::Failed { config, .. } => config,
            _ => Config::default(),
        };
        *self = match result {
            Ok(()) => Self::Ready { key, limit: rune::TextEdit::new(&config.limit.to_string()), api: rune::TextEdit::new(&config.api), model: rune::TextEdit::new(&config.model), config },
            Err(message) => Self::Failed { key, config, message },
        };
    }

    pub fn error(&self) -> Option<&str> {
        match self { Self::Failed { message, .. } => Some(message), _ => None }
    }

    pub fn blur(&mut self) {
        if let Self::Ready { model, limit, api, .. } = self {
            model.focused = false;
            limit.focused = false;
            api.focused = false;
        }
    }
}

pub fn load(s: &mut dyn SettingsHost) {
    let key = s.settings_pages().server.key.clone();
    s.settings_pages_mut().image_generation.load_started(key.clone());
    s.spawn_job(SettingsJob::ForServer { server: key.clone(), request: SettingsRequest::LoadImageGeneration { key } });
}

pub fn toggle_enabled(s: &mut dyn SettingsHost, tx: &mut Tx) {
    if let Some(config) = s.settings_pages_mut().image_generation.config_mut() {
        config.enabled = !config.enabled;
        tx.instant();
    }
}

pub fn toggle_automatic(s: &mut dyn SettingsHost, tx: &mut Tx) {
    if let Some(config) = s.settings_pages_mut().image_generation.config_mut() {
        config.automatic = !config.automatic;
        tx.instant();
    }
}

pub fn save(s: &mut dyn SettingsHost, tx: &mut Tx) {
    // The CLI image tool refuses an enabled configuration without both a model and
    // an explicit protocol.  Keep that validation at the form boundary so a saved
    // setting can never leave the service in a state that falls back to a normal
    // chat request and later reports a misleading upstream error.
    let invalid = match &s.settings_pages().image_generation {
        State::Ready { config, model, api, .. } => {
            config.enabled && (model.text.trim().is_empty() || api.text.trim().is_empty())
        }
        _ => false,
    };
    if invalid {
        return;
    }
    let Some((key, config)) = s.settings_pages_mut().image_generation.save() else { return };
    tx.instant();
    s.spawn_job(SettingsJob::ForServer { server: key.clone(), request: SettingsRequest::SetImageGeneration { key, config } });
}

fn choose_model(s: &mut dyn SettingsHost, value: &str, tx: &mut Tx) {
    let is_image_model = value.rsplit('/').next().is_some_and(|id| id.starts_with("gpt-image"));
    if let State::Ready { model, api, config, .. } = &mut s.settings_pages_mut().image_generation {
        *model = rune::TextEdit::new(value);
        if is_image_model && api.text.trim().is_empty() {
            *api = rune::TextEdit::new("openai-images");
            config.api = "openai-images".to_owned();
        }
        tx.instant();
    }
}

// Like packages/app/src/settings/models/models.tsx, identify providers by ID and
// show their catalog name. The provider and model catalogs may arrive separately.
fn provider_name<'a>(providers: &'a [ProviderRow], id: &'a str, group: &'a str) -> &'a str {
    providers.iter().find(|row| row.id == id)
        .map(|row| row.name.trim())
        .filter(|name| !name.is_empty() && *name != id)
        .unwrap_or_else(|| if group.trim().is_empty() { id } else { group.trim() })
}

pub fn section<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal) -> El {
    let state = &s.settings_pages().image_generation;
    let Some(config) = state.config() else {
        return catalog(p, "settings-models-image-generation", vec![
            col().gap(8.0)
                .child(text(t!("settings.models.image.title")).font(NAME).color(p.text))
                .child(text(state.error().unwrap_or(t!("common.loading"))).font(BODY).color(p.muted)),
        ]);
    };
    let enabled = config.enabled;
    let automatic = config.automatic;
    let providers = s.provider_rows(None);
    let model = state.model();
    let model_empty = model.is_none_or(|field| field.text.trim().is_empty());
    let model_input = model.map(|field| {
        let mut input = TextInput::new(field);
        // Only replace the visible prefix. Editing, copying and saving retain the
        // original provider ID, even when two providers share a display name.
        if let Some((id, _)) = field.text.split_once('/') {
            let group = s.models().iter().find(|m| m.provider == id).map_or(id, |m| m.group.as_str());
            let name = provider_name(&providers, id, group);
            if name != id {
                input = input.replace_range(0..id.len(), name);
            }
        }
        input
            .label(t!("settings.models.image.model"))
            .placeholder(t!("settings.models.image.modelPlaceholder"))
            .width(Some(300.0))
            .on_edit(|s: &mut H| s.settings_pages_mut().image_generation.model_mut().unwrap())
            .build(kit(p))
            .key("settings-models-image-model")
    });
    let limit_input = state.limit().map(|field| {
        TextInput::new(field)
            .label(t!("settings.models.image.limit"))
            .placeholder("2")
            .width(Some(120.0))
            .on_edit(|s: &mut H| s.settings_pages_mut().image_generation.limit_mut().unwrap())
            .build(kit(p))
            .key("settings-models-image-limit")
    });
    let api_input = state.api().map(|field| {
        TextInput::new(field)
            .label(t!("settings.models.image.api"))
            .placeholder(t!("settings.models.image.apiPlaceholder"))
            .width(Some(220.0))
            .on_edit(|s: &mut H| s.settings_pages_mut().image_generation.api_mut().unwrap())
            .build(kit(p))
            .key("settings-models-image-api")
    });
    let api_empty = state.api().is_none_or(|field| field.text.trim().is_empty());
    let model_menu = {
        let anchor = "settings-image-model-menu";
        let mut menu = Menu::new(t!("settings.models.image.choose"));
        // Image generation accepts models whose advertised output includes
        // images. Keep the picker limited to those models so chat-only models
        // cannot be selected by accident.
        let selected = model.map(|field| field.text.trim());
        for model in s
            .models()
            .iter()
            .filter(|m| {
                m.speed.is_none()
                    && (m.outputs.iter().any(|output| output == "image")
                        || is_image_model_id(&m.id)
                        || is_image_model_id(&m.name))
            })
        {
            let name = provider_name(&providers, &model.provider, &model.group);
            let value = format!("{}/{}", model.provider, model.id);
            let checked = selected == Some(value.as_str());
            menu = menu.item(Item::new(value, format!("{name}/{}", model.id)).checked(checked));
        }
        button(t!("settings.models.image.choose"), ButtonVariant::Neutral)
            .build(kit(p))
            .key(anchor)
            .menu_button(anchor, move |s: &mut H, tx: &mut Tx| {
                popup::open(s, menu.clone(), anchor, tx, |s: &mut H, picked, tx| {
                    if let Some(value) = picked { choose_model(s, value, tx); }
                });
            })
    };
    let body = col()
        .key("settings-models-image-generation-body")
        .gap(12.0)
        .child(text(t!("settings.models.image.title")).font(NAME).color(p.text))
        .child(text(t!("settings.models.image.description")).font(BODY).color(p.muted).wrap())
        .child(row().gap(12.0).center_y()
            .child(text(t!("settings.models.image.enabled")).font(NAME).color(p.text).grow(1.0))
            .child(Switch::new(enabled).web().label(t!("settings.models.image.enabled")).hide_label()
                .on_toggle_tx(|s: &mut H, tx: &mut Tx| toggle_enabled(s, tx)).build(kit(p))))
        .child(row().gap(12.0).center_y()
            .child(text(t!("settings.models.image.automatic")).font(NAME).color(p.text).grow(1.0))
            .child(Switch::new(automatic).web().label(t!("settings.models.image.automatic")).hide_label()
                .on_toggle_tx(|s: &mut H, tx: &mut Tx| toggle_automatic(s, tx)).build(kit(p))))
        .child(row().gap(8.0).children(model_input).child(model_menu))
        .child(row().gap(12.0).children(limit_input).children(api_input))
        .child(row().gap(8.0).children([
            spacer(),
            button(t!("settings.models.image.save"), ButtonVariant::Submit)
                .disabled(config.enabled && (model_empty || api_empty))
                .on_press_tx(|s: &mut H, tx: &mut Tx| save(s, tx)).build(kit(p)),
        ]));
    catalog(p, "settings-models-image-generation", vec![body])
}

fn is_image_model_id(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    ["image", "imagen", "dall-e", "dalle", "flux"].iter().any(|word| value.contains(word))
}
