//! Desktop-side image generation for the legacy `generate_image` Code Mode tool.
//!
//! The bundled service predates OpenCode's independent `image_generation` tool and routes
//! `generate_image` to a fixed provider.  Koda owns the image settings, so the client MCP
//! endpoint handles that legacy tool and uses the selected provider directly.  The request is
//! deliberately single-shot.  A failed provider response is returned to the model and is never
//! retried or replaced with another model.  The request and receipt rules follow the official
//! implementation in `packages/core/src/image-generation.ts`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::time::Duration;

    use base64::Engine as _;
    use opencode_kit::client::Server;
    use opencode_kit::client_mcp::{McpCall, McpResult, McpTool};
    use serde_json::{Value, json};

    const TOOL_NAME: &str = "koda_generate_image";
    const TOOL_DESCRIPTION: &str = "Generate one image with the image model selected in Koda Settings > Models. Use this Koda tool for image requests. Do not retry or substitute another model after a failure.";

    pub fn tool() -> McpTool {
        McpTool::new(
            TOOL_NAME,
            TOOL_DESCRIPTION,
            json!({
                "type": "object",
                "properties": {
                    "prompt": {
                        "type": "string",
                        "description": "A detailed description of the image requested by the user"
                    }
                },
                "required": ["prompt"],
                "additionalProperties": false
            }),
        )
    }

    pub fn handles(name: &str) -> bool {
        name == TOOL_NAME
    }

    pub fn dispatch(server: Option<Server>, call: McpCall) {
        let Some(server) = server else {
            call.respond(McpResult::error("Image generation requires the local Koda service."));
            return;
        };
        let prompt = call.arguments["prompt"].as_str().map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
        let Some(prompt) = prompt else {
            call.respond(McpResult::error("Image generation requires a non-empty prompt."));
            return;
        };
        let started = rune::task::spawn("koda-image-generation", move || {
            let result = generate(&server, &prompt);
            call.respond(match result {
                Ok(image) => McpResult::with_image(
                    format!("Generated an image using {}.", image.model),
                    image.data,
                    image.mime,
                ),
                Err(message) => McpResult::error(message),
            });
        });
        if started.is_err() {
            // `call` has not been moved into a running task when spawning fails.
            // The drop response is the protocol's cancellation error, so no second response is sent.
        }
    }

    struct GeneratedImage {
        model: String,
        data: String,
        mime: String,
    }

    fn generate(server: &Server, prompt: &str) -> Result<GeneratedImage, String> {
        let (model, api, base_url, key) = resolve_target(server)?;
        let endpoint = format!("{}/images/generations", base_url.trim_end_matches('/'));
        let agent: ureq::Agent = net_trust::agent_config_for(&endpoint)
            .timeout_global(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .into();
        let body = json!({
            "model": model,
            "prompt": prompt,
            "n": 1,
            "response_format": "b64_json"
        });
        let request = agent
            .post(&endpoint)
            .header("Authorization", &format!("Bearer {key}"))
            .header("Content-Type", "application/json");
        let mut response = request
            .send(body.to_string().as_bytes())
            .map_err(|error| format!("Image request failed for {api}: {error}"))?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().map_err(|error| format!("Image response could not be read: {error}"))?;
        let value: Value = serde_json::from_str(&text).map_err(|error| format!("Image provider returned invalid JSON: {error}"))?;
        if !(200..300).contains(&status) {
            return Err(format!("Image generation failed for {api} (HTTP {status}). Check the configured provider. No retry was attempted."));
        }
        let data = value["data"]
            .as_array()
            .and_then(|items| items.first())
            .and_then(|item| item["b64_json"].as_str())
            .filter(|data| !data.is_empty())
            .ok_or_else(|| "Image provider returned no base64 image data. No retry was attempted.".to_owned())?;
        let (data, mime) = validate_image(data)?;
        Ok(GeneratedImage { model, data, mime })
    }

    fn resolve_target(server: &Server) -> Result<(String, String, String, String), String> {
        let config = load_config(server)?;
        let selected = config["image_generation"].as_object().ok_or_else(|| "No image model configured. Choose an independent image model in Settings > Models.".to_owned())?;
        if !selected.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
            return Err("Image generation is disabled. Enable it in Settings > Models.".to_owned());
        }
        let reference = selected.get("model").and_then(Value::as_str).unwrap_or_default();
        let (provider_id, model) = reference.split_once('/').ok_or_else(|| "The configured image model is invalid. Choose it again in Settings > Models.".to_owned())?;
        let provider = config.get("provider").and_then(|v| v.get(provider_id)).or_else(|| config.get("providers").and_then(|v| v.get(provider_id))).ok_or_else(|| "The configured image provider is unavailable. Reconnect it in Settings > Providers.".to_owned())?;
        let base_url = provider["options"]["baseURL"].as_str().or_else(|| provider["settings"]["baseURL"].as_str()).filter(|value| !value.trim().is_empty()).ok_or_else(|| "The configured image provider has no base URL.".to_owned())?.to_owned();
        let api = selected.get("api").and_then(Value::as_str).filter(|value| !value.trim().is_empty()).unwrap_or_else(|| if model.starts_with("gpt-image") { "openai-images" } else { "openai-images" }).to_owned();
        if api != "openai-images" {
            return Err(format!("Image API protocol {api} is not supported by the Koda desktop fallback."));
        }
        let credentials = server.get("/api/credential").map_err(|error| format!("Unable to read the image provider credential: {error}"))?;
        let key = credentials["data"].as_array().and_then(|items| items.iter().rev().find(|item| item["integrationID"].as_str() == Some(provider_id) && item["active"].as_bool().unwrap_or(true))).and_then(|item| item["value"]["key"].as_str()).filter(|value| !value.trim().is_empty()).map(str::to_owned).ok_or_else(|| "No API key is saved for the configured image provider.".to_owned())?;
        Ok((model.to_owned(), api, base_url, key))
    }

    fn load_config(server: &Server) -> Result<Value, String> {
        let entries = server.get("/api/config").map_err(|error| format!("Unable to read Koda configuration: {error}"))?;
        let documents = entries.as_array().ok_or_else(|| "Koda returned an invalid configuration directory.".to_owned())?;
        let document = documents.iter().find(|entry| entry["type"].as_str() == Some("document")).ok_or_else(|| "Koda returned no global configuration document.".to_owned())?;
        if let Some(info) = document["info"].as_object() {
            if info.get("image_generation").is_some() && (info.get("provider").is_some() || info.get("providers").is_some()) {
                return Ok(document["info"].clone());
            }
        }
        let path = document["path"].as_str().ok_or_else(|| "Koda returned no configuration path.".to_owned())?;
        let text = std::fs::read_to_string(path).map_err(|error| format!("Unable to read Koda configuration: {error}"))?;
        let mut config = parse_jsonc(&text)?;
        let sidecar = std::path::Path::new(path).parent().map(|parent| parent.join("koda-image-generation.json"));
        if let Some(sidecar) = sidecar
            && let Ok(sidecar_text) = std::fs::read_to_string(sidecar)
            && let Ok(image) = serde_json::from_str::<Value>(&sidecar_text)
            && image.is_object()
        {
            config["image_generation"] = image;
        }
        Ok(config)
    }

    fn validate_image(data: &str) -> Result<(String, String), String> {
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "Image provider returned invalid base64 image data.".to_owned())?;
        let mime = if bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
            "image/png"
        } else if bytes.starts_with(&[255, 216, 255]) {
            "image/jpeg"
        } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            "image/webp"
        } else {
            return Err("Image provider returned an unsupported image format.".to_owned());
        };
        Ok((data.to_owned(), mime.to_owned()))
    }

    fn parse_jsonc(text: &str) -> Result<Value, String> {
        let mut out = String::with_capacity(text.len());
        let chars: Vec<char> = text.chars().collect();
        let mut string = false;
        let mut escaped = false;
        let mut line = false;
        let mut block = false;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if line {
                if c == '\n' { line = false; out.push(c); } else { out.push(' '); }
            } else if block {
                if c == '*' && chars.get(i + 1) == Some(&'/') { block = false; out.push_str("  "); i += 1; } else { out.push(if c == '\n' { '\n' } else { ' ' }); }
            } else if string {
                out.push(c);
                if escaped { escaped = false; } else if c == '\\' { escaped = true; } else if c == '"' { string = false; }
            } else if c == '"' { string = true; out.push(c); }
            else if c == '/' && chars.get(i + 1) == Some(&'/') { line = true; out.push_str("  "); i += 1; }
            else if c == '/' && chars.get(i + 1) == Some(&'*') { block = true; out.push_str("  "); i += 1; }
            else { out.push(c); }
            i += 1;
        }
        let mut compact = String::with_capacity(out.len());
        let chars: Vec<char> = out.chars().collect();
        let mut string = false;
        let mut escaped = false;
        for (i, c) in chars.iter().enumerate() {
            if string { compact.push(*c); if escaped { escaped = false; } else if *c == '\\' { escaped = true; } else if *c == '"' { string = false; } continue; }
            if *c == '"' { string = true; compact.push(*c); continue; }
            if *c == ',' && chars[i + 1..].iter().find(|next| !next.is_whitespace()).is_some_and(|next| *next == '}' || *next == ']') { continue; }
            compact.push(*c);
        }
        serde_json::from_str(&compact).map_err(|error| format!("Koda configuration is invalid: {error}"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::{dispatch, handles, tool};

#[cfg(target_arch = "wasm32")]
pub fn handles(_: &str) -> bool { false }

#[cfg(target_arch = "wasm32")]
pub fn tool() -> opencode_kit::client_mcp::McpTool { opencode_kit::client_mcp::McpTool::new("generate_image", "", serde_json::json!({"type":"object"})) }
