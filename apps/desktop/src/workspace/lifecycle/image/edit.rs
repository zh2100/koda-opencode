//! Desktop-side image editing through the configured OpenAI-compatible image provider.
//!
//! The editor uses the same image provider and credentials as image generation. The request is
//! single-shot and never substitutes another model after a failure. Input and output are kept in
//! explicit states so cancellation and retry cannot overwrite the original image.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::time::Duration;

    use base64::Engine as _;
    use opencode_kit::client::Server;
    use opencode_kit::client_mcp::{McpCall, McpResult, McpTool};
    use serde_json::{Value, json};

    const TOOL_NAME: &str = "koda_edit_image";
    const TOOL_DESCRIPTION: &str = "Edit an existing image with Koda's configured image model. Required arguments are prompt and image. The image accepts a data URL, base64 PNG/JPEG/WebP data, a media:<hash> reference, or the exact filename of an image attached in the current session. This calls POST /images/edits and returns a new image. The original image is preserved when the provider fails or the call is cancelled.";

    #[derive(Debug)]
    enum State {
        Idle,
        Preparing,
        Submitting,
        Succeeded { data: String, mime: String },
        Failed(String),
    }

    enum Event {
        Start,
        Ready,
        Sent,
        Success { data: String, mime: String },
        Failure(String),
    }

    /// The validated image returned by the configured provider. Keeping the selected model with
    /// the bytes lets the native editor and the MCP tool report the same request provenance.
    pub(crate) struct EditResult {
        pub data: String,
        pub mime: String,
        pub model: String,
    }

    impl State {
        fn step(&mut self, event: Event) {
            *self = match (std::mem::replace(self, Self::Idle), event) {
                (Self::Idle, Event::Start) => Self::Preparing,
                (Self::Preparing, Event::Ready) => Self::Submitting,
                (Self::Submitting, Event::Sent) => Self::Submitting,
                (Self::Submitting, Event::Success { data, mime }) => Self::Succeeded { data, mime },
                (Self::Preparing | Self::Submitting, Event::Failure(message)) => {
                    Self::Failed(message)
                }
                (state, _) => state,
            };
        }
    }

    pub fn tool() -> McpTool {
        McpTool::new(
            TOOL_NAME,
            TOOL_DESCRIPTION,
            json!({
                "type": "object",
                "properties": {
                    "prompt": { "type": "string", "description": "The requested image edit" },
                    "image": { "type": "string", "description": "Required source image as a data URL, base64 encoded PNG/JPEG/WebP, media:<hash> reference, or exact filename of a current-session image attachment" },
                    "mask": { "type": "string", "description": "Optional mask as a data URL, base64 encoded PNG/JPEG/WebP, media:<hash> reference, or exact filename of a current-session image attachment" }
                },
                "required": ["prompt", "image"],
                "additionalProperties": false
            }),
        )
    }

    pub fn handles(name: &str) -> bool {
        name == TOOL_NAME
    }

    pub fn dispatch(server: Option<Server>, call: McpCall, session_id: &str) {
        let Some(server) = server else {
            call.respond(McpResult::error(
                "Image editing requires the local Koda service.",
            ));
            return;
        };
        let prompt = call.arguments["prompt"]
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned);
        let image = call.arguments["image"].as_str().map(str::to_owned);
        let mask = call.arguments["mask"].as_str().map(str::to_owned);
        let (Some(prompt), Some(image)) = (prompt, image) else {
            call.respond(McpResult::error(
                "Image editing requires a non-empty prompt and image.",
            ));
            return;
        };
        let session_id = session_id.to_owned();
        let started = rune::task::spawn("koda-image-edit", move || {
            match edit(
                &server,
                &prompt,
                &image,
                mask.as_deref(),
                Some(&session_id),
            ) {
                Ok(result) => call.respond(McpResult::with_image(
                    "Image edit completed.".to_owned(),
                    result.data,
                    result.mime,
                )),
                Err(message) => call.respond(McpResult::error(message)),
            }
        });
        if started.is_err() {
            // Dropping the call produces the protocol cancellation response.
        }
    }

    /// Runs the same real provider request used by the MCP tool for the native editor surface.
    /// The editor passes bytes it already owns, so the original attachment remains untouched.
    pub(crate) fn edit_bytes(
        server: &Server,
        prompt: &str,
        bytes: &[u8],
        mime: &str,
    ) -> Result<EditResult, String> {
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        edit(server, prompt, &format!("data:{mime};base64,{encoded}"), None, None)
    }

    fn edit(
        server: &Server,
        prompt: &str,
        image: &str,
        mask: Option<&str>,
        session_id: Option<&str>,
    ) -> Result<EditResult, String> {
        let mut state = State::Idle;
        state.step(Event::Start);
        let (model, api, base_url, key) = super::super::image_generation::resolve_target(server)
            .map_err(|message| fail(&mut state, message))?;
        if api != "openai-images" {
            return Err(fail(
                &mut state,
                format!("The configured image provider uses unsupported image protocol {api}."),
            ));
        }
        let input = decode_input(server, image, "image", session_id)
            .map_err(|message| fail(&mut state, message))?;
        let mask = mask
            .map(|value| decode_input(server, value, "mask", session_id))
            .transpose()
            .map_err(|message| fail(&mut state, message))?;
        state.step(Event::Ready);
        let endpoint = edit_endpoint(&base_url);
        let boundary = format!("----koda-image-edit-{}", std::process::id());
        let body = multipart(&boundary, &model, prompt, &input, mask.as_ref());
        let agent: ureq::Agent = net_trust::agent_config_for(&endpoint)
            .timeout_global(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .into();
        state.step(Event::Sent);
        let mut response = agent
            .post(&endpoint)
            .header("Authorization", &format!("Bearer {key}"))
            .header(
                "Content-Type",
                &format!("multipart/form-data; boundary={boundary}"),
            )
            .send(&body)
            .map_err(|error| fail(&mut state, format!("Image edit request failed: {error}")))?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().map_err(|error| {
            fail(
                &mut state,
                format!("Image edit response could not be read: {error}"),
            )
        })?;
        if !(200..300).contains(&status) {
            let detail = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| {
                    value["error"]["message"]
                        .as_str()
                        .or_else(|| value["message"].as_str())
                        .map(str::trim)
                        .filter(|message| !message.is_empty())
                        .map(str::to_owned)
                })
                .map(|message| format!(" {message}"))
                .unwrap_or_default();
            return Err(fail(
                &mut state,
                format!(
                    "Image editing failed (HTTP {status}). Check the configured provider.{detail} No retry was attempted."
                ),
            ));
        }
        let value: Value = serde_json::from_str(&text).map_err(|error| {
            fail(
                &mut state,
                format!("Image provider returned invalid JSON (HTTP {status}): {error}"),
            )
        })?;
        let encoded = value["data"]
            .as_array()
            .and_then(|items| items.first())
            .and_then(|item| item["b64_json"].as_str())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "Image provider returned no base64 edited image.".to_owned())
            .map_err(|message| fail(&mut state, message))?;
        let (data, mime) = super::super::image_generation::validate_image(encoded)
            .map_err(|message| fail(&mut state, message))?;
        state.step(Event::Success {
            data: data.clone(),
            mime: mime.clone(),
        });
        if let State::Succeeded { data, mime } = state {
            return Ok(EditResult { data, mime, model });
        }
        Err("Image editing did not reach a completed state.".to_owned())
    }

    fn fail(state: &mut State, message: String) -> String {
        state.step(Event::Failure(message));
        match state {
            State::Failed(message) => message.clone(),
            _ => "Image editing failed before completion.".to_owned(),
        }
    }

    struct InputImage {
        bytes: Vec<u8>,
        mime: &'static str,
        extension: &'static str,
    }

    fn decode_input(
        server: &Server,
        value: &str,
        label: &str,
        session_id: Option<&str>,
    ) -> Result<InputImage, String> {
        let value = value.trim();
        let (mime_hint, bytes) = if let Some(hash) = opencode_kit::model::media_hash(value) {
            let bytes = server
                .media(hash)
                .map_err(|error| format!("The {label} media reference could not be read: {error}"))?;
            ("", bytes)
        } else if let Some((head, encoded)) = value
            .strip_prefix("data:")
            .and_then(|v| v.split_once(","))
        {
            let mime_hint = head
                .strip_suffix(";base64")
                .unwrap_or(head)
                .split(';')
                .next()
                .unwrap_or(head);
            let bytes = opencode_kit::model::base64_decode(encoded)
                .ok_or_else(|| format!("The {label} image is not valid base64."))?;
            (mime_hint, bytes)
        } else if let Some(bytes) = opencode_kit::model::base64_decode(value)
            .filter(|bytes| image_mime(bytes).is_some())
        {
            ("", bytes)
        } else if let Some(session_id) = session_id {
            session_attachment(server, session_id, value)?
                .ok_or_else(|| {
                    format!(
                        "The {label} value is not image data and no matching image attachment was found in the current session."
                    )
                })?
        } else {
            return Err(format!(
                "The {label} image is not a data URL or valid base64 image."
            ));
        };
        let detected = image_mime(bytes.as_slice()).map(|mime| match mime {
            "image/png" => (mime, "png"),
            "image/jpeg" => (mime, "jpg"),
            _ => (mime, "webp"),
        });
        let Some((detected_mime, extension)) = detected else {
            return Err(format!("The {label} image must be PNG, JPEG, or WebP."));
        };
        let mime = if mime_hint.is_empty() {
            detected_mime
        } else {
            mime_hint
        };
        if mime != detected_mime {
            return Err(format!(
                "The {label} image MIME type does not match its bytes."
            ));
        }
        Ok(InputImage {
            bytes,
            mime: detected_mime,
            extension,
        })
    }

    fn session_attachment(
        server: &Server,
        session_id: &str,
        requested: &str,
    ) -> Result<Option<(&'static str, Vec<u8>)>, String> {
        let messages = server
            .get(&format!(
                "/api/session/{session_id}/message?type=user&limit=20&order=desc"
            ))
            .map_err(|error| format!("The current session attachments could not be read: {error}"))?;
        let messages = messages["data"]
            .as_array()
            .or_else(|| messages.as_array())
            .into_iter()
            .flatten();
        let requested_name = requested
            .strip_prefix("current-session:")
            .unwrap_or(requested)
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(requested)
            .trim();
        let mut candidates = Vec::new();
        for message in messages {
            let files = message["files"].as_array().cloned().unwrap_or_default();
            for file in &files {
                if !file["mime"]
                    .as_str()
                    .is_some_and(|mime| mime.starts_with("image/"))
                {
                    continue;
                }
                let name = file["name"].as_str().unwrap_or_default();
                let bytes = if let Some(data) = file["data"].as_str() {
                    opencode_kit::model::base64_decode(data)
                } else if let Some(uri) = file["uri"].as_str() {
                    if let Some(hash) = opencode_kit::model::media_hash(uri) {
                        server.media(hash).ok()
                    } else if let Some((_, encoded)) = uri.strip_prefix("data:").and_then(|v| v.split_once(',')) {
                        opencode_kit::model::base64_decode(encoded)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let Some(bytes) = bytes.filter(|bytes| image_mime(bytes).is_some()) else {
                    continue;
                };
                let matches_name = !requested_name.is_empty()
                    && (name == requested_name
                        || name.eq_ignore_ascii_case(requested_name)
                        || name
                            .rsplit(['/', '\\'])
                            .next()
                            .is_some_and(|base| base.eq_ignore_ascii_case(requested_name)));
                candidates.push((matches_name, name.to_owned(), bytes));
            }
            // A compacted response may retain the lightweight manifest even when the original
            // inline file list is omitted. A media ref is still sufficient to recover the exact
            // bytes. Name-only hints are rejected if no real attachment is available, so another
            // workspace image is never guessed.
            if let Some(manifest) = message["metadata"]["kodaAttachmentManifest"].as_array() {
                for file in manifest {
                    let name = file["name"].as_str().unwrap_or_default();
                    let mime = file["mime"].as_str().unwrap_or_default();
                    if !mime.starts_with("image/") {
                        continue;
                    }
                    let reference = file["reference"].as_str().unwrap_or_default();
                    let bytes = if let Some(hash) = opencode_kit::model::media_hash(reference) {
                        server.media(hash).ok()
                    } else if let Some((_, encoded)) = reference
                        .strip_prefix("data:")
                        .and_then(|v| v.split_once(','))
                    {
                        opencode_kit::model::base64_decode(encoded)
                    } else {
                        None
                    };
                    let Some(bytes) = bytes.filter(|bytes| image_mime(bytes).is_some()) else {
                        continue;
                    };
                    let matches_name = !requested_name.is_empty()
                        && (name == requested_name
                            || name.eq_ignore_ascii_case(requested_name)
                            || name
                                .rsplit(['/', '\\'])
                                .next()
                                .is_some_and(|base| base.eq_ignore_ascii_case(requested_name)));
                    candidates.push((matches_name, name.to_owned(), bytes));
                }
            }
        }
        let selected = candidates
            .iter()
            .find(|(matches_name, _, _)| *matches_name)
            .or_else(|| (candidates.len() == 1).then(|| &candidates[0]));
        let Some((_, _, bytes)) = selected else {
            return Ok(None);
        };
        let mime = image_mime(bytes).unwrap_or("image/png");
        let bytes = bytes.clone();
        Ok(Some((mime, bytes)))
    }

    fn image_mime(bytes: &[u8]) -> Option<&'static str> {
        if bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
            Some("image/png")
        } else if bytes.starts_with(&[255, 216, 255]) {
            Some("image/jpeg")
        } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some("image/webp")
        } else {
            None
        }
    }

    fn multipart(
        boundary: &str,
        model: &str,
        prompt: &str,
        image: &InputImage,
        mask: Option<&InputImage>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let field = |out: &mut Vec<u8>, name: &str, value: &str| {
            out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
        };
        field(&mut out, "model", model);
        field(&mut out, "prompt", prompt);
        field(&mut out, "response_format", "b64_json");
        let file = |out: &mut Vec<u8>, name: &str, image: &InputImage| {
            out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"input.{}\"\r\nContent-Type: {}\r\n\r\n", image.extension, image.mime).as_bytes());
            out.extend_from_slice(&image.bytes);
            out.extend_from_slice(b"\r\n");
        };
        file(&mut out, "image", image);
        if let Some(mask) = mask {
            file(&mut out, "mask", mask);
        }
        out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        out
    }

    fn edit_endpoint(base_url: &str) -> String {
        format!("{}/images/edits", base_url.trim_end_matches('/'))
    }

}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::{EditResult, edit_bytes};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{dispatch, handles, tool};

#[cfg(target_arch = "wasm32")]
pub fn handles(_: &str) -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
pub fn tool() -> opencode_kit::client_mcp::McpTool {
    opencode_kit::client_mcp::McpTool::new(
        "koda_edit_image",
        "",
        serde_json::json!({"type":"object"}),
    )
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct EditResult {
    pub data: String,
    pub mime: String,
    pub model: String,
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn edit_bytes(
    _server: &opencode_kit::client::Server,
    _prompt: &str,
    _bytes: &[u8],
    _mime: &str,
) -> Result<EditResult, String> {
    Err("图片编辑需要桌面端 Koda 服务。".to_owned())
}
