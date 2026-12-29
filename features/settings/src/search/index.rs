//! Settings search index construction.

use super::*;
use super::catalog::ROWS;

/// Every entry: the pages, then each page's rows, the plugins', the server and its projects.
pub fn index(s: &dyn SettingsHost) -> Vec<Entry> {
    let mut out = Vec::new();
    for page in crate::shell::groups(s).into_iter().flatten() {
        let label = crate::shell::label(s, &page);
        let keywords = match page {
            Page::Shortcuts => "keybind keyboard hotkey",
            Page::About => "koda version license notices github source support zh2100 开源地址 技术支持 第三方声明",
            Page::Experimental => "experiments preview beta",
            Page::Worktrees => "workspaces disk usage cleanup delete",
            Page::Providers => "connect api key credentials",
            Page::Models => "model picker visibility",
            _ => "",
        };
        out.push(entry(&page, &label, &label, None, keywords, "", true));
    }
    let mut add = |page: Page,
                   target: &str,
                   title: opencode_i18n::Key,
                   section: Option<opencode_i18n::Key>,
                   description: Option<opencode_i18n::Key>,
                   keywords: &str| {
        let text = |key: opencode_i18n::Key| opencode_i18n::I18N.text(key);
        let where_ = match (&page, section) {
            (Page::General, s) => format!(
                "{} / {}",
                Page::General.label(),
                s.map_or(t!("settings.general.section.general"), text)
            ),
            (_, Some(s)) => text(s).to_owned(),
            _ => page.label().to_owned(),
        };
        let mut e = entry(
            &page,
            text(title),
            &where_,
            Some(target),
            keywords,
            description.map_or("", text),
            false,
        );
        e.id = format!("{}:{target}", page.id());
        out.push(e);
    };
    // A server's own rows are indexed only for the server its pages show, while they can load
    // (`canIndexServerSettings`).
    let servers = pages::servers::inventory::list(s);
    let selected = servers
        .iter()
        .find(|x| x.key == s.settings_pages().server.key)
        .or_else(|| servers.first())
        .cloned()
        .unwrap_or_else(pages::servers::inventory::fallback_own);
    for (page, target, title, section, description, keywords) in ROWS {
        if matches!(page, Page::Servers | Page::Models) && !selected.availability.can_index() {
            continue;
        }
        if s.settings().question_composer() && *target == "settings-question-submit-key" {
            continue;
        }
        add(
            page.clone(),
            target,
            *title,
            *section,
            *description,
            keywords,
        );
    }
    if cfg!(target_os = "macos") {
        add(
            Page::General,
            "terminal-option-meta",
            key!("rune.settings.general.row.terminalOptionMeta.title"),
            None,
            None,
            "terminal option alt meta esc keyboard",
        );
    }
    if cfg!(windows) {
        add(
            Page::General,
            "terminal-marks-pwsh",
            key!("rune.settings.general.row.terminalMarks.search"),
            None,
            None,
            "terminal shell integration prompt marks osc 133 powershell pwsh cmd git bash wsl",
        );
    }
    add(
        Page::General,
        "terminal-placement",
        key!("rune.settings.general.row.terminalPlacement.title"),
        None,
        Some(key!(
            "rune.settings.general.row.terminalPlacement.description"
        )),
        "terminal dock side bottom",
    );
    add(
        Page::Experimental,
        "record-glitches",
        key!("rune.settings.developer.rewind.title"),
        Some(key!("rune.settings.developer.title")),
        None,
        "glitch record frames developer",
    );
    for (tab, id, title, keywords) in [
        (
            ExtensionsTab::Mcps,
            "mcps",
            t!("settings.extensions.tab.mcps"),
            "model context protocol tools",
        ),
        (
            ExtensionsTab::Plugins,
            "plugins",
            t!("settings.extensions.tab.plugins"),
            "extension gui built-in",
        ),
        (
            ExtensionsTab::Skills,
            "skills",
            t!("settings.extensions.tab.skills"),
            "",
        ),
    ] {
        let mut e = entry(
            &Page::Extensions,
            title,
            Page::Extensions.label(),
            None,
            keywords,
            "",
            false,
        );
        e.id = format!("extensions:{id}");
        e.subtab = Some(tab);
        out.push(e);
    }
    for b in keymap::all().iter().filter(|b| b.listed) {
        let mut e = entry(
            &Page::Shortcuts,
            &b.title(),
            Page::Shortcuts.label(),
            Some(&format!("shortcut-{}", b.id)),
            "shortcut keybind",
            "",
            false,
        );
        e.id = format!("shortcut:{}", b.id);
        out.push(e);
    }
    plugin_entries(s, &mut out);
    let multiple = servers.len() > 1;
    for e in out
        .iter_mut()
        .filter(|e| e.page.per_server() || e.target.as_deref() == Some("settings-shell"))
    {
        if multiple {
            e.owner = selected.name.clone();
            e.server = Some(selected.key.clone());
        }
    }
    for server in &servers {
        out.push(Entry {
            id: format!("server:{}", server.key),
            title: server.name.clone(),
            where_: t!("settings.server.section.connection").into(),
            owner: t!("settings.tab.servers").into(),
            entity: true,
            server: multiple.then(|| server.key.clone()),
            ..entry(&Page::Servers, "", "", None, "", "", false)
        });
    }
    // The projects of the server the pages show, once the window has read them.
    if selected.availability.can_index() && s.active_server_key() == selected.key {
        for project in s.projects() {
            let name = pages::projects::name(project);
            out.push(Entry {
                id: format!("project:{}:{}", selected.key, project.directory),
                title: name,
                where_: t!("settings.tab.projects").into(),
                owner: selected.name.clone(),
                entity: true,
                project: Some(project.directory.clone()),
                target: Some(format!("project-{}", project.directory)),
                server: multiple.then(|| selected.key.clone()),
                ..entry(&Page::Projects, "", "", None, "", "", false)
            });
        }
    }
    out
}

fn entry(
    page: &Page,
    title: &str,
    where_: &str,
    target: Option<&str>,
    keywords: &str,
    description: &str,
    top: bool,
) -> Entry {
    Entry {
        id: format!("{}:{}:{title}", page.id(), target.unwrap_or_default()),
        title: title.to_owned(),
        description: description.to_owned(),
        keywords: keywords.to_owned(),
        owner: String::new(),
        where_: where_.to_owned(),
        page: page.clone(),
        target: target.map(str::to_owned),
        subtab: None,
        top,
        entity: false,
        project: None,
        icon: page.icon(),
        server: None,
    }
}

/// What plugins declare: their manifests' `[[settings_search]]` rows (known before they load),
/// their settings rows (Extensions › Plugins) and their pages' entries.
fn plugin_entries(s: &dyn SettingsHost, out: &mut Vec<Entry>) {
    for e in s.plugin_search_entries() {
        let (page, where_) = match e.page.as_str() {
            "general" => (
                Page::General,
                format!("{} / {}", Page::General.label(), e.owner),
            ),
            "plugins" => (Page::Extensions, Page::Extensions.label().to_owned()),
            "servers" => (Page::Servers, Page::Servers.label().to_owned()),
            id => {
                let (key, title) = s.resolve_plugin_page(id);
                (Page::Plugin(key), title.unwrap_or_else(|| e.owner.clone()))
            }
        };
        let top = matches!(page, Page::Plugin(_)) && e.id == e.page;
        let mut x = entry(
            &page,
            &e.title,
            &where_,
            (!top).then_some(e.id.as_str()),
            &e.keywords,
            &e.description,
            top,
        );
        x.id = format!("plugin:{}:{}", e.owner, e.id);
        out.push(x);
    }
}
