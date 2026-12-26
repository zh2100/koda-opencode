//! Custom provider form rendering and actions.

use opencode_i18n::t;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::widgets::button;
use rune::{El, TextEdit, Tx, col, el, row, spacer, text};
use rune_kit::{ButtonVariant, Switch};

use super::{BODY, NAME, NAME_REGULAR, catalog};
use crate::host::SettingsHost;
use crate::jobs::{SettingsJob, SettingsRequest};
use super::{
    CustomProviderEffect, CustomProviderEvent, CustomProviderField, CustomProviderFetch,
    CustomProviderModel, CustomProviderState, provider_id_from_name,
};
pub(super) fn custom_provider_form_event(s: &mut dyn SettingsHost, event: CustomProviderEvent, tx: &mut Tx) {
    if matches!(
        event,
        CustomProviderEvent::Submit | CustomProviderEvent::Fetch
    ) {
        if let Some(message) =
            custom_provider_validation(s, matches!(event, CustomProviderEvent::Submit))
        {
            s.toast_fail(t!("common.requestFailed").into(), message);
            return;
        }
    }
    tx.instant();
    let effect = s.settings_pages_mut().custom_provider.step(event);
    if let Some(CustomProviderEffect::Fetch {
        provider_id,
        base_url,
        api_key,
    }) = effect
    {
        s.spawn_job(SettingsJob::ActiveServer(
            SettingsRequest::FetchCustomProviderModels {
                provider_id,
                base_url,
                api_key,
            },
        ));
    } else if let Some(CustomProviderEffect::Save {
        provider_id,
        name,
        base_url,
        api_key,
        models,
    }) = effect
    {
        s.spawn_job(SettingsJob::ActiveServer(
            SettingsRequest::SaveCustomProvider {
                provider_id,
                name,
                base_url,
                api_key,
                models,
            },
        ));
    }
}

fn custom_provider_validation(s: &dyn SettingsHost, require_models: bool) -> Option<String> {
    let CustomProviderState::Editing {
        provider_id,
        name,
        base_url,
        api_key,
        models,
        fetch,
        ..
    } = &s.settings_pages().custom_provider
    else {
        return None;
    };
    let name = name.text.trim();
    let base_url = base_url.text.trim();
    if name.is_empty() {
        return Some(t!("settings.providers.custom.error.nameRequired").to_owned());
    }
    let id = provider_id_from_name(name);
    if s.provider_rows(None)
        .iter()
        .any(|row| {
            let is_same_name = row.id == id || row.integration.as_deref() == Some(id.as_str());
            let is_current = provider_id.as_deref().is_some_and(|current| {
                row.id == current || row.integration.as_deref() == Some(current)
            });
            is_same_name && !is_current
        })
    {
        return Some(t!("settings.providers.custom.error.nameExists").to_owned());
    }
    if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
        return Some(t!("settings.providers.custom.error.baseUrlFormat").to_owned());
    }
    if provider_id.is_none() && api_key.text.trim().is_empty() {
        return Some("API KEY 不能为空。".to_owned());
    }
    if require_models && matches!(fetch, CustomProviderFetch::Fetching) {
        return Some(t!("settings.providers.custom.error.modelsLoading").to_owned());
    }
    if require_models
        && (!matches!(fetch, CustomProviderFetch::Ready)
            || !models.iter().any(|model| model.selected))
    {
        return Some(t!("settings.providers.custom.error.modelsRequired").to_owned());
    }
    None
}

pub(super) fn custom_provider_form<H: SettingsHost + 'static>(s: &H, p: &Pal) -> Option<El> {
    let state = &s.settings_pages().custom_provider;
    let saving = matches!(state, CustomProviderState::Saving { .. });
    let fields = |field: CustomProviderField| s.settings_pages().custom_provider.field(field);
    let input = |key: &str, label: &str, placeholder: &str, field: CustomProviderField| {
        let mut input = rune_kit::TextInput::new(fields(field)?)
            .label(label.to_owned())
            .placeholder(placeholder.to_owned())
            .width(Some(260.0))
            .disabled(saving);
        if matches!(field, CustomProviderField::ApiKey) {
            input = input.secure();
        }
        let input = input
            .on_edit(move |s: &mut H| s.settings_pages_mut().custom_provider_field_mut(field))
            .build(kit(p));
        Some(input.key(key.to_owned()))
    };
    let labeled_input = |key: &str, label: &str, placeholder: &str, field: CustomProviderField| {
        let input = input(key, label, placeholder, field)?;
        Some(
            col()
                .gap(4.0)
                .grow(1.0)
                .child(text(label.to_owned()).font(NAME).color(p.text))
                .child(input),
        )
    };
    let body = match state {
        CustomProviderState::Editing { models, fetch, .. } => {
            let mut model_rows = Vec::new();
            if let CustomProviderFetch::Failed(message) = fetch {
                model_rows.push(text(message.clone()).font(BODY).color(p.danger));
            }
            if models.is_empty() && matches!(fetch, CustomProviderFetch::Idle) {
                model_rows.push(
                    text(t!("settings.providers.custom.modelsHint"))
                        .font(BODY)
                        .color(p.muted),
                );
            }
            for (index, model) in models.iter().enumerate() {
                let label = if model.name == model.id {
                    model.id.clone()
                } else {
                    format!("{} ({})", model.name, model.id)
                };
                let checked = model.selected;
                model_rows.push(
                    row()
                        .key(format!("custom-provider-model-{index}"))
                        .gap(10.0)
                        .center_y()
                        .child(text(label).font(NAME_REGULAR).color(p.text).grow(1.0))
                        .child(
                            Switch::new(checked)
                                .web()
                                .label(t!("settings.providers.custom.selectModel"))
                                .hide_label()
                                .on_toggle_tx(move |s: &mut H, tx: &mut Tx| {
                                    custom_provider_form_event(
                                        s,
                                        CustomProviderEvent::ToggleModel(index),
                                        tx,
                                    )
                                })
                                .build(kit(p)),
                        ),
                );
            }
            let ready = matches!(fetch, CustomProviderFetch::Ready);
            col()
                .gap(12.0)
                .child(
                    text(t!("settings.providers.custom.description"))
                        .font(BODY)
                        .color(p.muted)
                        .wrap(),
                )
                .child(
                    row()
                        .gap(12.0)
                        .children(labeled_input(
                            "custom-provider-name",
                            t!("settings.providers.custom.name"),
                            t!("settings.providers.custom.namePlaceholder"),
                            CustomProviderField::Name,
                        ))
                        .children(labeled_input(
                            "custom-provider-url",
                            t!("settings.providers.custom.baseUrl"),
                            "https://api.example.com/v1",
                            CustomProviderField::BaseUrl,
                        )),
                )
                .child(
                    row()
                        .gap(12.0)
                        .children(labeled_input(
                            "custom-provider-key",
                            t!("settings.providers.custom.apiKey"),
                            if matches!(state, CustomProviderState::Editing { provider_id: Some(_), .. }) {
                                "留空以保留当前密钥"
                            } else {
                                "必填"
                            },
                            CustomProviderField::ApiKey,
                        ))
                        .child(spacer())
                        .child(
                            col().gap(4.0).child(el().h(20.0)).child(
                                button(
                                    t!("settings.providers.custom.fetch"),
                                    ButtonVariant::Neutral,
                                )
                                .disabled(matches!(fetch, CustomProviderFetch::Fetching))
                                .on_press_tx(|s: &mut H, tx: &mut Tx| {
                                    custom_provider_form_event(s, CustomProviderEvent::Fetch, tx)
                                })
                                .build(kit(p)),
                            ),
                        ),
                )
                .child(
                    text(t!("settings.providers.custom.modelsLabel"))
                        .font(NAME)
                        .color(p.muted),
                )
                .children(model_rows)
                .child(
                    row()
                        .gap(8.0)
                        .child(spacer())
                        .child(
                            button(t!("common.cancel"), ButtonVariant::Ghost)
                                .on_press_tx(|s: &mut H, tx: &mut Tx| {
                                    custom_provider_form_event(s, CustomProviderEvent::Cancel, tx)
                                })
                                .build(kit(p)),
                        )
                        .child(
                            button(t!("settings.providers.custom.save"), ButtonVariant::Submit)
                                .disabled(!ready || !models.iter().any(|model| model.selected))
                                .on_press_tx(|s: &mut H, tx: &mut Tx| {
                                    custom_provider_form_event(s, CustomProviderEvent::Submit, tx)
                                })
                                .build(kit(p)),
                        ),
                )
        }
        CustomProviderState::Saving { .. } => col().gap(8.0).child(
            text(t!("settings.providers.custom.saving"))
                .font(BODY)
                .color(p.muted),
        ),
        CustomProviderState::Closed => return None,
    };
    Some(catalog(p, "custom-provider-form", vec![body]))
}
pub(super) fn open_custom_provider(s: &mut dyn SettingsHost, tx: &mut Tx) {
    tx.instant();
    s.settings_pages_mut()
        .custom_provider
        .step(CustomProviderEvent::Open);
}

pub(super) fn edit_custom_provider(s: &mut dyn SettingsHost, provider_id: &str, name: &str, tx: &mut Tx) {
    let mut models: Vec<CustomProviderModel> = s
        .models()
        .iter()
        .filter(|model| model.provider == provider_id)
        .map(|model| CustomProviderModel {
            id: model.id.clone(),
            name: model.name.clone(),
            selected: true,
        })
        .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    let base_url = s
        .models()
        .iter()
        .find(|model| model.provider == provider_id && !model.api_url.is_empty())
        .map(|model| model.api_url.clone())
        .unwrap_or_default();
    if models.is_empty() {
        s.toast_fail(
            t!("common.requestFailed").into(),
            t!("settings.providers.custom.error.modelsRequired").into(),
        );
        return;
    }
    tx.instant();
    s.settings_pages_mut().custom_provider = CustomProviderState::Editing {
        provider_id: Some(provider_id.to_owned()),
        name: TextEdit::new(name),
        base_url: TextEdit::new(&base_url),
        api_key: TextEdit::new(""),
        models,
        fetch: CustomProviderFetch::Ready,
    };


}

