//! Persistence for third-party providers.
//!
//! The bundled v2.6.6 service exposes configuration documents through `/api/config`, while its
//! experimental config patch intentionally omits provider fields. Local services therefore use
//! the returned global document path. Credentials stay in the service credential store.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use opencode_kit::client::Server;
use serde_json::{Map, Value, json};

/// Koda's image settings are kept in a sidecar because the bundled CLI (2.6.x)
/// normalizes unknown top-level keys out of `opencode.jsonc` when it starts.
/// Provider settings stay in the service document, while this app-owned file is
/// the durable source for the independent image-generation card.
const IMAGE_GENERATION_SIDECAR: &str = "koda-image-generation.json";

/// Configuration locations that belonged to the OpenCode client before the Koda migration.
/// Keep this list explicit so a release can audit every compatibility read and so a missing
/// `/api/config` response does not make an existing user configuration appear deleted.
const LEGACY_CONFIG_ENV_DIRS: &[&str] = &["OPENCODE_CONFIG_DIR", "APPDATA", "USERPROFILE", "HOME"];
const LEGACY_CONFIG_RELATIVE_DIRS: &[&str] = &["opencode", ".config/opencode"];
const CONFIG_FILE_NAMES: &[&str] = &["opencode.json", "opencode.jsonc"];

/// All config mutations go through one process-wide critical section. Provider and image
/// settings are saved by independent background jobs, and both use a read/modify/write cycle on
/// the same document. Without the lock, the slower job can commit an older snapshot and erase the
/// other job's change.
static CONFIG_WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug)]
struct CredentialMutation {
    created_id: Option<String>,
    previous: Option<Value>,
}

/// Saves a custom provider, its selected models, and its API key for a local service.
pub fn save_custom_provider(
    srv: &Server,
    provider_id: &str,
    name: &str,
    base_url: &str,
    api_key: &str,
    models: &[(String, String)],
) -> Result<(), String> {
    if !srv.is_local() {
        return Err("当前服务不是本机服务，无法修改提供商配置".to_owned());
    }

    let _guard = CONFIG_WRITE_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let path = config_path(srv)?;
    let original = fs::read_to_string(&path).unwrap_or_else(|_| "{}\n".to_owned());
    let mut document = parse_jsonc(&original)?;
    merge_provider(&mut document, provider_id, name, base_url, api_key, models)?;
    write_document(&path, &document, &original)?;

    let result = (|| {
        reload_location(srv)?;
        let credentials = save_credential(srv, provider_id, name, api_key)?;
        if let Err(error) = reload_location(srv).and_then(|()| verify_provider(srv, provider_id, models)) {
            rollback_credential(srv, &credentials);
            return Err(error);
        }
        Ok::<(), String>(())
    })();

    match result {
        Ok(_) => Ok(()),
        Err(error) => {
            restore_document(&path, &original).ok();
            reload_location(srv).ok();
            Err(error)
        }
    }
}

/// Reads the global image-generation settings from the local service config.
pub fn load_image_generation(srv: &Server) -> Result<Value, String> {
    let entries = get_config_entries(srv)?;
    let documents = entries
        .as_array()
        .ok_or_else(|| "服务返回的配置目录格式无效".to_owned())?;
    let config_path = if srv.is_local() { config_path(srv).ok() } else { None };
    if let Some(path) = config_path.as_deref()
        && let Some(config) = read_image_sidecar(path)
    {
        return Ok(config);
    }
    let from_api = documents
        .iter()
        .filter(|entry| entry["type"].as_str() == Some("document"))
        .filter_map(|entry| entry["info"]["image_generation"].as_object().map(|_| entry["info"]["image_generation"].clone()))
        .next_back();
    if let Some(config) = from_api {
        return Ok(config);
    }
    // koda-cli v2.6.6 omits unknown top-level fields from `/api/config`'s
    // normalized `info` object even though it keeps them in the JSONC document.
    // Read that local document as the fallback so a valid image setting does not
    // appear to disappear after reload.
    if srv.is_local() {
        let path = config_path.ok_or_else(|| "服务没有返回可读的全局配置路径".to_owned())?;
        let text = fs::read_to_string(path).map_err(|error| format!("读取全局配置失败: {error}"))?;
        let document = parse_jsonc(&text)?;
        if let Some(config) = document["image_generation"].as_object() {
            return Ok(Value::Object(config.clone()));
        }
    }
    Ok(json!({}))
}

/// Writes the global image-generation settings and reloads the local service.
pub fn save_image_generation(srv: &Server, config: &Value) -> Result<(), String> {
    if !srv.is_local() {
        return Err("当前服务不支持本地作图设置".to_owned());
    }
    if config["enabled"].as_bool().unwrap_or(false)
        && (config["model"].as_str().is_none_or(|value| value.trim().is_empty())
            || config["api"].as_str().is_none_or(|value| value.trim().is_empty()))
    {
        return Err("启用作图前必须选择作图模型并填写图片 API 类型".to_owned());
    }
    let _guard = CONFIG_WRITE_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let path = config_path(srv)?;
    let original = fs::read_to_string(&path).unwrap_or_else(|_| "{}\n".to_owned());
    let sidecar = read_sidecar_text(&path);
    let mut document = parse_jsonc(&original)?;
    let root = document
        .as_object_mut()
        .ok_or_else(|| "全局配置必须是 JSON 对象".to_owned())?;
    root.insert("image_generation".to_owned(), config.clone());
    write_document(&path, &document, &original)?;
    if let Err(error) = write_image_sidecar(&path, config) {
        restore_document(&path, &original).ok();
        restore_sidecar(&path, sidecar.as_deref()).ok();
        return Err(error);
    }
    if let Err(error) = reload_location(srv) {
        restore_document(&path, &original).ok();
        restore_sidecar(&path, sidecar.as_deref()).ok();
        reload_location(srv).ok();
        return Err(error);
    }
    Ok(())
}

fn sidecar_path(config_path: &Path) -> Result<PathBuf, String> {
    config_path
        .parent()
        .map(|parent| parent.join(IMAGE_GENERATION_SIDECAR))
        .ok_or_else(|| "配置路径没有父目录".to_owned())
}

fn read_sidecar_text(config_path: &Path) -> Option<String> {
    sidecar_path(config_path).ok().and_then(|path| fs::read_to_string(path).ok())
}

fn read_image_sidecar(config_path: &Path) -> Option<Value> {
    let text = read_sidecar_text(config_path)?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value.is_object().then_some(value)
}

fn write_image_sidecar(config_path: &Path, config: &Value) -> Result<(), String> {
    let path = sidecar_path(config_path)?;
    let parent = path.parent().ok_or_else(|| "图片配置路径没有父目录".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| format!("创建图片配置目录失败: {error}"))?;
    let temporary = path.with_file_name(format!(".{}.koda.tmp", IMAGE_GENERATION_SIDECAR));
    let serialized = serde_json::to_string_pretty(config).map_err(|error| format!("序列化图片配置失败: {error}"))?;
    let mut file = fs::File::create(&temporary).map_err(|error| format!("创建图片配置临时文件失败: {error}"))?;
    file.write_all(serialized.as_bytes()).map_err(|error| format!("写入图片配置失败: {error}"))?;
    file.write_all(b"\n").map_err(|error| format!("写入图片配置换行失败: {error}"))?;
    file.sync_all().map_err(|error| format!("刷新图片配置失败: {error}"))?;
    if path.exists() {
        fs::remove_file(&path).map_err(|error| format!("替换图片配置失败: {error}"))?;
    }
    fs::rename(&temporary, &path).map_err(|error| format!("提交图片配置失败: {error}"))
}

fn restore_sidecar(config_path: &Path, original: Option<&str>) -> Result<(), String> {
    let path = sidecar_path(config_path)?;
    match original {
        Some(text) => fs::write(path, text).map_err(|error| format!("恢复图片配置失败: {error}")),
        None => {
            fs::remove_file(path).ok();
            Ok(())
        }
    }
}

fn config_path(srv: &Server) -> Result<PathBuf, String> {
    if let Ok(entries) = get_config_entries(srv) {
        let documents = entries
            .as_array()
            .ok_or_else(|| "服务返回的配置目录格式无效".to_owned())?;
        let end = documents
            .iter()
            .position(|entry| entry["type"].as_str() == Some("directory"))
            .unwrap_or(documents.len());
        if let Some(path) = documents[..end].iter().rev().find_map(|entry| {
            if entry["type"].as_str() != Some("document") {
                return None;
            }
            let path = entry["path"].as_str()?;
            let file = Path::new(path).file_name()?.to_str()?;
            CONFIG_FILE_NAMES.contains(&file).then(|| PathBuf::from(path))
        }) {
            if path.is_absolute() {
                return Ok(path);
            }
        }
    }
    legacy_config_candidates()
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| "服务没有返回可写的全局 opencode.json 或 opencode.jsonc".to_owned())
}

/// Returns the old OpenCode global config files in migration order. The service-provided path is
/// always preferred by [`config_path`], while these candidates preserve old installs whose CLI
/// has not yet exposed `/api/config` during startup.
fn legacy_config_candidates() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for key in LEGACY_CONFIG_ENV_DIRS {
        let Some(value) = std::env::var_os(key).filter(|value| !value.is_empty()) else { continue };
        let root = PathBuf::from(value);
        if *key == "OPENCODE_CONFIG_DIR" {
            dirs.push(root);
        } else {
            for relative in LEGACY_CONFIG_RELATIVE_DIRS {
                dirs.push(root.join(relative));
            }
        }
    }
    let mut files = Vec::new();
    for dir in dirs {
        if dir.extension().is_some_and(|ext| ext == "json" || ext == "jsonc") {
            files.push(dir);
        } else {
            for name in CONFIG_FILE_NAMES {
                files.push(dir.join(name));
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

/// The desktop can reach the model catalog before the bundled CLI has opened
/// its HTTP listener. Treat connection refusal as a startup condition and poll
/// briefly so the first visit to Settings works like a later visit.
fn get_config_entries(srv: &Server) -> Result<Value, String> {
    let attempts = 20;
    let mut last = None;
    for attempt in 0..attempts {
        match srv.get("/api/config") {
            Ok(value) => return Ok(value),
            Err(error) => last = Some(format_wire_error(&error)),
        }
        if attempt + 1 < attempts {
            thread::sleep(Duration::from_millis(250));
        }
    }
    Err(last.unwrap_or_else(|| "读取服务配置失败".to_owned()))
}

fn merge_provider(
    document: &mut Value,
    provider_id: &str,
    name: &str,
    base_url: &str,
    api_key: &str,
    models: &[(String, String)],
) -> Result<(), String> {
    let root = document
        .as_object_mut()
        .ok_or_else(|| "全局配置必须是 JSON 对象".to_owned())?;
    let model_map = models
        .iter()
        // The v2 service only materializes configured models when the model
        // object carries its explicit ID. The map key alone is not sufficient
        // for `/api/model` after a location reload.
        .map(|(id, model_name)| (id.clone(), json!({ "id": id, "name": model_name })))
        .collect::<Map<_, _>>();
    let env = api_key
        .trim()
        .strip_prefix("{env:")
        .and_then(|value| value.strip_suffix('}'))
        .map(str::trim)
        .filter(|value| !value.is_empty());

    if root.contains_key("providers") && !root.contains_key("provider") {
        let providers = root
            .entry("providers")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| "providers 配置必须是 JSON 对象".to_owned())?;
        let mut value = json!({
            "name": name,
            "package": "@opencode/ai/providers/openai-compatible",
            "settings": { "baseURL": base_url },
            "models": model_map,
        });
        if let Some(env) = env {
            value["env"] = json!([env]);
        }
        providers.insert(provider_id.to_owned(), value);
    } else {
        let providers = root
            .entry("provider")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| "provider 配置必须是 JSON 对象".to_owned())?;
        let mut value = json!({
            "npm": "@ai-sdk/openai-compatible",
            "name": name,
            "options": { "baseURL": base_url },
            "models": model_map,
        });
        if let Some(env) = env {
            value["env"] = json!([env]);
        }
        providers.insert(provider_id.to_owned(), value);
    }
    Ok(())
}

fn save_credential(
    srv: &Server,
    provider_id: &str,
    name: &str,
    api_key: &str,
) -> Result<CredentialMutation, String> {
    let key = api_key.trim();
    if key.is_empty() || key.starts_with("{env:") {
        return Ok(CredentialMutation {
            created_id: None,
            previous: None,
        });
    }

    let previous = srv
        .get("/api/credential")
        .ok()
        .and_then(|value| value["data"].as_array().cloned())
        .and_then(|items| {
            items.into_iter().find(|item| {
                item["integrationID"].as_str() == Some(provider_id)
            })
        });
    if let Some(previous) = &previous {
        let id = previous["id"].as_str().ok_or_else(|| "已有凭据缺少 ID".to_owned())?;
        srv.write("DELETE", &format!("/api/credential/{id}"), None)
            .map_err(|error| format_wire_error(&error))?;
    }

    let body = json!({
        "integrationID": provider_id,
        "label": name,
        "value": { "type": "key", "key": key },
        "activate": true,
    });
    let response = srv.write("POST", "/api/credential", Some(body));
    match response {
        Ok(value) => Ok(CredentialMutation {
            created_id: value["data"]["id"].as_str().map(str::to_owned),
            previous,
        }),
        Err(error) => {
            restore_credential(srv, previous.as_ref());
            Err(format_wire_error(&error))
        }
    }
}

fn restore_credential(srv: &Server, previous: Option<&Value>) {
    let Some(previous) = previous else { return };
    let body = json!({
        "id": previous["id"],
        "integrationID": previous["integrationID"],
        "label": previous["label"],
        "value": previous["value"],
        "activate": previous["active"].as_bool().unwrap_or(true),
    });
    let _ = srv.write("POST", "/api/credential", Some(body));
}

fn rollback_credential(srv: &Server, mutation: &CredentialMutation) {
    if let Some(id) = &mutation.created_id {
        let _ = srv.write("DELETE", &format!("/api/credential/{id}"), None);
    }
    restore_credential(srv, mutation.previous.as_ref());
}

fn reload_location(srv: &Server) -> Result<(), String> {
    srv.write("POST", "/api/location/reload", None)
        .map(|_| ())
        .map_err(|error| format_wire_error(&error))
}

fn verify_provider(
    srv: &Server,
    provider_id: &str,
    models: &[(String, String)],
) -> Result<(), String> {
    // `/api/provider` describes the provider connection. The current CLI does
    // not include a `models` map there, so it cannot be used as the model
    // verification source. `/api/model` is the service's materialized model
    // directory and is the source of truth after a location reload.
    // The reload endpoint returns before the provider catalog has necessarily
    // finished rebuilding. Poll briefly so a valid model is not reported as
    // missing during that transition.
    let attempts = 20;
    let mut last_error = None;
    for attempt in 0..attempts {
        match srv.get("/api/model") {
            Ok(model_value) => match model_entries(&model_value) {
                Some(entries) => {
                    let missing = models.iter().find(|(model_id, _)| {
                        !entries.iter().any(|entry| {
                            let entry_provider = entry["providerID"]
                                .as_str()
                                .or_else(|| entry["providerId"].as_str())
                                .or_else(|| entry["provider_id"].as_str());
                            let entry_model = entry["id"]
                                .as_str()
                                .or_else(|| entry["modelID"].as_str())
                                .or_else(|| entry["modelId"].as_str());
                            entry_provider == Some(provider_id) && entry_model == Some(model_id.as_str())
                        })
                    });
                    if let Some((model_id, _)) = missing {
                        last_error = Some(format!("保存后服务目录中没有找到模型 {model_id}"));
                    } else {
                        return Ok(());
                    }
                }
                None => last_error = Some("服务返回的模型目录格式无效".to_owned()),
            },
            Err(error) => last_error = Some(format_wire_error(&error)),
        }
        if attempt + 1 < attempts {
            thread::sleep(Duration::from_millis(250));
        }
    }
    Err(last_error.unwrap_or_else(|| "服务没有返回模型目录".to_owned()))
}

/// Accept both the normal location response (`{ data: [...] }`) and the
/// unwrapped array/object forms returned by older local CLI builds.
fn model_entries(value: &Value) -> Option<Vec<&Value>> {
    let value = value.get("data").unwrap_or(value);
    if let Some(entries) = value.as_array() {
        return Some(entries.iter().collect());
    }
    value
        .as_object()
        .map(|entries| entries.values().collect())
}

fn write_document(path: &Path, document: &Value, original: &str) -> Result<(), String> {
    let parent = path.parent().ok_or_else(|| "配置路径没有父目录".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| format!("创建配置目录失败: {error}"))?;
    let backup = backup_path(path);
    if path.exists() {
        fs::copy(path, &backup).map_err(|error| format!("创建配置备份失败: {error}"))?;
    }
    let temporary = path.with_file_name(format!(".{}.koda.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("opencode.json")));
    let serialized = serde_json::to_string_pretty(document).map_err(|error| format!("序列化配置失败: {error}"))?;
    let comments = collect_jsonc_comments(original);
    let content = if comments.is_empty() {
        serialized
    } else {
        format!("{}\n{}", comments.join("\n"), serialized)
    };
    let write_result = (|| {
        let mut file = fs::File::create(&temporary).map_err(|error| format!("创建临时配置失败: {error}"))?;
        file.write_all(content.as_bytes()).map_err(|error| format!("写入临时配置失败: {error}"))?;
        file.write_all(b"\n").map_err(|error| format!("写入配置换行失败: {error}"))?;
        file.sync_all().map_err(|error| format!("刷新临时配置失败: {error}"))?;
        if path.exists() {
            fs::remove_file(path).map_err(|error| format!("替换旧配置失败: {error}"))?;
        }
        fs::rename(&temporary, path).map_err(|error| format!("提交配置失败: {error}"))
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temporary);
        if backup.exists() {
            let _ = fs::copy(&backup, path);
        }
    }
    write_result
}

fn restore_document(path: &Path, original: &str) -> Result<(), String> {
    let temporary = path.with_file_name(format!(".{}.koda.restore.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("opencode.json")));
    let mut file = fs::File::create(&temporary).map_err(|error| format!("创建恢复文件失败: {error}"))?;
    file.write_all(original.as_bytes()).map_err(|error| format!("写入恢复文件失败: {error}"))?;
    file.sync_all().map_err(|error| format!("刷新恢复文件失败: {error}"))?;
    if path.exists() {
        fs::remove_file(path).map_err(|error| format!("删除失败配置失败: {error}"))?;
    }
    fs::rename(&temporary, path).map_err(|error| format!("恢复配置失败: {error}"))
}

fn backup_path(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.koda.bak", path.display()))
}

fn parse_jsonc(text: &str) -> Result<Value, String> {
    let without_comments = strip_jsonc_comments(text);
    let without_trailing = strip_trailing_commas(&without_comments);
    serde_json::from_str(&without_trailing).map_err(|error| format!("配置文件格式无效: {error}"))
}

fn strip_jsonc_comments(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut string = false;
    let mut escaped = false;
    let mut line_comment = false;
    let mut block_comment = false;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if line_comment {
            if ch == '\n' {
                line_comment = false;
                out.push(ch);
            } else {
                out.push(' ');
            }
            i += 1;
            continue;
        }
        if block_comment {
            if ch == '*' && chars.get(i + 1) == Some(&'/') {
                block_comment = false;
                out.push(' ');
                out.push(' ');
                i += 2;
            } else {
                out.push(if ch == '\n' { '\n' } else { ' ' });
                i += 1;
            }
            continue;
        }
        if string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            string = true;
            out.push(ch);
        } else if ch == '/' && chars.get(i + 1) == Some(&'/') {
            line_comment = true;
            out.push(' ');
            out.push(' ');
            i += 2;
            continue;
        } else if ch == '/' && chars.get(i + 1) == Some(&'*') {
            block_comment = true;
            out.push(' ');
            out.push(' ');
            i += 2;
            continue;
        } else {
            out.push(ch);
        }
        i += 1;
    }
    out
}

fn collect_jsonc_comments(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut comments = Vec::new();
    let mut string = false;
    let mut escaped = false;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            string = true;
            i += 1;
            continue;
        }
        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            let start = i;
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            comments.push(chars[start..i].iter().collect());
            continue;
        }
        if ch == '/' && chars.get(i + 1) == Some(&'*') {
            let start = i;
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            comments.push(chars[start..i].iter().collect());
            continue;
        }
        i += 1;
    }
    comments
}

fn strip_trailing_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut string = false;
    let mut escaped = false;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            string = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == ',' {
            let mut next = i + 1;
            while next < chars.len() && chars[next].is_whitespace() {
                next += 1;
            }
            if matches!(chars.get(next), Some('}') | Some(']')) {
                i += 1;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn format_wire_error(error: &opencode_kit::wire_error::WireError) -> String {
    match &error.kind {
        opencode_kit::wire_error::WireKind::Status { message: Some(message), .. } if !message.is_empty() => message.clone(),
        _ => error.to_string(),
    }
}
