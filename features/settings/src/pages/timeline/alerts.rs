//! Koda additions to the Timeline section of packages/app/src/settings/general/general.tsx.
use super::*;
use opencode_kit::model::input_alerts::Thresholds;
use opencode_ui::{
    palette::kit,
    popup::{self, Item, Menu, MenuButton as _},
    widgets::button,
};
use rune::TextEdit;
use rune_kit::{ButtonVariant, TextInput};

fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if opencode_i18n::locale().id().starts_with("zh") {
        zh
    } else {
        en
    }
}

#[derive(Default)]
pub(super) enum Editor {
    #[default]
    DefaultRule,
    Provider(String),
    Editing {
        provider: String,
        fields: [TextEdit; 3],
    },
}
enum Action {
    Select(String),
    Edit(Thresholds),
    Cancel,
    Save,
    Remove,
}
enum Effect {
    None,
    Set(String, Thresholds),
    Reset(String),
}

impl Editor {
    fn provider(&self) -> &str {
        match self {
            Self::DefaultRule => "",
            Self::Provider(p) | Self::Editing { provider: p, .. } => p,
        }
    }
    fn parsed(&self) -> Option<Thresholds> {
        let Self::Editing { fields: [a, b, c], .. } = self else {
            return None;
        };
        let t = Thresholds {
            early: a.text.trim().parse().ok()?,
            high: b.text.trim().parse().ok()?,
            limit: c.text.trim().parse().ok()?,
        };
        t.valid().then_some(t)
    }
    fn step(&mut self, event: Action) -> Effect {
        let id = self.provider().to_owned();
        let mut effect = Effect::None;
        match event {
            Action::Select(provider) => {
                *self = if provider.is_empty() {
                    Self::DefaultRule
                } else {
                    Self::Provider(provider)
                };
                return effect;
            }
            Action::Edit(t) => {
                *self = Self::Editing {
                    provider: id,
                    fields: [t.early, t.high, t.limit].map(|n| TextEdit::new(&n.to_string())),
                };
                return effect;
            }
            Action::Save => {
                let Some(t) = self.parsed() else { return effect };
                effect = Effect::Set(id.clone(), t)
            }
            Action::Cancel => {}
            Action::Remove => effect = Effect::Reset(id.clone()),
        }
        *self = if id.is_empty() {
            Self::DefaultRule
        } else {
            Self::Provider(id)
        };
        effect
    }
}

fn run(s: &mut dyn SettingsHost, action: Action) {
    match s.settings_pages_mut().timeline.alerts.step(action) {
        Effect::None => {}
        Effect::Set(id, t) => change_settings(s, |st| {
            st.input_alerts.rules.insert(id, t);
        }),
        Effect::Reset(id) => change_settings(s, |st| {
            st.input_alerts.rules.remove(&id);
        }),
    }
}

pub(super) fn view<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal) -> El {
    let prefs = &s.settings().input_alerts;
    let editor = &s.settings_pages().timeline.alerts;
    let provider = editor.provider();
    let default = tr("所有服务商", "All providers");
    let mut providers: std::collections::BTreeSet<_> = s.models().iter().map(|m| m.provider.clone()).collect();
    providers.extend(prefs.rules.keys().cloned());
    let mut menu = Menu::new(tr("服务商", "Provider")).item(Item::new("*", default));
    for id in providers.into_iter().filter(|id| !id.is_empty()) {
        menu = menu.item(Item::new(id.clone(), id));
    }
    let anchor = "input-alerts-provider";
    let picker = button(
        if provider.is_empty() { default } else { provider },
        ButtonVariant::Neutral,
    )
    .build(kit(p))
    .key(anchor)
    .menu_button(anchor, move |s: &mut H, tx| {
        popup::open(s, menu.clone(), anchor, tx, |s: &mut H, picked, _| {
            if let Some(id) = picked {
                run(s, Action::Select(if id == "*" { String::new() } else { id.to_owned() }))
            }
        })
    });
    let mut view = col()
        .w_full()
        .py(16.)
        .gap(10.)
        .child(
            text(tr("会话圆点与长上下文提醒", "Conversation dots and long context"))
                .font(LINE_MED)
                .color(p.text),
        )
        .child(
            text(tr(
                "个人提醒只影响提示和颜色，服务商计费与自动压缩保持原样。",
                "Personal limits affect alerts and colors only. Pricing and compaction stay unchanged.",
            ))
            .font(BODY)
            .color(p.muted)
            .wrap(),
        );
    for (key, label, on) in [
        ("delta", tr("显示较上轮输入变化", "Show change in input"), prefs.delta),
        ("forecast", tr("发送前提醒", "Warn before sending"), prefs.forecast),
    ] {
        view = view.child(
            row()
                .w_full()
                .center_y()
                .child(text(label).font(BODY).color(p.text).grow(1.))
                .child(switch(p, key, on).label_static(label).on_press(move |s: &mut H| {
                    change_settings(s, |st| {
                        if key == "delta" {
                            st.input_alerts.delta = !st.input_alerts.delta
                        } else {
                            st.input_alerts.forecast = !st.input_alerts.forecast
                        }
                    })
                })),
        );
    }
    let current = prefs.personal(provider);
    let label = current.map_or_else(
        || tr("自动识别", "Automatic").to_owned(),
        |t| {
            format!(
                "{} · {} / {} / {}",
                tr("个人提醒", "Personal"),
                t.early,
                t.high,
                t.limit
            )
        },
    );
    view = view.child(
        row()
            .gap(10.)
            .center_y()
            .child(picker)
            .child(text(label).font(BODY).color(p.muted).wrap().shrink()),
    );
    let mut actions = row().key("alert-actions").gap(8.);
    if let Editor::Editing { fields, .. } = editor {
        let mut inputs = row().key("alert-fields").gap(8.);
        let labels = [tr("提前预警", "Early"), tr("高度预警", "High"), tr("参考阈值", "Limit")];
        for (i, field) in fields.iter().enumerate() {
            let input = TextInput::new(field)
                .label(labels[i])
                .width(Some(106.))
                .on_edit(move |s: &mut H| {
                    let Editor::Editing { fields, .. } = &mut s.settings_pages_mut().timeline.alerts else {
                        unreachable!()
                    };
                    &mut fields[i]
                })
                .build(kit(p))
                .key(format!("input-alerts-{i}"));
            inputs = inputs.child(
                col()
                    .gap(4.)
                    .child(text(labels[i]).font(LINE).color(p.muted))
                    .child(input),
            );
        }
        view = view.child(inputs);
        let valid = editor.parsed().is_some();
        if !valid {
            view = view.child(
                text(tr(
                    "请输入整数：0 < 提前预警 < 高度预警 ≤ 参考阈值",
                    "Use integer tokens: 0 < early < high ≤ limit",
                ))
                .key("alert-validation")
                .font(BODY)
                .color(p.danger)
                .wrap(),
            )
        }
        actions = actions
            .child(
                button(tr("保存", "Save"), ButtonVariant::Submit)
                    .disabled(!valid)
                    .on_press_tx(|s: &mut H, _| run(s, Action::Save))
                    .build(kit(p))
                    .key("alert-save"),
            )
            .child(
                button(tr("取消", "Cancel"), ButtonVariant::Neutral)
                    .on_press_tx(|s: &mut H, _| run(s, Action::Cancel))
                    .build(kit(p))
                    .key("alert-cancel"),
            );
    } else {
        actions = actions.child(
            button(tr("设置个人提醒", "Set personal limits"), ButtonVariant::Neutral)
                .on_press_tx(move |s: &mut H, _| run(s, Action::Edit(current.unwrap_or_default())))
                .build(kit(p))
                .key("alert-edit"),
        );
        if prefs.rules.contains_key(provider) {
            actions = actions.child(
                button(
                    if provider.is_empty() {
                        tr("恢复自动识别", "Use automatic")
                    } else {
                        tr("恢复默认规则", "Use default")
                    },
                    ButtonVariant::Neutral,
                )
                .on_press_tx(|s: &mut H, _| run(s, Action::Remove))
                .build(kit(p))
                .key("alert-reset"),
            )
        }
    }
    view.child(actions)
}
