//! Session image editor surface for the real `koda_edit_image` provider call.
//!
//! The editor keeps the source attachment in every state. A successful response is appended as a
//! tool-result image in the current transcript, while failures and cancellation leave the source
//! available for another prompt.

use std::sync::{
    Arc,
    mpsc::{self, Receiver, Sender},
};

use opencode_kernel::{AppOverlays, Feature, KernelBuilder, OverlayRegistration, Slot};
use opencode_kit::model::{Assistant, Attachment, Message, Part, ToolStatus, Transcript};
use rune::{
    Cx, El, FileDialogOptions, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, spacer, text,
};
use rune_kit::{ButtonVariant, TextInput};

use crate::App;
use session_view::TimelineHost as _;
use session_view::palette::Elevate as _;

pub const OVERLAY_ID: &str = "session.image_editor";
pub(crate) static IMAGE_EDITOR: Slot<EditorSlot> = Slot::new();

#[derive(Clone, Debug)]
struct Original {
    session: String,
    message: Option<String>,
    name: String,
    mime: String,
    bytes: Arc<[u8]>,
}

#[derive(Debug)]
enum EditorState {
    Closed,
    Editing {
        original: Original,
    },
    Submitting {
        request_id: u64,
        original: Original,
        prompt: String,
    },
    Succeeded {
        original: Original,
        result: Attachment,
        prompt: String,
        model: String,
        dimensions: Option<[u32; 2]>,
        requested_at: i64,
        committed: bool,
        writeback_error: Option<String>,
    },
    Failed {
        original: Original,
        prompt: String,
        error: String,
    },
    Cancelled {
        original: Original,
        prompt: String,
    },
}

impl Default for EditorState {
    fn default() -> Self {
        Self::Closed
    }
}

struct Outcome {
    request_id: u64,
    result: Result<crate::workspace::lifecycle::image_edit::EditResult, String>,
    requested_at: i64,
}

pub(crate) struct EditorSlot {
    state: EditorState,
    draft: TextEdit,
    next_id: u64,
    tx: Sender<Outcome>,
    rx: Receiver<Outcome>,
}

impl Default for EditorSlot {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            state: EditorState::Closed,
            draft: TextEdit::default(),
            next_id: 0,
            tx,
            rx,
        }
    }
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

fn source_name(hint: &str, mime: &str) -> String {
    let raw = hint
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("");
    let clean: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .take(128)
        .collect();
    let clean = clean.trim().trim_matches(['.', ' ']);
    if clean.is_empty() || clean == "." || clean == ".." {
        let extension = match mime {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => "png",
        };
        format!("image.{extension}")
    } else {
        clean.to_owned()
    }
}

/// Opens the editor for a timeline image. The image bytes are copied by Arc and are never
/// replaced in the source message.
pub fn open(
    s: &mut App,
    session: String,
    message: Option<String>,
    d: &session_view::images::Dragged,
    tx: &mut Tx,
) -> bool {
    let Some((bytes, hint)) = s.media_store().image_bytes(d) else {
        crate::status_toast::fail(
            s,
            "无法编辑图片".to_owned(),
            "图片内容尚未加载完成，请稍后重试。".to_owned(),
        );
        return true;
    };
    let mime = match d {
        session_view::images::Dragged::File(file) => file.mime.clone(),
        session_view::images::Dragged::Markdown { .. } => {
            image_mime(&bytes).unwrap_or_default().to_owned()
        }
    };
    if !matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/webp")
        || image_mime(&bytes).is_none()
    {
        crate::status_toast::fail(
            s,
            "无法编辑图片".to_owned(),
            "图片编辑目前支持 PNG、JPEG 和 WebP。".to_owned(),
        );
        return true;
    }
    let original = Original {
        session,
        message,
        name: source_name(&hint, &mime),
        mime,
        bytes: Arc::from(bytes.to_vec()),
    };
    let slot = s.kernel.slots.get_mut(&IMAGE_EDITOR);
    slot.state = EditorState::Editing { original };
    slot.draft = TextEdit::default();
    slot.draft.focused = true;
    AppOverlays::on_overlay_opened(s, OVERLAY_ID, Some("prompt".to_owned()));
    tx.instant();
    true
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let outcomes: Vec<Outcome> = s
        .kernel
        .slots
        .untracked(&IMAGE_EDITOR)
        .rx
        .try_iter()
        .collect();
    let mut changed = false;
    for outcome in outcomes {
        let state = &mut s.kernel.slots.get_mut(&IMAGE_EDITOR).state;
        let (original, prompt) = match std::mem::replace(state, EditorState::Closed) {
            EditorState::Submitting {
                request_id,
                original,
                prompt,
            } if request_id == outcome.request_id => (original, prompt),
            other => {
                *state = other;
                continue;
            }
        };
        match outcome.result {
            Ok(edit) => {
                let model = edit.model;
                match decode_attachment(&edit.data, &edit.mime, &original) {
                    Ok(result) => {
                        let dimensions = image_dimensions(&result.bytes);
                        s.kernel.slots.get_mut(&IMAGE_EDITOR).state = EditorState::Succeeded {
                            original,
                            result,
                            prompt,
                            model,
                            dimensions,
                            requested_at: outcome.requested_at,
                            committed: false,
                            writeback_error: None,
                        };
                    }
                    Err(error) => {
                        s.kernel.slots.get_mut(&IMAGE_EDITOR).state = EditorState::Failed {
                            original,
                            prompt,
                            error,
                        };
                    }
                }
            }
            Err(error) => {
                s.kernel.slots.get_mut(&IMAGE_EDITOR).state = EditorState::Failed {
                    original,
                    prompt,
                    error,
                };
            }
        }
        changed = true;
    }
    if changed {
        tx.instant();
    }
    changed
}

fn decode_attachment(data: &str, mime: &str, original: &Original) -> Result<Attachment, String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "编辑结果不是有效的图片数据。".to_owned())?;
    if image_mime(&bytes) != Some(mime) {
        return Err("编辑结果的图片格式不受支持。".to_owned());
    }
    Ok(Attachment {
        mime: mime.to_owned(),
        name: format!("edited-{}", original.name),
        bytes: Arc::from(bytes),
        media: None,
    })
}

fn image_dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    use image::ImageDecoder;
    let decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (width, height) = decoder.dimensions();
    (width > 0 && height > 0).then_some([width, height])
}

fn append_result(
    s: &mut App,
    original: &Original,
    result: &Attachment,
    prompt: &str,
    model: &str,
    dimensions: Option<[u32; 2]>,
    requested_at: i64,
) -> Result<(), String> {
    if original.session.trim().is_empty() {
        return Err("当前会话不可用，结果没有写入。".to_owned());
    }
    let id = opencode_kit::client::message_id();
    let dimensions =
        dimensions.map(|[width, height]| serde_json::json!({ "width": width, "height": height }));
    let assistant = Assistant {
        id: id.clone(),
        completed: Some(*s.now_ms),
        parts: vec![Part::Tool {
            id: format!("image-edit-{id}"),
            name: "koda_edit_image".to_owned(),
            status: ToolStatus::Completed,
            title: "Edited image".to_owned(),
            input: serde_json::json!({ "prompt": prompt, "sourceMessage": original.message }),
            files: vec![result.clone()],
            metadata: serde_json::json!({
                "source": "koda-image-editor",
                "originalName": original.name,
                "mime": result.mime,
                "model": model,
                "dimensions": dimensions,
                "requestedAt": requested_at,
            }),
        }]
        .into(),
        ..Default::default()
    };
    let transcript = s
        .transcripts
        .entry(original.session.clone())
        .or_insert_with(|| Transcript {
            session: original.session.clone(),
            messages: Vec::new(),
        });
    transcript.messages.push(Message::Assistant(assistant));
    Ok(())
}

pub fn commit(s: &mut App, tx: &mut Tx) {
    let state = {
        let slot = s.kernel.slots.get_mut(&IMAGE_EDITOR);
        std::mem::replace(&mut slot.state, EditorState::Closed)
    };
    let EditorState::Succeeded {
        original,
        result,
        prompt,
        model,
        dimensions,
        requested_at,
        committed,
        writeback_error: _,
    } = state
    else {
        s.kernel.slots.get_mut(&IMAGE_EDITOR).state = state;
        return;
    };
    if committed {
        s.kernel.slots.get_mut(&IMAGE_EDITOR).state = EditorState::Succeeded {
            original,
            result,
            prompt,
            model,
            dimensions,
            requested_at,
            committed,
            writeback_error: None,
        };
        return;
    }
    let writeback_error = append_result(
        s,
        &original,
        &result,
        &prompt,
        &model,
        dimensions,
        requested_at,
    )
    .err();
    if let Some(error) = &writeback_error {
        crate::status_toast::fail(s, "图片结果写回失败".to_owned(), error.clone());
    }
    s.kernel.slots.get_mut(&IMAGE_EDITOR).state = EditorState::Succeeded {
        original,
        result,
        prompt,
        model,
        dimensions,
        requested_at,
        committed: writeback_error.is_none(),
        writeback_error,
    };
    tx.instant();
}

pub fn save_result(s: &mut App, tx: &mut Tx) {
    let EditorState::Succeeded { result, .. } = &s.kernel.slots.get(&IMAGE_EDITOR).state else {
        return;
    };
    let bytes = result.bytes.clone();
    let file_name = result.name.clone();
    tx.save_file(
        FileDialogOptions {
            title: "保存编辑结果".to_owned(),
            file_name: Some(file_name),
            ..Default::default()
        },
        move |s: &mut App, answer, _| {
            if let Ok(Some(path)) = answer
                && let Err(error) = std::fs::write(&path, &bytes)
            {
                crate::status_toast::fail(s, "保存编辑结果失败".to_owned(), error.to_string());
            }
        },
    );
}

pub fn submit(s: &mut App, tx: &mut Tx) {
    let prompt = s
        .kernel
        .slots
        .get(&IMAGE_EDITOR)
        .draft
        .text
        .trim()
        .to_owned();
    if prompt.is_empty() {
        crate::status_toast::fail(
            s,
            "请输入编辑说明".to_owned(),
            "编辑图片需要一条非空的提示词。".to_owned(),
        );
        return;
    }
    let slot = s.kernel.slots.get_mut(&IMAGE_EDITOR);
    let original = match &slot.state {
        EditorState::Editing { original } => original.clone(),
        EditorState::Failed { original, .. } | EditorState::Cancelled { original, .. } => {
            original.clone()
        }
        _ => return,
    };
    let crate::Source::Live { server, .. } = &*s.source else {
        *slot = EditorSlot::default();
        crate::status_toast::fail(
            s,
            "图片编辑不可用".to_owned(),
            "当前会话没有连接到 Koda 服务。".to_owned(),
        );
        return;
    };
    slot.next_id = slot.next_id.wrapping_add(1).max(1);
    let request_id = slot.next_id;
    let result_tx = slot.tx.clone();
    let server = server.clone();
    let bytes = original.bytes.clone();
    let mime = original.mime.clone();
    let requested_at = *s.now_ms;
    let wake = (*s.waker).clone();
    slot.state = EditorState::Submitting {
        request_id,
        original,
        prompt: prompt.clone(),
    };
    let started = rune::task::spawn("koda-image-editor", move || {
        let result =
            crate::workspace::lifecycle::image_edit::edit_bytes(&server, &prompt, &bytes, &mime);
        let _ = result_tx.send(Outcome {
            request_id,
            result,
            requested_at,
        });
        if let Some(wake) = wake {
            wake();
        }
    });
    if started.is_err() {
        if let EditorState::Submitting {
            original, prompt, ..
        } = std::mem::replace(&mut slot.state, EditorState::Closed)
        {
            slot.state = EditorState::Failed {
                original,
                prompt,
                error: "无法启动图片编辑任务。".to_owned(),
            };
        }
    }
    tx.instant();
}

pub fn retry(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&IMAGE_EDITOR);
    let (original, prompt) = match std::mem::replace(&mut slot.state, EditorState::Closed) {
        EditorState::Failed {
            original, prompt, ..
        }
        | EditorState::Cancelled { original, prompt } => (original, prompt),
        state => {
            slot.state = state;
            return;
        }
    };
    slot.draft = TextEdit::new(&prompt);
    slot.draft.focused = true;
    slot.state = EditorState::Editing { original };
    tx.instant();
}

pub fn dismiss(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&IMAGE_EDITOR);
    match std::mem::replace(&mut slot.state, EditorState::Closed) {
        EditorState::Submitting {
            request_id: _,
            original,
            prompt,
        } => {
            slot.state = EditorState::Cancelled { original, prompt };
            tx.instant();
        }
        EditorState::Editing { .. }
        | EditorState::Succeeded { .. }
        | EditorState::Failed { .. }
        | EditorState::Cancelled { .. } => {
            AppOverlays::on_overlay_closed(s, OVERLAY_ID);
            tx.instant();
        }
        EditorState::Closed => {}
    }
}

fn status(state: &EditorState) -> (&'static str, Option<&str>) {
    match state {
        EditorState::Editing { .. } => ("编辑图片", None),
        EditorState::Submitting { .. } => ("正在编辑图片…", None),
        EditorState::Succeeded {
            committed: true,
            writeback_error: None,
            ..
        } => ("编辑完成，结果已写入当前会话。", None),
        EditorState::Succeeded {
            writeback_error: Some(error),
            ..
        } => ("写回失败，结果仍然保留。", Some(error.as_str())),
        EditorState::Succeeded { .. } => ("编辑完成，请确认写回当前会话。", None),
        EditorState::Failed { error, .. } => ("图片编辑失败", Some(error.as_str())),
        EditorState::Cancelled { .. } => ("编辑已取消，可以修改提示词后重试。", None),
        EditorState::Closed => ("", None),
    }
}

pub fn view(s: &App, p: &crate::palette::Pal, cx: &Cx<App>) -> Vec<El> {
    let slot = s.kernel.slots.get(&IMAGE_EDITOR);
    if matches!(slot.state, EditorState::Closed) {
        return Vec::new();
    }
    let (heading, error) = status(&slot.state);
    let submitting = matches!(slot.state, EditorState::Submitting { .. });
    let k = crate::palette::kit(p);
    let mut body = col().key("image-editor-body").w_full().gap(12.0).child(
        text("保留原图，生成结果会作为新的图片写入当前会话。".to_owned())
            .font(crate::view::UI_SMALL)
            .color(p.muted)
            .wrap(),
    );
    if let Some(error) = error {
        body = body.child(
            text(error.to_owned())
                .font(crate::view::UI_SMALL)
                .color(p.danger)
                .wrap()
                .role("alert"),
        );
    }
    if let EditorState::Editing { original }
    | EditorState::Submitting { original, .. }
    | EditorState::Failed { original, .. }
    | EditorState::Cancelled { original, .. }
    | EditorState::Succeeded { original, .. } = &slot.state
        && let Some(image) = s.media_store().image_sized(
            &Attachment {
                mime: original.mime.clone(),
                name: original.name.clone(),
                bytes: original.bytes.clone(),
                media: None,
            },
            320.0,
        )
    {
        body = body.child(
            el().key("image-editor-original")
                .w_full()
                .h(180.0)
                .center()
                .child(
                    el().w_full()
                        .h_full()
                        .pixels_fit(image.pixels(), SurfaceFit::Fit),
                ),
        );
    }
    if let EditorState::Succeeded { result, .. } = &slot.state
        && let Some(image) = s.media_store().image_sized(result, 320.0)
    {
        body = body.child(
            el().key("image-editor-result")
                .w_full()
                .h(220.0)
                .center()
                .child(
                    el().w_full()
                        .h_full()
                        .pixels_fit(image.pixels(), SurfaceFit::Fit),
                ),
        );
    }
    if let EditorState::Succeeded {
        model,
        dimensions,
        requested_at,
        committed,
        ..
    } = &slot.state
    {
        let size = dimensions
            .map(|[width, height]| format!("{width} × {height}"))
            .unwrap_or_else(|| "尺寸未知".to_owned());
        let state = if *committed {
            "已写入会话"
        } else {
            "等待确认写回"
        };
        body = body.child(
            text(format!(
                "模型 {model} · {size} · 请求时间 {requested_at} · {state}"
            ))
            .font(crate::view::UI_SMALL)
            .color(p.muted)
            .wrap(),
        );
    }
    let input = TextInput::new(&slot.draft)
        .large()
        .width(None)
        .height(72.0)
        .placeholder("描述你希望如何编辑这张图片".to_owned())
        .label("编辑说明".to_owned())
        .disabled(submitting)
        .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&IMAGE_EDITOR).draft)
        .on_submit(|s: &mut App, tx: &mut Tx| submit(s, tx));
    body = body.child(input.build(k).key("image-editor-prompt"));
    let cancel = crate::widgets::button(
        if submitting { "取消请求" } else { "关闭" },
        ButtonVariant::Neutral,
    )
    .on_press_tx(|s: &mut App, tx: &mut Tx| dismiss(s, tx))
    .build(k)
    .key("image-editor-cancel");
    let action = match &slot.state {
        EditorState::Editing { .. } => crate::widgets::button("开始编辑", ButtonVariant::Contrast)
            .on_press_tx(|s: &mut App, tx: &mut Tx| submit(s, tx))
            .build(k)
            .key("image-editor-submit"),
        EditorState::Submitting { .. } => {
            crate::widgets::button("处理中…", ButtonVariant::Contrast)
                .disabled(true)
                .build(k)
                .key("image-editor-submit")
        }
        EditorState::Failed { .. } | EditorState::Cancelled { .. } => {
            crate::widgets::button("重试", ButtonVariant::Contrast)
                .on_press_tx(|s: &mut App, tx: &mut Tx| retry(s, tx))
                .build(k)
                .key("image-editor-retry")
        }
        EditorState::Succeeded {
            committed: false, ..
        } => crate::widgets::button("写入当前会话", ButtonVariant::Contrast)
            .on_press_tx(|s: &mut App, tx: &mut Tx| commit(s, tx))
            .build(k)
            .key("image-editor-commit"),
        EditorState::Succeeded {
            committed: true, ..
        }
        | EditorState::Closed => crate::widgets::button("完成", ButtonVariant::Contrast)
            .on_press_tx(|s: &mut App, tx: &mut Tx| dismiss(s, tx))
            .build(k)
            .key("image-editor-done"),
    };
    let save = if matches!(&slot.state, EditorState::Succeeded { .. }) {
        crate::widgets::button("保存结果", ButtonVariant::Neutral)
            .on_press_tx(|s: &mut App, tx: &mut Tx| save_result(s, tx))
            .build(k)
            .key("image-editor-save")
    } else {
        spacer()
    };
    let card = col()
        .key("image-editor-card")
        .role("dialog")
        .label(heading)
        .w_full()
        .radius(12.0)
        .fill(p.layer1)
        .elevate(p.overlay)
        .modal_tx(true, |s: &mut App, tx: &mut Tx| dismiss(s, tx))
        .child(
            row()
                .key("image-editor-header")
                .w_full()
                .padding(16.0)
                .child(
                    text(heading.to_owned())
                        .font(TextStyle::new(15.0, 530.0).lh(20.0))
                        .color(p.text),
                ),
        )
        .child(body.px(16.0).pb(8.0))
        .child(
            row()
                .key("image-editor-footer")
                .w_full()
                .padding(16.0)
                .gap(8.0)
                .child(spacer())
                .child(save)
                .child(cancel)
                .child(action),
        );
    crate::widgets::sized_modal(
        "image-editor-modal",
        p,
        crate::widgets::DialogSize::Large,
        crate::widgets::Fit::Content,
        crate::widgets::dialog_window(cx, *s.zoom),
        card,
    )
}

pub struct ImageEditorFeature;

impl Feature<App> for ImageEditorFeature {
    fn id(&self) -> &'static str {
        "feature.image_editor"
    }

    fn register(&self, builder: &mut KernelBuilder<App>) {
        builder.register_slot(&IMAGE_EDITOR);
        builder.register_overlay(
            OverlayRegistration::<App>::new(OVERLAY_ID)
                .with_render(crate::overlays::layer::ELEVATED_DIALOG, |s, cx| {
                    let p = crate::palette::pal(s.dark(cx));
                    view(s, p, cx)
                })
                .with_dismiss(|s, tx| dismiss(s, tx)),
        );
        builder.schedule(
            crate::tick::stage::INGEST_LOCAL,
            "image_editor.poll",
            |s, _, tx| poll(s, tx),
        );
    }
}

