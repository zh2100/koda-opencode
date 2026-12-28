//! Data the host and plugins pass each other (part 1).
//! Generated from crates/opencode-plugin-spec/contract.json by `cargo run -p opencode-plugin-spec -- --write`. Do not edit.

#![allow(unused_imports)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;
use crate::{ColorSpec, impl_record};

/// What a handler receives.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct UiEvent {
    /// What happened.
    pub kind: UiEventKind,
    /// The `key` of the element the event came from.
    pub key: Option<String>,
    /// A `hover` event: true as the pointer enters, false as it leaves.
    pub entered: Option<bool>,
    /// A `submit` event: the field's text.
    pub text: Option<String>,
    /// A `change` event: the new state.
    pub checked: Option<bool>,
    /// A `select` event: the picked path.
    pub path: Option<String>,
    /// A `change` event of `ui.segmented`: the picked item's id.
    pub value: Option<String>,
    /// A `visible-rows` event: the first visible row (0-based).
    pub first: Option<i64>,
    /// A `visible-rows` event: the last visible row.
    pub last: Option<i64>,
    /// Shift was held.
    pub shift: Option<bool>,
    /// Alt (Option) was held.
    pub alt: Option<bool>,
    /// The platform's command key was held: Ctrl, or Cmd on macOS.
    pub r#mod: Option<bool>,
    /// Surface pointer/scroll x in logical element points.
    pub x: Option<f64>,
    /// Surface pointer/scroll y in logical element points.
    pub y: Option<f64>,
    /// Normalized horizontal surface coordinate in `[0, 1]`.
    pub nx: Option<f64>,
    /// Normalized vertical surface coordinate in `[0, 1]`.
    pub ny: Option<f64>,
    /// Surface width in logical points.
    pub width: Option<f64>,
    /// Surface height in logical points.
    pub height: Option<f64>,
    /// Pointer button name (`left`, `right`, `middle`, `back`, `forward`, `other`, `none`).
    pub button: Option<String>,
    /// Bitmask of pressed pointer buttons (1=left, 2=right, 4=middle, 8=back, 16=forward, 32=other).
    pub buttons: Option<i64>,
    /// True when the surface pointer/scroll point falls inside the fitted image content rect.
    pub inside: Option<bool>,
    /// Control key was held.
    pub ctrl: Option<bool>,
    /// Meta (Command on macOS, Super/Win elsewhere) was held.
    pub meta: Option<bool>,
    /// Horizontal scroll delta in logical points.
    pub dx: Option<f64>,
    /// Vertical scroll delta in logical points.
    pub dy: Option<f64>,
    /// True for trackpad/pixel-precise scroll deltas.
    pub precise: Option<bool>,
    /// Matched key or chord name for `ui.frame` `onKey`.
    pub key_name: Option<String>,
    /// Drag-and-drop payload string for `ui.dragItem` and `ui.dropZone`.
    pub data: Option<String>,
    /// Drag-and-drop group name for `ui.dragItem` and `ui.dropZone`.
    pub group: Option<String>,
    /// Drop placement (`before`, `inside`, or `after`) for `ui.dropZone`.
    pub placement: Option<DropPlacement>,
    /// Updated first-pane size in logical points for `ui.splitPane` `onResize`.
    pub size: Option<f64>,
    /// True when a drag gesture ended via cancellation (Escape or focus loss).
    pub cancelled: Option<bool>,
    /// Link target for an `onLink` event from `ui.rich`.
    pub href: Option<String>,
    /// Drag gesture phase (`down`, `move`, or `up`) for `onDrag`.
    pub phase: Option<DragPhase>,
    /// Maximum horizontal scroll offset in logical points for `onScroll`.
    pub max_x: Option<f64>,
    /// Maximum vertical scroll offset in logical points for `onScroll`.
    pub max_y: Option<f64>,
    /// Normalized horizontal drag fraction in `[0, 1]` for `onDrag`.
    pub fx: Option<f64>,
    /// Normalized vertical fraction in `[0, 1]` for `onScroll` and `onDrag`.
    pub fy: Option<f64>,
}
impl_record!(UiEvent, ["kind", "key", "entered", "text", "checked", "path", "value", "first", "last", "shift", "alt", "mod", "x", "y", "nx", "ny", "width", "height", "button", "buttons", "inside", "ctrl", "meta", "dx", "dy", "precise", "keyName", "data", "group", "placement", "size", "cancelled", "href", "phase", "maxX", "maxY", "fx", "fy"], [], []);

/// Offsets from the parent's edges for an out-of-flow node. Give one or two per axis.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct UiPin {
    /// From the left edge.
    pub left: Option<f64>,
    /// From the top edge.
    pub top: Option<f64>,
    /// From the right edge.
    pub right: Option<f64>,
    /// From the bottom edge.
    pub bottom: Option<f64>,
}
impl_record!(UiPin, ["left", "top", "right", "bottom"], [], []);

/// One item of `ui.segmented`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct UiSegmentedItem {
    /// What `onChange` receives.
    pub id: String,
    /// Its icon.
    pub icon: String,
    /// Its accessible name and tooltip.
    pub label: String,
    /// Its element's key. Defaults to `id`.
    pub key: Option<String>,
}
impl_record!(UiSegmentedItem, ["id", "icon", "label", "key"], [], []);

/// One option of `ui.select`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct UiSelectOption {
    /// What `onChange` receives in `event.value`.
    pub value: String,
    /// The option's visible text.
    pub label: String,
}
impl_record!(UiSelectOption, ["value", "label"], [], []);

/// The panels' shared file sidebar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct PanelSidebarInfo {
    /// It shows.
    pub opened: bool,
    /// Its width in points.
    pub width: f64,
    /// The edge of the panel it sits on. With `end`, the toggle is at the panel's top end corner: leave it room at the end of a header or toolbar under it, not at the start.
    pub side: PanelSidebarSide,
}
impl_record!(PanelSidebarInfo, ["opened", "width", "side"], [], []);

/// The interface language.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct LocaleInfo {
    /// The app's id for it, such as `"de"` or `"zht"`: the name of its catalog file, `locales/<id>.json`.
    pub id: String,
    /// Its BCP 47 tag, such as `"de-DE"` or `"zh-Hant"`.
    pub tag: String,
    /// Its name in itself, such as `"Deutsch"`.
    pub name: String,
    /// Which way it reads.
    pub direction: TextDirection,
}
impl_record!(LocaleInfo, ["id", "tag", "name", "direction"], [], []);

/// How `I18n.Number` writes a number.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct NumberFormat {
    /// Defaults to `decimal`.
    pub style: Option<NumberStyle>,
    /// Defaults to `standard`.
    pub notation: Option<NumberNotation>,
    /// An ISO 4217 code for `currency`. Defaults to `"USD"`.
    pub currency: Option<String>,
    /// The most fraction digits. Defaults to 3 for `decimal`, 2 for `currency`, 0 for `percent` and `compact`.
    pub max_fraction: Option<i64>,
    /// For `currency`, formats with the interface language's localized currency pattern (such as `1.234,50 $` or `1,84 USD`) instead of prefixing the narrow currency symbol. Defaults to false.
    pub locale_pattern: Option<bool>,
}
impl_record!(NumberFormat, ["style", "notation", "currency", "maxFraction", "localePattern"], [], []);

/// A session's token counts at its last step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct SessionUsage {
    /// Input tokens.
    pub input: i64,
    /// Output tokens.
    pub output: i64,
    /// Reasoning tokens.
    pub reasoning: i64,
    /// Tokens read from the cache.
    pub cache_read: i64,
    /// Tokens written to the cache.
    pub cache_write: i64,
}
impl_record!(SessionUsage, ["input", "output", "reasoning", "cacheRead", "cacheWrite"], [], []);

/// A session as the app holds it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Session {
    /// The session id.
    pub id: String,
    /// The key of the server that owns it: a `ServerInfo.key`, `local` for the app's own server.
    pub server_id: String,
    /// Its workspace folder.
    pub directory: String,
    /// Its title.
    pub title: String,
    /// The parent session of a subagent's session.
    pub parent_id: Option<String>,
    /// The project it belongs to. `null | undefined` for a folder outside any project.
    pub project_id: Option<String>,
    /// The agent it runs with, such as `build`.
    pub agent: Option<String>,
    /// The model variant it runs with, such as `high`. `null | undefined` for the model's default.
    pub variant: Option<String>,
    /// A turn is running.
    pub busy: bool,
    /// Changes whenever anything here does: put it in a memo's version.
    pub version: i64,
    /// Changes when its newest messages or its inbox's waiting input do, not as older ones are read or the reader scrolls: the version for a read of its newest messages.
    pub messages_version: i64,
    /// What it cost in USD, its subagents' sessions included.
    pub cost: f64,
    /// Token counts at the last step with tokens.
    pub usage: Option<SessionUsage>,
    /// The provider of the step `usage` came from.
    pub usage_provider_id: Option<String>,
    /// The model of the step `usage` came from.
    pub usage_model_id: Option<String>,
    /// The id of the message `usage` came from: the last step with tokens after the last finished compaction and before a staged revert.
    pub usage_message_id: Option<String>,
    /// The oldest message Desktop's timeline would hold: its first read on opening the session, a page of 20 per approach of the top since, and every message after. `usage` and the Context tab's counts come from these messages, as Desktop's do. Empty while that is not known yet; `null | undefined` before this window opened the session (every message counts).
    pub window_start: Option<String>,
    /// When the message `usage` came from was created, in milliseconds since the Unix epoch.
    pub usage_created: Option<f64>,
    /// The provider of the model the session runs with.
    pub provider_id: Option<String>,
    /// The model the session runs with.
    pub model_id: Option<String>,
    /// When it was created, in milliseconds since the Unix epoch.
    pub created: Option<f64>,
    /// When it last changed, in milliseconds since the Unix epoch.
    pub updated: Option<f64>,
    /// How many messages the app holds for it. `null | undefined` before it has read them.
    pub messages: Option<i64>,
    /// The HTTP status code of the session's last assistant message failure, when it failed with one (such as 402 or 429).
    pub last_error_status: Option<i64>,
    /// Detailed session state distinguishing `waiting-permission`, `waiting-question`, `busy`, `error`, and `idle`.
    pub status: Option<SessionStatus>,
}
impl_record!(Session, ["id", "serverId", "directory", "title", "parentId", "projectId", "agent", "variant", "busy", "version", "messagesVersion", "cost", "usage", "usageProviderId", "usageModelId", "usageMessageId", "windowStart", "usageCreated", "providerId", "modelId", "created", "updated", "messages", "lastErrorStatus", "status"], [], []);

/// A model as the server's catalog names it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ModelInfo {
    /// The provider's name. `null | undefined` when the catalog does not list the provider.
    pub provider_name: Option<String>,
    /// The model's name. `null | undefined` when the catalog does not list it.
    pub model_name: Option<String>,
    /// Its context window in tokens.
    pub context_limit: Option<i64>,
    /// Its output limit in tokens.
    pub output_limit: Option<i64>,
    /// Any of its token prices is above zero.
    pub paid: Option<bool>,
}
impl_record!(ModelInfo, ["providerName", "modelName", "contextLimit", "outputLimit", "paid"], [], []);

/// An entry in the host's model catalog (`Models.List`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ModelEntry {
    /// The provider id.
    pub provider_id: String,
    /// The model id.
    pub model_id: String,
    /// Its display name.
    pub name: String,
    /// The provider's display name.
    pub provider_name: Option<String>,
    /// The provider's integration id, when connected through an integration.
    pub integration: Option<String>,
    /// Whether the model is marked free.
    pub free: bool,
    /// Whether any of its token prices is above zero.
    pub paid: bool,
}
impl_record!(ModelEntry, ["providerId", "modelId", "name", "providerName", "integration", "free", "paid"], [], []);

/// A short inline annotation a plugin attaches to a model row in the model picker (`Models.SetBadges`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ModelBadge {
    /// The provider id.
    pub provider_id: String,
    /// The model id.
    pub model_id: String,
    /// Short text shown beside the model name and in its effort flyout.
    pub label: String,
    /// Emphasizes the annotation in danger ink (for example, a reached limit or blocked model).
    pub critical: Option<bool>,
    /// Remaining budget in US dollars when the annotation represents a spending cap; used by the composer model trigger when low.
    pub left: Option<f64>,
}
impl_record!(ModelBadge, ["providerId", "modelId", "label", "critical", "left"], [], []);

/// One OpenCode Go allowance window (`rolling`, `weekly`, or `monthly`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct GoUsageWindow {
    /// Percentage of the window used (0..100).
    pub percent: f64,
    /// Whether requests are currently rate-limited by this window.
    pub limited: bool,
    /// Unix timestamp in milliseconds when the window resets.
    pub resets_at: i64,
}
impl_record!(GoUsageWindow, ["percent", "limited", "resetsAt"], [], []);

/// OpenCode Go allowance windows published to the model picker header (`Models.SetGoUsage`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct GoUsage {
    /// The 5-hour rolling window.
    pub rolling: GoUsageWindow,
    /// The weekly window.
    pub weekly: GoUsageWindow,
    /// The monthly window.
    pub monthly: GoUsageWindow,
}
impl_record!(GoUsage, ["rolling", "weekly", "monthly"], [], []);

/// The model selected in the composer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ComposerModel {
    /// The provider id.
    pub provider_id: String,
    /// The model id.
    pub model_id: String,
    /// Its display name.
    pub name: String,
    /// The selected model variant, such as `high`, or `null | undefined` for the model's default.
    pub variant: Option<String>,
}
impl_record!(ComposerModel, ["providerId", "modelId", "name", "variant"], [], []);

/// A cached server read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Resource {
    /// Its state.
    pub status: ResourceStatus,
    /// The answer as JSON, when it is JSON and the read didn't ask for `items`.
    pub json: Option<Value>,
    /// For a read that asked for them, the items its answer lists (`{ "data": [...] }` or `[...]`), split off the UI thread; `json` is the rest of the answer then.
    #[serde(default, deserialize_with = "crate::lenient::opt_seq")]
    pub items: Option<Vec<ResourceItem>>,
    /// The answer as text.
    pub text: Option<String>,
    /// Why it failed.
    pub error: Option<String>,
    /// Changes with every new answer: put it in a memo's version.
    pub generation: i64,
}
impl_record!(Resource, ["status", "json", "items", "text", "error", "generation"], [], []);

/// One item a read's answer lists.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ResourceItem {
    /// Its `id`.
    pub id: String,
    /// Its `type`.
    pub kind: String,
    /// Its `time.created`.
    pub created: Option<f64>,
    /// Its JSON.
    pub text: String,
}
impl_record!(ResourceItem, ["id", "kind", "created", "text"], [], []);

/// A server's answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ServerResponse {
    /// A 2xx status.
    pub ok: bool,
    /// The HTTP status. 0 when nothing answered.
    pub status: i64,
    /// The body as JSON, when it is JSON.
    pub json: Option<Value>,
    /// The body as text.
    pub text: String,
    /// Why it failed.
    pub error: Option<String>,
}
impl_record!(ServerResponse, ["ok", "status", "json", "text", "error"], [], []);

/// One event from the server's event stream.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ServerEvent {
    /// The event type, such as `"session.updated"`.
    pub r#type: String,
    /// The event's payload.
    pub data: Value,
    /// The key of the server that sent it: a `ServerInfo.key`, `local` for the app's own server.
    pub server_id: String,
    /// The workspace folder it concerns.
    pub directory: Option<String>,
}
impl_record!(ServerEvent, ["type", "data", "serverId", "directory"], [], []);

/// A server the app lists.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ServerInfo {
    /// Its key: `local` for the app's own server, `<plugin>:<id>` for a contributed server, or the address of a server added by address.
    pub key: String,
    /// Its display name.
    pub name: String,
    /// Its badge, such as `"SSH"`.
    pub label: Option<String>,
    /// Where it stands.
    pub state: ServerState,
    /// It runs on this machine.
    pub is_local: bool,
    /// This window works with it now: the server of the session or draft it shows, or of its Home.
    pub current: bool,
    /// The version it reported.
    pub version: Option<String>,
}
impl_record!(ServerInfo, ["key", "name", "label", "state", "isLocal", "current", "version"], [], []);

/// A server's latest health check.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ServerHealth {
    /// It answered.
    pub healthy: bool,
    /// The version it reported.
    pub version: Option<String>,
    /// This app does not support that version.
    pub incompatible: Option<bool>,
    /// A check is in flight.
    pub checking: Option<bool>,
}
impl_record!(ServerHealth, ["healthy", "version", "incompatible", "checking"], [], []);

/// How to reach a ready server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ServerEndpoint {
    /// The base URL.
    pub url: String,
    /// The HTTP basic password. The user name is always `opencode`.
    pub password: Option<String>,
}
impl_record!(ServerEndpoint, ["url", "password"], [], []);

/// One server a server source lists. Its key is `<plugin>:<id>`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ServerEntry {
    /// The entry's id within the source.
    pub id: String,
    /// The display name.
    pub name: String,
    /// A short badge after the name, such as `"WSL"`.
    pub label: Option<String>,
    /// Where it stands.
    pub state: ServerState,
    /// False keeps it out of the app's server list. Settings still shows it. Defaults to true.
    pub listed: Option<bool>,
    /// The plugin keeps it reachable, as an SSH tunnel does: while the app checks a new endpoint, it shows a connecting spinner, not an unknown dot. Defaults to false.
    pub managed: Option<bool>,
    /// Its endpoint, once `ready`.
    pub http: Option<ServerEndpoint>,
}
impl_record!(ServerEntry, ["id", "name", "label", "state", "listed", "managed", "http"], [], []);

/// HTTP basic credentials.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct BasicAuth {
    /// The user name.
    pub user: String,
    /// The password.
    pub password: String,
}
impl_record!(BasicAuth, ["user", "password"], [], []);

/// An HTTP request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HttpRequest {
    /// The URL.
    pub url: String,
    /// Defaults to GET.
    pub method: Option<HttpMethod>,
    /// Request headers.
    pub headers: Option<BTreeMap<String, String>>,
    /// A text body.
    pub body: Option<String>,
    /// A JSON body, instead of `body`. Sets the content type.
    pub json: Option<Value>,
    /// Sends `Authorization: Basic`.
    pub basic_auth: Option<BasicAuth>,
    /// Seconds before it gives up. Defaults to 30.
    pub timeout: Option<f64>,
    /// How to decode the response body: `"text"` (default) or `"bytes"` (returns `bytes` `Uint8Array`, up to 64 MiB).
    pub response_type: Option<HttpResponseType>,
}
impl_record!(HttpRequest, ["url", "method", "headers", "body", "json", "basicAuth", "timeout", "responseType"], [], ["bytes"]);

/// An HTTP answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HttpResponse {
    /// A 2xx status.
    pub ok: bool,
    /// The HTTP status. 0 when nothing answered.
    pub status: i64,
    /// Response headers, with lowercase names.
    pub headers: BTreeMap<String, String>,
    /// The body as text.
    pub text: String,
    /// The body as JSON, when it is JSON.
    pub json: Option<Value>,
    /// Why it failed.
    pub error: Option<String>,
}
impl_record!(HttpResponse, ["ok", "status", "headers", "text", "json", "error"], [], ["bytes"]);

/// A process to start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ProcessSpec {
    /// The program, as a path or a name on PATH.
    pub program: String,
    /// Its arguments, passed as they are, without a shell.
    #[serde(default, deserialize_with = "crate::lenient::opt_seq")]
    pub args: Option<Vec<String>>,
    /// Variables to add to the app's environment.
    pub env: Option<BTreeMap<String, String>>,
    /// Its working folder.
    pub cwd: Option<String>,
    /// Written to its stdin first. Stdin then closes unless `keepStdin` is set.
    pub stdin: Option<String>,
    /// Keeps stdin open for `Write`.
    pub keep_stdin: Option<bool>,
    /// Seconds before the host kills it.
    pub timeout: Option<f64>,
    /// How it encodes its output. Defaults to UTF-8, or UTF-16LE when its first output reads as that.
    pub encoding: Option<TextEncoding>,
    /// Sends stderr to a file rather than a pipe, read back as one `stderr` chunk as it exits: for programs that never exit after writing to a stderr pipe, as Windows' OpenSSH does after a failure.
    pub stderr_file: Option<bool>,
    /// When true, the child process is detached and is not killed when the plugin disposes or the app quits.
    pub detached: Option<bool>,
}
impl_record!(ProcessSpec, ["program", "args", "env", "cwd", "stdin", "keepStdin", "timeout", "encoding", "stderrFile", "detached"], [], []);

/// How a process ended.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ProcessExit {
    /// Its exit code, when it has one.
    pub code: Option<i64>,
    /// Why it could not start.
    pub error: Option<String>,
    /// Its timeout killed it.
    pub timed_out: bool,
    /// `Kill`, or the plugin going away, ended it.
    pub killed: bool,
}
impl_record!(ProcessExit, ["code", "error", "timedOut", "killed"], [], []);

/// A finished process and all its output.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ProcessOutput {
    /// It ran and exited with 0.
    pub ok: bool,
    /// Its exit code.
    pub code: Option<i64>,
    /// Everything it wrote to stdout.
    pub stdout: String,
    /// Everything it wrote to stderr.
    pub stderr: String,
    /// Why it could not start.
    pub error: Option<String>,
    /// Its timeout killed it.
    pub timed_out: bool,
}
impl_record!(ProcessOutput, ["ok", "code", "stdout", "stderr", "error", "timedOut"], [], []);
