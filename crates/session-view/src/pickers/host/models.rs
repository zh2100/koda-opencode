use crate::pickers::{FAVORITES, FREE, Item, Model, Pickers, RECENT, search, workspace};

/// Groups `models` by provider id in the order each provider first appears.
fn group_by_provider<'a>(models: Vec<&'a Model>) -> Vec<(String, Vec<&'a Model>)> {
    let mut out: Vec<(String, Vec<&'a Model>)> = Vec::new();
    for m in models {
        match out.iter_mut().find(|(p, _)| *p == m.provider) {
            Some((_, list)) => list.push(m),
            None => out.push((m.provider.clone(), vec![m])),
        }
    }
    out
}

fn is_media_generation_model(model: &Model) -> bool {
    if model
        .outputs
        .iter()
        .any(|output| output == "image" || output == "video")
    {
        return true;
    }
    let identity = format!("{} {}", model.id, model.name).to_ascii_lowercase();
    [
        "gpt-image",
        "imagen",
        "dall-e",
        "dalle",
        "flux",
        "sora",
        "veo",
        "kling",
        "runway",
        "luma",
        "wan2",
    ]
    .iter()
    .any(|word| identity.contains(word))
}

/// The model list, as Desktop's (`packages/app/src/providers/models/picker-sections.ts`
/// `pickerSections`, `select-dialog.tsx`): with no search, Favorites then Recent lead it, each
/// only when it has a model (with their provider after the name), and their models leave their
/// provider's group, so none is listed twice. Console workspace providers list together at the
/// first managed provider's position (even when a search hides the workspace root). Free models
/// leave their provider for a group of their own, always last (both when browsing and searching).
///
/// A search lists what it finds, best first and ties by name as Desktop lists them, each
/// provider's models together: [`search::score`] finds a typo as well as a word (t1389).
///
/// With no search, each provider's shown models go by name and the providers in Desktop's
/// order (`select-dialog.tsx:85-98`, `:496`): its popular ones first, then the rest by name.
pub(super) fn model_items(pk: &Pickers) -> Vec<Item> {
    // Rows are grouped by the provider's id; the header says its name as sent.
    let item = |m: &Model, group: &str, heading: &str, note: bool| Item {
        key: m.key.clone(),
        label: m.name.clone(),
        group: group.to_owned(),
        heading: heading.to_owned(),
        note: if note { m.group.clone() } else { String::new() },
        free: m.free,
        latest: m.latest,
        workspace: None,
    };
    let searching = !pk.search.text.trim().is_empty();
    let (favorites, recent, raw_groups) = if searching {
        // A model's speeds are not rows of their own (`models.tsx` `listed`).
        let mut hits: Vec<(i64, &Model)> = pk
            .models
            .iter()
            .filter(|m| m.speed.is_none() && pk.visible(m) && !is_media_generation_model(m))
            .filter_map(|m| {
                let fields = [
                    m.name.as_str(),
                    m.group.as_str(),
                    m.provider.as_str(),
                    m.id.as_str(),
                ];
                search::score(&pk.search.text, &fields).map(|score| (score, m))
            })
            .collect();
        hits.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| newest_first(&a.1.name, &b.1.name))
        });
        (
            Vec::new(),
            Vec::new(),
            group_by_provider(hits.into_iter().map(|(_, m)| m).collect()),
        )
    } else {
        let prefs = &pk.prefs;
        // Hidden models stay out of Favorites and Recent (`picker-sections.ts`, `select-dialog.tsx`, `opencode#67756`).
        let find = |k: &String| {
            pk.models.iter().find(|m| {
                &m.key == k && m.speed.is_none() && pk.visible(m) && !is_media_generation_model(m)
            })
        };
        // Saved entries may name a model at any of its speeds; the lists show each model once
        // (`models.tsx` `recent`, `favorite`).
        let once = |keys: &[String]| {
            keys.iter()
                .map(|k| pk.standard_key(k))
                .fold(Vec::new(), |mut out: Vec<String>, k| {
                    if !out.contains(&k) {
                        out.push(k);
                    }
                    out
                })
        };
        let (favorites, recent) = (once(&prefs.favorites), once(&prefs.recent));
        let recent: Vec<&Model> = recent
            .iter()
            .filter(|k| !favorites.contains(k))
            .filter_map(find)
            .collect();
        let favorites: Vec<&Model> = favorites.iter().filter_map(find).collect();
        let lead = |m: &Model| favorites.iter().chain(&recent).any(|x| x.key == m.key);
        // A provider may list one model under two ids (an alias and its version, as Claude's
        // `opus` and `claude-opus-5-5`): the first listed stands for both, and none repeats a lead row.
        let named = |m: &Model, other: &Model| m.provider == other.provider && m.name == other.name;
        let mut rest: Vec<&Model> = Vec::new();
        for m in pk.models.iter().filter(|m| {
            m.speed.is_none() && pk.visible(m) && !is_media_generation_model(m) && !lead(m)
        }) {
            if !rest
                .iter()
                .chain(&favorites)
                .chain(&recent)
                .any(|x| named(m, x))
            {
                rest.push(m);
            }
        }
        rest.sort_by(|a, b| {
            provider_rank(a)
                .cmp(&provider_rank(b))
                .then_with(|| newest_first(&a.name, &b.name))
        });
        (favorites, recent, group_by_provider(rest))
    };
    let split = opencode_kit::model::split_free_models(raw_groups);
    let managed = pk.console_provider_ids();
    let first_managed = split
        .groups
        .iter()
        .position(|g| managed.contains(&g.category));
    let mut out: Vec<Item> = Vec::new();
    for m in &favorites {
        out.push(item(
            m,
            FAVORITES,
            opencode_i18n::t!("dialog.model.favorites"),
            true,
        ));
    }
    for m in &recent {
        out.push(item(
            m,
            RECENT,
            opencode_i18n::t!("dialog.model.recent"),
            true,
        ));
    }
    for (idx, group) in split.groups.iter().enumerate() {
        if !managed.contains(&group.category) {
            for m in &group.items {
                out.push(item(m, &m.provider, &m.group, false));
            }
            continue;
        }
        if Some(idx) != first_managed {
            continue;
        }
        for mg in split
            .groups
            .iter()
            .filter(|g| managed.contains(&g.category))
        {
            for m in &mg.items {
                out.push(item(m, &m.provider, &m.group, false));
            }
        }
    }
    if let Some(free) = split.free {
        let heading = opencode_i18n::t!("dialog.model.group.free");
        for m in free.items {
            out.push(item(m, FREE, heading, false));
        }
    }
    workspace::apply_workspace_grouping(pk, out)
}

/// Model names in order: families by name, each family's newest version first, so
/// "Opus 5.5" leads "Opus 5" and "Opus 4.8". Versions are runs of digits and dots.
pub(in super::super) fn newest_first(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    #[derive(PartialEq)]
    enum Tok {
        Text(String),
        Num(Vec<u64>),
    }
    fn toks(s: &str) -> Vec<Tok> {
        let mut out = Vec::new();
        let mut chars = s.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c.is_ascii_digit() {
                let mut run = String::new();
                while let Some(&d) = chars.peek() {
                    if !(d.is_ascii_digit() || d == '.') {
                        break;
                    }
                    run.push(d);
                    chars.next();
                }
                out.push(Tok::Num(
                    run.split('.')
                        .filter(|p| !p.is_empty())
                        .filter_map(|p| p.parse().ok())
                        .collect(),
                ));
            } else {
                let mut run = String::new();
                while let Some(&d) = chars.peek() {
                    if d.is_ascii_digit() {
                        break;
                    }
                    run.extend(d.to_lowercase());
                    chars.next();
                }
                out.push(Tok::Text(run));
            }
        }
        out
    }
    let (ta, tb) = (toks(a), toks(b));
    for (x, y) in ta.iter().zip(&tb) {
        let o = match (x, y) {
            (Tok::Text(x), Tok::Text(y)) => x.cmp(y),
            (Tok::Num(x), Tok::Num(y)) => y.cmp(x),
            (Tok::Num(_), Tok::Text(_)) => Ordering::Less,
            (Tok::Text(_), Tok::Num(_)) => Ordering::Greater,
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    ta.len()
        .cmp(&tb.len())
        .then_with(|| rune::text::compare_names(a, b))
}

/// Desktop's `popularProviders` (`providers/catalog/order.ts`), which lead the list in this order.
// `packages/app/src/providers/catalog/order.ts` (`opencode#66736`).
const POPULAR: [&str; 10] = [
    "opencode-go",
    "opencode",
    "google-ai-plan",
    "openai",
    "anthropic",
    "claude-agent",
    "github-copilot",
    "google",
    "openrouter",
    "vercel",
];
/// Where a model's provider goes: a popular one by its place, the rest after them by name.
pub(in super::super) fn provider_rank(m: &Model) -> (usize, String) {
    match POPULAR.iter().position(|p| *p == m.provider) {
        Some(at) => (at, String::new()),
        None => (POPULAR.len(), m.group.to_lowercase()),
    }
}
