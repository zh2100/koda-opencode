//! Project settings visual components.

use super::*;

pub(super) fn inline_code_pad_size(font: TextStyle, pad: f32) -> f32 {
    thread_local! {
        static CACHE: std::cell::Cell<(u64, f32)> = const { std::cell::Cell::new((u64::MAX, 0.0)) };
    }
    let epoch = rune::text::font_epoch();
    let cached = CACHE.get();
    if cached.0 == epoch {
        return cached.1;
    }
    let probe = INLINE_CODE_PAD.repeat(64);
    let wide = |size: f32| {
        (rune::text::measure(&probe, &[], TextStyle { size, ..font }, None).0 / 64.0).max(0.1)
    };
    let first = font.size * pad / wide(font.size);
    let size = first * pad / wide(first);
    CACHE.set((epoch, size));
    size
}

/// Desktop's avatar colours, in its order (`PROJECT_AVATAR_VARIANTS`).
const COLORS: [&str; 9] = [
    "orange", "yellow", "cyan", "green", "red", "pink", "blue", "purple", "gray",
];

pub(super) fn color_name(name: &str) -> &'static str {
    match name {
        "orange" => t!("common.color.orange"),
        "yellow" => t!("common.color.yellow"),
        "cyan" => t!("common.color.cyan"),
        "green" => t!("common.color.green"),
        "red" => t!("common.color.red"),
        "pink" => t!("common.color.pink"),
        "blue" => t!("common.color.blue"),
        "purple" => t!("common.color.purple"),
        _ => t!("common.color.gray"),
    }
}

pub(super) fn variant(color: &str) -> usize {
    let color = match color {
        "mint" => "cyan",
        "lime" => "green",
        c => c,
    };
    COLORS.iter().position(|c| *c == color).unwrap_or(8)
}

pub(super) fn tile(p: &Pal, letter: &str, v: usize, size: f32, font: f32) -> El {
    let (bg, ring) = p.avatars[v];
    // `project-avatar.css:24-26`: top-to-bottom `alpha-light-16` sheen applies to all 9 colour
    // variants including `gray` (`v == 8`).
    let t = el()
        .size(size, size)
        .radius(6.0)
        .fill(bg)
        .gradient(
            Color::WHITE.alpha(0x29 as f32 / 255.0),
            Color::WHITE.alpha(0.0),
        )
        .box_shadow(Pal::ring_in(ring))
        .center();
    if letter.is_empty() {
        return t;
    }
    t.child(
        text(letter.to_uppercase())
            .font(TextStyle::new(font, 530.0).lh(font).tracking(0.05))
            .color(p.avatar_fg),
    )
}

pub(super) fn avatar(s: &dyn SettingsHost, p: &Pal, x: &Project) -> El {
    if x.icon.source(&x.id).is_some() {
        return s.project_avatar_image(p, x, 32.0);
    }
    let name = super::super::projects::name(x);
    tile(
        p,
        name.chars()
            .next()
            .map(String::from)
            .as_deref()
            .unwrap_or(""),
        variant(&x.icon.color),
        32.0,
        16.0,
    )
}

/// `ProjectFolderMissing` (`project-folder-missing.tsx`, `project.css:105-140`): shown at the
/// top of Project › General and Project › Extensions when the project's folder is gone on disk.
pub fn folder_missing(p: &Pal, dir: &str) -> El {
    let copy = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(t!("project.settings.folderMissing.title"))
                .font(TITLE)
                .color(p.text)
                .wrap(),
        )
        .child(
            text(dir.to_owned())
                .font(HINT_CODE)
                .color(p.muted)
                .wrap_anywhere(),
        )
        .child(
            text(t!("project.settings.folderMissing.description"))
                .font(COPY)
                .color(p.muted)
                .wrap(),
        );
    row()
        .key("project-settings-folder-missing")
        .role("status")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .items_start()
        .radius(8.0)
        .fill(p.layer1)
        .box_shadow(Pal::ring_in(p.border_muted))
        .child(icon(&ic::WARNING, 16.0).color(p.warning))
        .child(copy)
}

pub(super) fn general<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal, x: &Project) -> El {
    let st = &s.settings_pages().project;
    let name = super::super::projects::name(x);
    let folder = super::super::projects::folder_name(&x.directory);
    let failed = |f: Field| st.failed.contains(&f);
    let all_servers = super::super::servers::inventory::list(s);
    let server_link = (all_servers.len() > 1).then(|| {
        let server_name = super::super::servers::inventory::selected(s).name;
        col()
            .key("project-settings-server-link")
            .role("button")
            .label(server_name.clone())
            .self_start()
            .radius(4.0)
            .focus_default(p)
            .hover_group_focus()
            .on_press_tx(|s: &mut H, tx: &mut Tx| super::super::open_page(s, Page::Servers, tx))
            .child(
                text(server_name)
                    .font(super::super::NAME_REGULAR)
                    .color(p.muted)
                    .group_color(p.text)
                    .truncate(),
            )
            .child(
                el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(1.0)
                    .fill(p.text)
                    .group_opacity(0.0, 1.0),
            )
    });
    let title_block = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(4.0)
        .child(text(name).font(super::TITLE).color(p.text).truncate())
        .children(server_link);
    let head = row()
        .key("settings-tab-header")
        .w_full()
        .min_h(32.0)
        .gap(16.0)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(12.0)
                .center_y()
                .child(avatar(s, p, x))
                .child(title_block),
        )
        .child(options(s, p, x, "settings-project-options", 28.0));
    let name_field = col()
        .items_end()
        .gap(6.0)
        .child(
            rune_kit::TextInput::new(&st.name)
                .placeholder(folder)
                .label(t!("project.settings.name.title"))
                // `.project-settings-name { width: min(280px, 100%); }` inside `width: auto`
                // `[data-slot="settings-row-control"]` resolves to the `<input>`'s intrinsic width (195 px at 1x).
                .width(if crate::rows_wrap() {
                    None
                } else {
                    Some(195.0)
                })
                .spellcheck(s.settings().spellcheck)
                .text_style(super::super::NAME_REGULAR)
                .height(28.0)
                .invalid(failed(Field::Name))
                .on_edit(|s: &mut H| &mut s.settings_pages_mut().project.name)
                .build(kit(p))
                .key("settings-project-name-input"),
        )
        .children(failed(Field::Name).then(|| save_failed::<H>(p, Field::Name)));
    let mut rows = vec![
        (
            "settings-project-name",
            setting(
                p,
                "settings-project-name",
                t!("project.settings.name.title"),
                t!("project.settings.name.description"),
                name_field,
            ),
        ),
        (
            "settings-project-icon",
            setting(
                p,
                "settings-project-icon",
                t!("dialog.project.edit.icon"),
                t!("project.settings.icon.description"),
                icon_button(s, p, x),
            ),
        ),
    ];
    if x.icon.override_url.is_empty() {
        rows.push((
            "settings-project-color",
            setting(
                p,
                "settings-project-color",
                t!("dialog.project.edit.color"),
                t!("project.settings.color.description"),
                colors::<H>(p, x),
            ),
        ));
    }
    rows.push((
        "settings-project-auto-accept-permissions",
        setting(
            p,
            "settings-project-auto-accept-permissions",
            t!("command.permissions.autoaccept.enable"),
            t!("project.settings.autoAccept.description"),
            auto_accept(s, p, x),
        ),
    ));
    rows.push(("settings-project-startup", startup(s, p)));
    let card = list(p, "settings-project-list", super::super::rows(s, p, 20.0, rows));
    let body = col()
        .w_full()
        .gap(16.0)
        .children(st.missing.then(|| folder_missing(p, &x.directory)))
        .child(card);
    page(p, "settings-project-page", head, body)
}

/// `ProjectOptions`: Add project when it isn't in use, Edit and Rename where `row` offers them,
/// Reveal in the file manager, and Clear notifications for one in use.
pub fn options<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    x: &Project,
    key: &str,
    size: f32,
) -> El {
    options_with(s, p, x, key, size, false)
}

pub(super) fn build_options_menu(s: &dyn SettingsHost, used: bool, unread: bool, row_menu: bool) -> Menu {
    Menu::new(t!("rune.settings.project.menu"))
        .align(rune::Align::End)
        .gap(4.0)
        .items((!used).then(|| Item::new("add", t!("home.project.add"))))
        .items(row_menu.then(|| Item::new("edit", t!("common.edit"))))
        .items(row_menu.then(|| Item::new("rename", t!("common.rename"))))
        .item(Item::new("reveal", s.reveal_label()))
        .items(
            used.then(|| {
                Item::new("clear", t!("sidebar.project.clearNotifications")).enabled(unread)
            }),
        )
        .hug()
}

pub(super) fn handle_option_pick(
    s: &mut dyn SettingsHost,
    picked: Option<&str>,
    dir: &str,
    id: &str,
    tx: &mut Tx,
) {
    match picked {
        Some("add") => {
            tx.instant();
            s.touch_project(id);
        }
        Some("edit") => super::super::open_page(s, Page::Project(dir.to_owned(), Tab::General), tx),
        Some("rename") => {
            tx.instant();
            let name = s
                .projects()
                .iter()
                .find(|p| p.id == id)
                .map(super::super::projects::name)
                .unwrap_or_default();
            let st = &mut s.settings_pages_mut().project;
            st.renaming = Some(dir.to_owned());
            st.rename = TextEdit::new(&name);
            let end = st.rename.text.len();
            st.rename.set_selection(0, end);
            st.rename.focused = true;
        }
        Some("reveal") => {
            if let Err(e) = s.reveal_path(dir) {
                if e == "Path doesn't exist" {
                    let name = s
                        .projects()
                        .iter()
                        .find(|p| p.id == id)
                        .map(|p| p.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| opencode_kit::path::basename(dir).to_owned());
                    s.toast_fail(
                        t!("home.project.missing.title").into(),
                        t!("home.project.missing.description", name = name),
                    );
                } else {
                    s.toast_fail(t!("common.requestFailed").into(), e);
                }
            }
        }
        Some("clear") => {
            if let Some(x) = s.projects().iter().find(|p| p.directory == dir).cloned() {
                s.clear_project_notifications(&x, tx);
            }
        }
        _ => {}
    }
}

pub fn options_with<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    x: &Project,
    key: &str,
    size: f32,
    row_menu: bool,
) -> El {
    let (dir, id) = (x.directory.clone(), x.id.clone());
    let used = s.used_projects().iter().any(|u| u.id == x.id);
    let unread = used && s.project_has_unread(x);
    let anchor = key.to_owned();
    let open = s.popup().open_at(&anchor);
    row()
        .key(key.to_owned())
        .role("button")
        .label_static(t!("common.moreOptions"))
        .expanded(open)
        .size(size, size)
        .center()
        .radius(if size > 24.0 { 6.0 } else { 4.0 })
        .focus_default(p)
        .fill(if open { p.pressed } else { Color::TRANSPARENT })
        .hover(if open { p.pressed } else { p.hover })
        .press(p.pressed)
        .menu_button(anchor.clone(), move |s: &mut H, tx: &mut Tx| {
            let menu = build_options_menu(s, used, unread, row_menu);
            let (dir, id) = (dir.clone(), id.clone());
            popup::open(s, menu, anchor.clone(), tx, move |s: &mut H, picked, tx| {
                handle_option_pick(s, picked, &dir, &id, tx)
            });
        })
        .child(icon(&ic::OUTLINE_DOTS, 16.0).color(p.icon_muted))
}





