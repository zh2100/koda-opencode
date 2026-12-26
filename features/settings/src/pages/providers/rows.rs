//! Provider row and account menu rendering.

use super::*;
pub(super) fn console_row<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    pi: &ProviderRow,
    cg: &super::super::models::ConsoleGroup,
    integration: Option<&Integration>,
) -> El {
    let expanded = s.settings_pages().console_expanded;
    let display = t!("provider.connect.opencode.name");
    let toggle = (cg.providers.len() > 1).then(|| {
        let count_label =
            opencode_i18n::plural!("settings.providers.console.available", cg.providers.len());
        row()
            .key("settings-provider-console-toggle")
            .role("button")
            .label(count_label.clone())
            .expanded(expanded)
            .h(28.0)
            .px(4.0)
            .gap(2.0)
            .center_y()
            .radius(4.0)
            .cursor(Cursor::Pointer)
            .focus_default(p)
            .hover_group_focus()
            .hover(p.hover)
            .on_press_tx(|s: &mut H, tx: &mut Tx| toggle_console_providers(s, tx))
            .child(
                text(count_label)
                    .font(super::NAME_REGULAR)
                    .color(p.muted)
                    .group_color(p.text),
            )
            .child(
                icon(&ic::CHEVRON_DOWN, 14.0)
                    .color(p.icon_muted)
                    .rotate(if expanded {
                        0.0
                    } else {
                        -std::f32::consts::FRAC_PI_2
                    })
                    .mirror_in_rtl(),
            )
    });
    let summary = row()
        .gap(4.0)
        .shrink()
        .min_w(0.0)
        .wrap()
        .center_y()
        .child(
            row()
                .gap(8.0)
                .shrink()
                .min_w(0.0)
                .center_y()
                .child(text(display).font(NAME).color(p.text).truncate())
                .child(badge(p, &cg.workspace)),
        )
        .children(toggle);
    let lead = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(widgets::provider_mark(
            "opencode",
            if p.dark { Color::WHITE } else { Color::BLACK },
        ))
        .child(summary);
    let accounts = integration.map(Integration::accounts).unwrap_or_default();
    let id = pi.integration.clone().unwrap_or_else(|| pi.id.clone());
    let trailing = if !accounts.is_empty() {
        account_menu(s, p, &pi.id, &id, display, integration)
    } else {
        let id_owned = id.clone();
        button(t!("common.disconnect"), ButtonVariant::GhostMuted)
            .on_press_tx(move |s: &mut H, tx: &mut Tx| {
                ask_disconnect_provider(s, &id_owned, display, tx)
            })
            .build(kit(p))
    };
    let mut header = row()
        .key("settings-provider-console-header")
        .w_full()
        .min_h(48.0)
        .py(10.0)
        .gap(16.0)
        .center_y()
        .child(lead)
        .child(trailing);
    if crate::rows_wrap() {
        header = header.wrap();
    }
    let mut block = col()
        .key(format!("settings-provider-{}", pi.id))
        .w_full()
        .child(header);
    if expanded {
        let mut list = col()
            .key("settings-provider-console-list")
            .w_full()
            .gap(2.0)
            .pb(10.0)
            .child(el().w_full().h(0.5).mb(6.0).fill(p.border));
        for prov in &cg.providers {
            let label = prov.name.clone();
            let pid = prov.id.clone();
            list = list.child(
                row()
                    .key(format!("settings-provider-console-item-{}", prov.id))
                    .role("button")
                    .label(label.clone())
                    .w_full()
                    .min_h(24.0)
                    .px(10.0)
                    .gap(2.0)
                    .center_y()
                    .radius(4.0)
                    .cursor(Cursor::Pointer)
                    .focus_default(p)
                    .hover(p.hover)
                    .hover_group_focus()
                    .on_press_tx(move |s: &mut H, tx: &mut Tx| {
                        super::super::models::open_for_provider(s, &pid, tx)
                    })
                    .child(
                        text(label)
                            .font(super::NAME_REGULAR)
                            .color(p.text)
                            .truncate(),
                    )
                    .child(
                        icon(&ic::CHEVRON_DOWN, 14.0)
                            .color(p.icon)
                            .rotate(-std::f32::consts::FRAC_PI_2)
                            .mirror_in_rtl()
                            .group_opacity(0.0, 1.0),
                    ),
            );
        }
        block = block.child(list);
    }
    block
}

pub(super) fn connected_row<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    pi: &ProviderRow,
    integration: Option<&Integration>,
) -> El {
    let lead = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(widgets::provider_mark(
            &pi.id,
            if p.dark { Color::WHITE } else { Color::BLACK },
        ))
        .child(
            row()
                .gap(8.0)
                .shrink()
                .min_w(0.0)
                .center_y()
                .child(
                    text(pi.name.clone())
                        .font(NAME)
                        .color(p.text)
                        .truncate()
                        .help_when_truncated(pi.name.clone())
                        .help_above(),
                )
                .child(badge(p, source(integration))),
        );
    let accounts = integration.map(Integration::accounts).unwrap_or_default();
    let can_disconnect = integration.is_some_and(|i| i.connections.iter().any(|c| c.credential));
    let id = pi.integration.clone().unwrap_or_else(|| pi.id.clone());
    let trailing = if !accounts.is_empty() {
        let mut e = row().gap(0.0).center_y();
        if let Some(status) = accounts.first().and_then(|a| a.status.as_ref()) {
            let (again, warning) = (id.clone(), p.warning);
            let mut btn = button(t!("dialog.provider.needsSignIn"), ButtonVariant::GhostMuted)
                .label_with(move |font, _| {
                    text(t!("dialog.provider.needsSignIn"))
                        .font(font)
                        .color(warning)
                })
                .on_press_tx(move |s: &mut H, tx: &mut Tx| {
                    open_connect_from_settings(s, Some(&again), tx)
                })
                .build(kit(p))
                .key("settings-provider-sign-in");
            if !status.message.is_empty() {
                btn = btn.help(status.message.clone()).help_above();
            }
            e = e.child(btn);
        }
        e.child(account_menu(s, p, &pi.id, &id, &pi.name, integration))
    } else if can_disconnect {
        let (id, name) = (id.clone(), pi.name.clone());
        button(t!("common.disconnect"), ButtonVariant::GhostMuted)
            .on_press_tx(move |s: &mut H, tx: &mut Tx| ask_disconnect_provider(s, &id, &name, tx))
            .build(kit(p))
    } else {
        text(t!("settings.providers.connected.environmentDescription"))
            .key("settings-provider-env-hint")
            .font(super::NAME_REGULAR)
            .color(p.muted)
            .pr(12.0)
            .group_opacity(0.0, 1.0)
    };
    let trailing = if pi.id.starts_with("custom-") {
        let provider_id = pi.id.clone();
        let provider_name = pi.name.clone();
        row()
            .gap(6.0)
            .center_y()
            .child(
                button("编辑", ButtonVariant::GhostMuted)
                    .on_press_tx(move |s: &mut H, tx: &mut Tx| {
                        edit_custom_provider(s, &provider_id, &provider_name, tx)
                    })
                    .build(kit(p)),
            )
            .child(trailing)
    } else {
        row().child(trailing)
    };
    row()
        .key(format!("settings-provider-{}", pi.id))
        .w_full()
        .min_h(48.0)
        .py(10.0)
        .gap(16.0)
        .center_y()
        .hover_group_focus()
        .child(lead)
        .child(trailing)
}

pub(super) fn popular_row<H: SettingsHost + 'static>(p: &Pal, id: &str, name: &str) -> El {
    let mut main = row()
        .gap(8.0)
        .center_y()
        .child(text(name.to_owned()).font(NAME).color(p.text));
    if id == "opencode" || id == "opencode-go" {
        main = main.child(badge(p, t!("dialog.provider.tag.recommended")));
    }
    let copy = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .child(main)
        .children(note(id).map(|n| text(n).font(BODY).color(p.muted).wrap()));
    let open = id.to_owned();
    row()
        .key(format!("settings-popular-{id}"))
        .w_full()
        .py(16.0)
        .gap(16.0)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(8.0)
                .child(widgets::provider_mark(
                    id,
                    if id == "opencode" {
                        if p.dark { Color::WHITE } else { Color::BLACK }
                    } else {
                        p.icon
                    },
                ))
                .child(copy),
        )
        .child(
            button(t!("common.connect"), ButtonVariant::Neutral)
                .icon(&ic::PLUS)
                .on_press_tx(move |s: &mut H, tx: &mut Tx| {
                    open_connect_from_settings(s, Some(&open), tx)
                })
                .build(kit(p))
                .key(format!("settings-connect-{id}")),
        )
}

pub(super) fn account_menu<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    provider: &str,
    id: &str,
    name: &str,
    integration: Option<&Integration>,
) -> El {
    let accounts = integration.map(Integration::accounts).unwrap_or_default();
    let active = accounts.first().map(|a| (a.id.clone(), a.label.clone()));
    if let (
        Accounts::Renaming {
            provider: row,
            credential,
            field,
        },
        Some((active_id, _)),
    ) = (&s.settings_pages().accounts, &active)
        && row == provider
        && credential == active_id
    {
        return rune_kit::TextInput::new(field)
            .label(t!("settings.providers.account.name"))
            .width(Some(240.0))
            .spellcheck(s.settings().spellcheck)
            .dir(rune::Direction::Auto)
            .on_edit(|s: &mut H| s.settings_pages_mut().account_rename_field_mut())
            .on_submit(|s: &mut H, tx: &mut Tx| step_accounts(s, Event::Submit, tx))
            .on_key(|s: &mut H, ev: &KeyEvent, tx: &mut Tx| rename_key(s, ev, tx))
            .build(kit(p));
    }
    let label = active.as_ref().map(|a| a.1.clone()).unwrap_or_default();
    let accounts_anchor = format!("settings-provider-accounts-{provider}");
    let options_anchor = format!("settings-provider-options-{provider}");
    let accounts_open = s.popup().open_at(&accounts_anchor);
    let options_open = s.popup().open_at(&options_anchor);
    let account_list: Vec<(String, String)> = accounts
        .iter()
        .map(|a| (a.id.clone(), a.label.clone()))
        .collect();
    let add_id = id.to_owned();
    let provider_name = name.to_owned();
    let accounts_anchor_click = accounts_anchor.clone();
    let trigger = button(label.clone(), ButtonVariant::GhostMuted)
        .label_with(move |font, ink| {
            row()
                .gap(6.0)
                .center_y()
                .child(text(label.clone()).font(font).color(ink).truncate())
                .child(icon(&ic::CHEVRON_DOWN, 16.0).color(ink))
        })
        .expanded(accounts_open)
        .build(kit(p))
        .key(accounts_anchor.clone())
        .menu_button(accounts_anchor, move |s: &mut H, tx: &mut Tx| {
            let items = account_list.iter().enumerate().map(|(at, (cid, clabel))| {
                Item::new(format!("acct:{cid}"), clabel.clone()).checked(at == 0)
            });
            let menu = PopupMenu::new(t!("settings.providers.account.group"))
                .align(Align::End)
                .gap(6.0)
                .min_width(220.0)
                .group(t!("settings.providers.account.group"))
                .items(items)
                .separator()
                .item(Item::new("add", t!("settings.providers.account.add")).slot_icon(&ic::PLUS));
            let (account_list, add_id, provider_name) =
                (account_list.clone(), add_id.clone(), provider_name.clone());
            popup::open(
                s,
                menu,
                accounts_anchor_click.clone(),
                tx,
                move |s: &mut H, picked, tx| match picked {
                    Some("add") => add_account(s, &add_id, tx),
                    Some(raw) => {
                        if let Some(cid) = raw.strip_prefix("acct:")
                            && let Some((_, clabel)) = account_list.iter().find(|(id, _)| id == cid)
                        {
                            activate_account(s, cid, &provider_name, clabel, tx);
                        }
                    }
                    None => {}
                },
            );
        });
    let options_label = t!(
        "dialog.provider.accounts.options",
        account = active.as_ref().map(|a| a.1.as_str()).unwrap_or_default()
    );
    let (opt_provider, opt_name, opt_active, opt_last) = (
        provider.to_owned(),
        name.to_owned(),
        active.clone(),
        accounts.len() == 1,
    );
    let options_anchor_click = options_anchor.clone();
    let dots = el()
        .key(options_anchor.clone())
        .role("button")
        .label(options_label)
        .size(32.0, 32.0)
        .radius(6.0)
        .center()
        .focus_default(p)
        .fill(if options_open {
            p.pressed
        } else {
            Color::TRANSPARENT
        })
        .hover(if options_open { p.pressed } else { p.hover })
        .press(p.pressed)
        .menu_button(options_anchor, move |s: &mut H, tx: &mut Tx| {
            let Some((cid, clabel)) = opt_active.clone() else {
                return;
            };
            let menu = PopupMenu::new(t!("common.moreOptions"))
                .align(Align::End)
                .gap(6.0)
                .item(Item::new("rename", t!("common.rename")))
                .item(Item::new("remove", t!("dialog.provider.accounts.remove")));
            let (opt_provider, opt_name) = (opt_provider.clone(), opt_name.clone());
            popup::open(
                s,
                menu,
                options_anchor_click.clone(),
                tx,
                move |s: &mut H, picked, tx| match picked {
                    Some("rename") => step_accounts(
                        s,
                        Event::Rename {
                            provider: opt_provider.clone(),
                            credential: cid.clone(),
                            label: clabel.clone(),
                        },
                        tx,
                    ),
                    Some("remove") => step_accounts(
                        s,
                        Event::Ask(Removal::Account {
                            credential: cid.clone(),
                            provider: opt_name.clone(),
                            label: clabel.clone(),
                            last: opt_last,
                        }),
                        tx,
                    ),
                    _ => {}
                },
            );
        })
        .child(icon(&ic::OUTLINE_DOTS, 16.0).color(p.icon_muted));
    row()
        .key("settings-provider-account-actions")
        .gap(0.0)
        .center_y()
        .child(trigger)
        .child(dots)
}



