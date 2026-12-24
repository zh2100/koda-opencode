//! Build identity environment variables.
//!
//! V2.0.1 uses the Koda-prefixed names for new build scripts. The previous
//! `OPENCODE_RUNE_*` names remain accepted so older release automation and
//! locally cached build commands continue to produce the same identity.

fn first_non_empty<'a>(canonical: Option<&'a str>, legacy: Option<&'a str>) -> Option<&'a str> {
    canonical.filter(|value| !value.is_empty()).or_else(|| legacy.filter(|value| !value.is_empty()))
}

pub fn version() -> Option<&'static str> {
    first_non_empty(option_env!("KODA_VERSION"), option_env!("OPENCODE_RUNE_VERSION"))
}

pub fn channel() -> Option<&'static str> {
    first_non_empty(option_env!("KODA_BUILD_CHANNEL"), option_env!("OPENCODE_RUNE_BUILD_CHANNEL"))
}

pub fn window_title() -> Option<&'static str> {
    first_non_empty(option_env!("KODA_WINDOW_TITLE"), option_env!("OPENCODE_RUNE_WINDOW_TITLE"))
}

pub fn bundle_id() -> Option<&'static str> {
    first_non_empty(option_env!("KODA_BUNDLE_ID"), option_env!("OPENCODE_RUNE_BUNDLE_ID"))
}

pub fn url_scheme() -> Option<&'static str> {
    first_non_empty(option_env!("KODA_URL_SCHEME"), option_env!("OPENCODE_RUNE_URL_SCHEME"))
}

pub fn build_commit() -> Option<&'static str> {
    first_non_empty(option_env!("KODA_COMMIT"), option_env!("OPENCODE_RUNE_COMMIT"))
}

/// Runtime environment lookup with the same canonical-first, legacy-fallback rule.
#[allow(clippy::disallowed_methods)]
pub fn runtime(name: &str) -> Option<String> {
    let legacy = match name {
        "KODA_VERSION" => "OPENCODE_RUNE_VERSION",
        "KODA_BUILD_CHANNEL" => "OPENCODE_RUNE_BUILD_CHANNEL",
        "KODA_WINDOW_TITLE" => "OPENCODE_RUNE_WINDOW_TITLE",
        "KODA_BUNDLE_ID" => "OPENCODE_RUNE_BUNDLE_ID",
        "KODA_URL_SCHEME" => "OPENCODE_RUNE_URL_SCHEME",
        "KODA_COMMIT" => "OPENCODE_RUNE_COMMIT",
        _ => return std::env::var(name).ok().filter(|value| !value.is_empty()),
    };
    std::env::var(name).ok().filter(|value| !value.is_empty()).or_else(|| std::env::var(legacy).ok().filter(|value| !value.is_empty()))
}
