//! Custom provider state machine and model selection data.

use rune::TextEdit;

/// A model returned by an OpenAI-compatible `/models` endpoint.
#[derive(Clone, Debug)]
pub struct CustomProviderModel {
    pub id: String,
    pub name: String,
    pub selected: bool,
}

#[derive(Clone, Debug, Default)]
pub enum CustomProviderFetch {
    #[default]
    Idle,
    Fetching,
    Ready,
    Failed(String),
}

/// The explicit state of the third-party provider form.
#[derive(Default)]
pub enum CustomProviderState {
    #[default]
    Closed,
    Editing {
        provider_id: Option<String>,
        name: TextEdit,
        base_url: TextEdit,
        api_key: TextEdit,
        models: Vec<CustomProviderModel>,
        fetch: CustomProviderFetch,
    },
    Saving {
        provider_id: Option<String>,
        name: String,
        base_url: String,
        api_key: String,
        models: Vec<CustomProviderModel>,
    },
}

#[derive(Clone, Copy)]
pub enum CustomProviderField {
    Name,
    BaseUrl,
    ApiKey,
}

pub enum CustomProviderEvent {
    Open,
    Cancel,
    Fetch,
    ToggleModel(usize),
    Submit,
}

pub enum CustomProviderEffect {
    Fetch {
        provider_id: Option<String>,
        base_url: String,
        api_key: String,
    },
    Save {
        provider_id: String,
        name: String,
        base_url: String,
        api_key: String,
        models: Vec<(String, String)>,
    },
}

impl CustomProviderState {
    pub fn step(&mut self, event: CustomProviderEvent) -> Option<CustomProviderEffect> {
        match (std::mem::take(self), event) {
            (Self::Closed, CustomProviderEvent::Open) => {
                *self = Self::Editing {
                    provider_id: None,
                    name: TextEdit::new(""),
                    base_url: TextEdit::new("https://"),
                    api_key: TextEdit::new(""),
                    models: Vec::new(),
                    fetch: CustomProviderFetch::Idle,
                };
                None
            }
            (state, CustomProviderEvent::Open) => {
                *self = state;
                None
            }
            (
                Self::Editing {
                    provider_id,
                    name,
                    base_url,
                    api_key,
                    models,
                    fetch: _,
                },
                CustomProviderEvent::Fetch,
            ) => {
                let base_url = base_url.text.trim().trim_end_matches('/').to_owned();
                let api_key = api_key.text.trim().to_owned();
                let fetch_provider_id = provider_id.clone();
                *self = Self::Editing {
                    provider_id,
                    name,
                    base_url: TextEdit::new(&base_url),
                    api_key: TextEdit::new(&api_key),
                    models,
                    fetch: CustomProviderFetch::Fetching,
                };
                Some(CustomProviderEffect::Fetch {
                    provider_id: fetch_provider_id,
                    base_url,
                    api_key,
                })
            }
            (
                Self::Editing {
                    provider_id,
                    name,
                    base_url,
                    api_key,
                    mut models,
                    fetch,
                },
                CustomProviderEvent::ToggleModel(index),
            ) => {
                if let Some(model) = models.get_mut(index) {
                    model.selected = !model.selected;
                }
                *self = Self::Editing {
                    provider_id,
                    name,
                    base_url,
                    api_key,
                    models,
                    fetch,
                };
                None
            }
            (
                Self::Editing {
                    provider_id,
                    name,
                    base_url,
                    api_key,
                    models,
                    fetch,
                },
                CustomProviderEvent::Submit,
            ) => {
                let selected: Vec<(String, String)> = models
                    .iter()
                    .filter(|model| model.selected)
                    .map(|model| (model.id.clone(), model.name.clone()))
                    .collect();
                if name.text.trim().is_empty()
                    || base_url.text.trim().is_empty()
                    || selected.is_empty()
                    || !matches!(fetch, CustomProviderFetch::Ready)
                {
                    *self = Self::Editing {
                        provider_id,
                        name,
                        base_url,
                        api_key,
                        models,
                        fetch,
                    };
                    return None;
                }
                let provider_id = provider_id.clone().unwrap_or_else(|| provider_id_from_name(name.text.trim()));
                let effect = CustomProviderEffect::Save {
                    provider_id: provider_id.clone(),
                    name: name.text.trim().to_owned(),
                    base_url: base_url.text.trim().trim_end_matches('/').to_owned(),
                    api_key: api_key.text.trim().to_owned(),
                    models: selected,
                };
                *self = Self::Saving {
                    provider_id: Some(provider_id),
                    name: name.text.trim().to_owned(),
                    base_url: base_url.text.trim().trim_end_matches('/').to_owned(),
                    api_key: api_key.text.trim().to_owned(),
                    models: models
                        .iter()
                        .filter(|model| model.selected)
                        .cloned()
                        .collect(),
                };
                Some(effect)
            }
            (Self::Editing { .. } | Self::Saving { .. }, CustomProviderEvent::Cancel) => {
                *self = Self::Closed;
                None
            }
            (state, _) => {
                *self = state;
                None
            }
        }
    }

    pub fn field_mut(&mut self, field: CustomProviderField) -> Option<&mut TextEdit> {
        match self {
            Self::Editing {
                name,
                base_url,
                api_key,
                ..
            } => Some(match field {
                CustomProviderField::Name => name,
                CustomProviderField::BaseUrl => base_url,
                CustomProviderField::ApiKey => api_key,
            }),
            _ => None,
        }
    }

    pub fn field(&self, field: CustomProviderField) -> Option<&TextEdit> {
        match self {
            Self::Editing {
                name,
                base_url,
                api_key,
                ..
            } => Some(match field {
                CustomProviderField::Name => name,
                CustomProviderField::BaseUrl => base_url,
                CustomProviderField::ApiKey => api_key,
            }),
            _ => None,
        }
    }

    pub fn blur(&mut self) {
        if let Self::Editing {
            name,
            base_url,
            api_key,
            ..
        } = self
        {
            name.focused = false;
            base_url.focused = false;
            api_key.focused = false;
        }
    }

    pub fn reopen_after_failure(&mut self) {
        let Self::Saving {
            provider_id,
            name,
            base_url,
            api_key,
            models,
        } = std::mem::take(self)
        else {
            return;
        };
        *self = Self::Editing {
            provider_id,
            name: TextEdit::new(&name),
            base_url: TextEdit::new(&base_url),
            api_key: TextEdit::new(&api_key),
            models,
            fetch: CustomProviderFetch::Ready,
        };
    }

    pub fn set_models(&mut self, models: Vec<CustomProviderModel>) {
        if let Self::Editing {
            provider_id,
            name,
            base_url,
            api_key,
            fetch,
            ..
        } = std::mem::take(self)
        {
            let ready = !models.is_empty();
            *self = Self::Editing {
                provider_id,
                name,
                base_url,
                api_key,
                models,
                fetch: if ready {
                    CustomProviderFetch::Ready
                } else {
                    fetch
                },
            };
        }
    }

    pub fn fetch_failed(&mut self, message: String) {
        if let Self::Editing {
            provider_id,
            name,
            base_url,
            api_key,
            models,
            ..
        } = std::mem::take(self)
        {
            *self = Self::Editing {
                provider_id,
                name,
                base_url,
                api_key,
                models,
                fetch: CustomProviderFetch::Failed(message),
            };
        }
    }
}

pub fn provider_id_from_name(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        let hash = name.bytes().fold(0xcbf29ce484222325u64, |value, byte| {
            (value ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        format!("custom-provider-{hash:08x}")
    } else {
        format!("custom-{slug}")
    }
}

