//! Off-thread server jobs scheduled by Settings pages (`SettingsJob`, `SettingsRequest`,
//! `SettingsReply`) and applied back on the UI thread via [`apply_reply`].

use std::time::Duration;

use opencode_i18n::t;
use opencode_kit::client::{PluginEndpoint, Server};
use opencode_kit::integration::location_query;
use opencode_kit::model::{
    ConsoleMcp, PluginInfo, Project, SkillInfo, console_mcps, parse_project, plugin_labels,
};
use opencode_kit::servers::ServerKey;
use opencode_kit::wire_error::{WireError, WireKind};
use opencode_search::query::percent_encode;
use rune::Tx;
use serde_json::{Value, json};

use crate::host::SettingsHost;
use crate::pages::extensions;
use crate::pages::models_title::extract_global_title_model;
use crate::pages::plugin_update;
use crate::pages::project::Field as ProjectField;
use crate::pages::project_extensions::{Lsp, SkillPairs, configured_lsps_entries};
use crate::pages::servers::global_shell;
use crate::pages::worktrees::{self, Inspection, Skip, Target};
use crate::provider_persistence;

/// Background server request dispatched by [`SettingsHost::spawn_job`].
#[derive(Clone, Debug)]
pub enum SettingsJob {
    /// Run `request` against the window's active server.
    ActiveServer(SettingsRequest),
    /// Run `request` against a specific server identified by `server`.
    ForServer {
        server: ServerKey,
        request: SettingsRequest,
    },
}

/// Off-thread server work executed by [`execute_request`].
#[derive(Clone, Debug)]
pub enum SettingsRequest {
    LoadExtensions {
        server: ServerKey,
        active_dir: Option<String>,
    },
    ReloadPlugins {
        server: ServerKey,
    },
    ReloadSkills {
        server: ServerKey,
    },
    ReloadConsoleSources {
        server: ServerKey,
        active_dir: Option<String>,
    },
    CheckPluginUpdates {
        server: ServerKey,
        attempt: u64,
    },
    UpdatePlugin {
        server: ServerKey,
        id: u64,
        target: String,
    },
    LoadProjectExtensions {
        dir: String,
    },
    CheckProjectLocation {
        dir: String,
    },
    PatchProject {
        id: String,
        field: ProjectField,
        body: Value,
    },
    RenameProject {
        id: String,
        name: String,
    },
    DisconnectProvider {
        id: String,
        name: String,
    },
    ActivateAccount {
        credential: String,
        provider: String,
        label: String,
    },
    RemoveAccount {
        credential: String,
        provider: String,
        label: String,
    },
    RenameAccount {
        credential: String,
        label: String,
    },
    SaveCustomProvider {
        provider_id: String,
        name: String,
        base_url: String,
        api_key: String,
        models: Vec<(String, String)>,
    },
    FetchCustomProviderModels {
        provider_id: Option<String>,
        base_url: String,
        api_key: String,
    },
    LoadServerShells {
        key: ServerKey,
    },
    SetServerShell {
        key: ServerKey,
        value: String,
        previous: String,
    },
    LoadTitleModel {
        key: ServerKey,
    },
    SetTitleModel {
        key: ServerKey,
        value: String,
        previous: String,
    },
    LoadImageGeneration {
        key: ServerKey,
    },
    SetImageGeneration {
        key: ServerKey,
        config: Value,
    },
    InspectWorktree {
        attempt: u64,
        directory: String,
        project_worktree: String,
        active: Option<String>,
        linked: bool,
    },
    DeleteWorktree {
        attempt: u64,
        target: Target,
        force: bool,
        active: Option<String>,
        linked: bool,
    },
}

/// Outcome of `POST /api/plugin/check`.
#[derive(Clone, Debug)]
pub enum PluginCheckResult {
    Supported(Vec<PluginInfo>),
    Unsupported,
    Failed(String),
}

/// Outcome of `POST /api/plugin/update`.
#[derive(Clone, Debug)]
pub enum PluginUpdateResult {
    Succeeded,
    Unsupported,
    Failed(String),
}

/// Result of a [`SettingsRequest`], applied on the UI thread by [`apply_reply`].
#[derive(Clone, Debug)]
pub enum SettingsReply {
    ExtensionsLoaded {
        server: ServerKey,
        plugins: Result<Vec<PluginInfo>, ()>,
        skills: Option<Vec<SkillInfo>>,
        sources: Result<Vec<ConsoleMcp>, ()>,
    },
    PluginsReloaded {
        server: ServerKey,
        plugins: Result<Vec<PluginInfo>, ()>,
    },
    SkillsReloaded {
        server: ServerKey,
        skills: Option<Vec<SkillInfo>>,
    },
    ConsoleSourcesReloaded {
        server: ServerKey,
        sources: Result<Vec<ConsoleMcp>, ()>,
    },
    PluginCheckSettled {
        server: ServerKey,
        attempt: u64,
        result: PluginCheckResult,
    },
    PluginUpdateSettled {
        server: ServerKey,
        id: u64,
        result: PluginUpdateResult,
    },
    ProjectExtensionsLoaded {
        dir: String,
        plugins: Result<(Vec<String>, Vec<String>), ()>,
        skills: Option<SkillPairs>,
        sources: Result<Vec<ConsoleMcp>, ()>,
        lsps: Result<(bool, Vec<Lsp>), ()>,
    },
    ProjectLocationChecked {
        dir: String,
        /// `Some(true)` only on server-reported `LocationNotFoundError`; `None` leaves prior state intact.
        missing: Option<bool>,
    },
    ProjectPatched {
        field: ProjectField,
        updated: Option<Project>,
    },
    ProjectRenamed {
        result: Result<Option<Project>, WireError>,
    },
    ProviderDisconnected {
        name: String,
        result: Result<(), String>,
    },
    AccountWriteSettled {
        title: String,
        description: String,
        result: Result<(), String>,
    },
    CustomProviderSaved {
        provider_id: String,
        models: Vec<String>,
        result: Result<(), String>,
    },
    CustomProviderModels {
        models: Result<Vec<(String, String)>, String>,
    },
    ServerShellsLoaded {
        key: ServerKey,
        list: Option<Vec<(String, String, bool)>>,
        current: Option<String>,
    },
    ServerShellSaved {
        key: ServerKey,
        previous: String,
        failed: Option<WireError>,
    },
    TitleModelLoaded {
        key: ServerKey,
        current: Option<String>,
    },
    TitleModelSaved {
        key: ServerKey,
        previous: String,
        failed: Option<WireError>,
    },
    ImageGenerationLoaded {
        key: ServerKey,
        config: Result<Value, String>,
    },
    ImageGenerationSaved {
        key: ServerKey,
        result: Result<(), String>,
    },
    WorktreeInspected {
        attempt: u64,
        inspection: Option<Inspection>,
    },
    WorktreeDeleted {
        attempt: u64,
        target: Target,
        result: Result<(), Skip>,
    },
}

fn format_wire_error(err: &WireError) -> String {
    match &err.kind {
        WireKind::Status {
            message: Some(m), ..
        } if !m.is_empty() => m.clone(),
        _ => err.to_string(),
    }
}

fn load_plugins(srv: &Server, dir: Option<&str>) -> Result<Vec<PluginInfo>, ()> {
    match srv.list_plugins(dir) {
        Ok(PluginEndpoint::Supported(list)) => Ok(list),
        Ok(PluginEndpoint::Unsupported) => Ok(Vec::new()),
        Err(_) => Err(()),
    }
}

fn load_console_sources(srv: &Server, active_dir: Option<&str>) -> Result<Vec<ConsoleMcp>, ()> {
    let entries = match srv.config_entries(None) {
        Ok(PluginEndpoint::Supported(entries)) => entries,
        Ok(PluginEndpoint::Unsupported) => return Ok(Vec::new()),
        Err(_) => return Err(()),
    };
    let active = match active_dir.filter(|d| !d.is_empty()) {
        Some(dir) => match srv.config_entries(Some(dir)) {
            Ok(PluginEndpoint::Supported(a)) => Some(a),
            Ok(PluginEndpoint::Unsupported) => None,
            Err(_) => return Err(()),
        },
        None => None,
    };
    Ok(console_mcps(&entries, active.as_deref()))
}

fn fetch_custom_provider_models(
    srv: &Server,
    provider_id: Option<&str>,
    base_url: &str,
    api_key: &str,
) -> Result<Vec<(String, String)>, String> {
    // Editing never puts the stored key back into the form. Reuse it only for
    // the background model request when the user leaves the secure field blank.
    let stored_key = (api_key.trim().is_empty())
        .then(|| provider_id.and_then(|id| stored_credential_key(srv, id)))
        .flatten()
        .unwrap_or_default();
    let api_key = if api_key.trim().is_empty() {
        stored_key.as_str()
    } else {
        api_key
    };
    let endpoint = if base_url.trim_end_matches('/').ends_with("/models") {
        base_url.trim_end_matches('/').to_owned()
    } else {
        format!("{}/models", base_url.trim_end_matches('/'))
    };
    let agent: ureq::Agent = net_trust::agent_config_for(&endpoint)
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    let mut request = agent.get(&endpoint);
    if !api_key.trim().is_empty() {
        request = request.header("Authorization", &format!("Bearer {}", api_key.trim()));
    }
    let mut response = request.call().map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
        let detail = if api_key.trim().is_empty() {
            body.chars().take(240).collect::<String>()
        } else {
            body.replace(api_key.trim(), "[redacted]")
                .chars()
                .take(240)
                .collect::<String>()
        };
        return Err(format!(
            "HTTP {status}: {detail}"
        ));
    }
    let value: Value =
        serde_json::from_str(&body).map_err(|e| format!("Invalid model response: {e}"))?;
    let entries = value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.get("models").and_then(Value::as_array))
        .or_else(|| value.as_array())
        .ok_or_else(|| "Model response has no data array".to_owned())?;
    let mut models = Vec::new();
    for entry in entries {
        let id = entry
            .as_str()
            .or_else(|| entry.get("id").and_then(Value::as_str));
        let Some(id) = id.filter(|id| !id.trim().is_empty()) else {
            continue;
        };
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(id);
        models.push((id.to_owned(), name.to_owned()));
    }
    if models.is_empty() {
        return Err("The provider returned no models".to_owned());
    }
    models.sort_by(|a, b| a.0.cmp(&b.0));
    models.dedup_by(|a, b| a.0 == b.0);
    Ok(models)
}

fn stored_credential_key(srv: &Server, provider_id: &str) -> Option<String> {
    let value = srv.get("/api/credential").ok()?;
    let items = value["data"].as_array().or_else(|| value.as_array())?;
    items
        .iter()
        .find(|item| item["integrationID"].as_str() == Some(provider_id))
        .and_then(|item| item["value"]["key"].as_str().or_else(|| item["key"].as_str()))
        .filter(|key| !key.trim().is_empty())
        .map(str::to_owned)
}

/// Executes a [`SettingsRequest`] off the UI thread against `srv`.
mod runtime;
pub use runtime::{apply_reply, execute_request};
