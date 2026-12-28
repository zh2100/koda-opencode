//! Data the host and plugins pass each other (part 2).
//! Generated from crates/opencode-plugin-spec/contract.json by `cargo run -p opencode-plugin-spec -- --write`. Do not edit.

#![allow(unused_imports)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;
use crate::{ColorSpec, impl_record};

/// A button on a toast.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ToastAction {
    /// The button's label.
    pub label: String,
    /// Shows this path in the system's file manager.
    pub reveal_path: Option<String>,
    /// Opens this URL in the system's browser.
    pub open_url: Option<String>,
    /// Its look: `primary` (the default) or `secondary`.
    pub variant: Option<ToastActionVariant>,
}
impl_record!(ToastAction, ["label", "revealPath", "openUrl", "variant"], ["run"], []);

/// What a toast shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ToastSpec {
    /// The headline.
    pub title: String,
    /// More detail under the title.
    pub description: Option<String>,
    /// The tone. Defaults to `default`.
    pub variant: Option<ToastVariant>,
    /// An icon before the title.
    pub icon: Option<String>,
    /// Seconds before it closes. Ignored when `persistent`. Defaults to 5.
    pub duration: Option<f64>,
    /// Stays until the user or `Dismiss` closes it.
    pub persistent: Option<bool>,
    /// Buttons, in order.
    #[serde(default, deserialize_with = "crate::lenient::opt_seq")]
    pub actions: Option<Vec<ToastAction>>,
}
impl_record!(ToastSpec, ["title", "description", "variant", "icon", "duration", "persistent", "actions"], [], []);

/// Where to open one of this plugin's popovers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct PopoverOpenSpec {
    /// The popover's id, from `ctx.AddPopover`.
    pub id: String,
    /// The `key` of the element it opens beside.
    pub anchor_key: String,
    /// The `key` of the button that opens it, which takes focus back when it closes (Kobalte's `onCloseAutoFocus`), however it was opened. Defaults to what had focus when it opened.
    pub trigger_key: Option<String>,
    /// The anchor's side. Defaults to below.
    pub side: Option<Side>,
    /// Alignment along that side. Defaults to start.
    pub align: Option<Align>,
    /// Points between the anchor and the popover.
    pub gap: Option<f64>,
    /// Passed to the popover's render as `props.data`.
    pub data: Option<BTreeMap<String, Value>>,
    /// How it appears.
    pub transition: Option<Transition>,
}
impl_record!(PopoverOpenSpec, ["id", "anchorKey", "triggerKey", "side", "align", "gap", "data", "transition"], [], []);

/// One entry of a menu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct MenuEntry {
    /// Defaults to `item`.
    pub kind: Option<MenuEntryKind>,
    /// An item's id, returned when the user picks it.
    pub id: Option<String>,
    /// An item's label, or a group's title.
    pub title: Option<String>,
    /// An item's icon.
    pub icon: Option<String>,
    /// Muted text at an item's end.
    pub detail: Option<String>,
    /// A published command id whose shortcut the item shows.
    pub keybind: Option<String>,
    /// A literal shortcut the item shows, such as `"mod+plus"`, when no command has it.
    pub keys: Option<String>,
    /// False shows the item disabled. Defaults to true.
    pub enabled: Option<bool>,
    /// A destructive item.
    pub danger: Option<bool>,
    /// Shows a check mark.
    pub checked: Option<bool>,
    /// Nested submenu entries opened beside this row.
    #[serde(default, deserialize_with = "crate::lenient::opt_seq")]
    pub children: Option<Vec<MenuEntry>>,
}
impl_record!(MenuEntry, ["kind", "id", "title", "icon", "detail", "keybind", "keys", "enabled", "danger", "checked", "children"], [], []);

/// A menu to open beside an element or at window coordinates.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct MenuOpenSpec {
    /// The `key` of the element it opens beside (optional when `x` and `y` are provided).
    pub anchor_key: Option<String>,
    /// Window X coordinate in logical points when opening at a point.
    pub x: Option<f64>,
    /// Window Y coordinate in logical points when opening at a point.
    pub y: Option<f64>,
    /// Its entries.
    #[serde(deserialize_with = "crate::lenient::seq")]
    pub items: Vec<MenuEntry>,
    /// Its accessible name.
    pub label: Option<String>,
    /// The anchor's side. Defaults to below.
    pub side: Option<Side>,
    /// Alignment along that side. Defaults to start.
    pub align: Option<Align>,
    /// Its minimum width in points.
    pub min_width: Option<f64>,
    /// Its width in points.
    pub width: Option<f64>,
}
impl_record!(MenuOpenSpec, ["anchorKey", "x", "y", "items", "label", "side", "align", "minWidth", "width"], [], []);

/// A new session's draft, opened with `Layout.OpenDraft`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct DraftSpec {
    /// The server it runs on: a `ServerInfo.key`. Defaults to the server this window works with.
    pub server_key: Option<String>,
    /// Its workspace folder on that server.
    pub directory: String,
    /// Text typed into its composer.
    pub prompt: Option<String>,
}
impl_record!(DraftSpec, ["serverKey", "directory", "prompt"], [], []);

/// How to open a panel tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct OpenPanelOptions {
    /// The session. Defaults to the routed session.
    pub session_id: Option<String>,
    /// The tab of an instance panel.
    pub instance: Option<String>,
    /// Opens the tab without selecting it or switching the narrow-screen view.
    pub background: Option<bool>,
    /// How the side region opens.
    pub transition: Option<Transition>,
    /// How to place or activate the panel tab (`open`, `preview`, `append`, or `select`).
    pub mode: Option<OpenPanelMode>,
}
impl_record!(OpenPanelOptions, ["sessionId", "instance", "background", "transition", "mode"], [], []);

/// A local link the app routes to a link handler.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Link {
    /// The target: a path, a URL or a `file://` link.
    pub href: String,
    /// The plugin that produced the linked item.
    pub origin: Option<String>,
    /// The path is a known workspace file, not a guess from text.
    pub exact: Option<bool>,
    /// Must not switch the narrow-screen view.
    pub background: Option<bool>,
    /// The workspace-relative folder the link was written in.
    pub base: Option<String>,
    /// The session the link belongs to.
    pub session_id: Option<String>,
}
impl_record!(Link, ["href", "origin", "exact", "background", "base", "sessionId"], [], []);

/// A system notification. It follows the user's notification settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct NotificationSpec {
    /// Optional deduplication key. Reusing an id deduplicates repeats and cross-window alerts.
    pub id: Option<String>,
    /// The title.
    pub title: String,
    /// The text under it.
    pub body: Option<String>,
    /// Clicking it opens this session.
    pub session_id: Option<String>,
    /// Optional server key paired with `sessionId` when clicking the notification.
    pub server: Option<String>,
    /// Follows the user's Agent (`default`) or Errors (`error`) notification preference.
    pub variant: Option<NotificationVariant>,
    /// Plays the user's notification sound.
    pub sound: Option<bool>,
}
impl_record!(NotificationSpec, ["id", "title", "body", "sessionId", "server", "variant", "sound"], ["onClick"], []);

/// The window's theme.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ThemeInfo {
    /// The theme's key.
    pub id: String,
    /// Its display name.
    pub name: String,
    /// The color scheme in use.
    pub scheme: ColorScheme,
}
impl_record!(ThemeInfo, ["id", "name", "scheme"], [], []);

/// Where a file was saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct SaveResult {
    /// Its path.
    pub path: Option<String>,
    /// Why it could not be saved.
    pub error: Option<String>,
}
impl_record!(SaveResult, ["path", "error"], [], []);

/// A file's text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ReadResult {
    /// Its text, as UTF-8.
    pub text: Option<String>,
    /// Why it could not be read.
    pub error: Option<String>,
}
impl_record!(ReadResult, ["text", "error"], [], []);

/// An app that can open a path, such as an editor or a file manager.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct OpenInApp {
    /// Its id, for `Workspace.OpenIn`.
    pub id: String,
    /// Its display name.
    pub name: String,
}
impl_record!(OpenInApp, ["id", "name"], [], ["icon"]);

/// A diff's size.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct DiffTotals {
    /// Changed files.
    pub files: i64,
    /// Added lines.
    pub added: i64,
    /// Removed lines.
    pub removed: i64,
}
impl_record!(DiffTotals, ["files", "added", "removed"], [], []);

/// One changed file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct DiffFile {
    /// Its path.
    pub path: String,
    /// `added`, `modified`, `deleted` or `renamed`.
    pub status: String,
    /// Added lines.
    pub added: i64,
    /// Removed lines.
    pub removed: i64,
}
impl_record!(DiffFile, ["path", "status", "added", "removed"], [], []);

/// Which changes to open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct DiffOpenSpec {
    /// The session.
    pub session_id: String,
    /// What to compare.
    pub source: DiffSource,
    /// A `turn` source's user message.
    pub message_id: Option<String>,
}
impl_record!(DiffOpenSpec, ["sessionId", "source", "messageId"], [], []);

/// A terminal session to start on the server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct TerminalSpec {
    /// The workspace folder.
    pub directory: String,
    /// The shell's working folder. Defaults to `directory`.
    pub cwd: Option<String>,
    /// Its initial title.
    pub title: Option<String>,
    /// A program to run instead of the user's shell.
    pub command: Option<String>,
    /// Its arguments.
    #[serde(default, deserialize_with = "crate::lenient::opt_seq")]
    pub args: Option<Vec<String>>,
}
impl_record!(TerminalSpec, ["directory", "cwd", "title", "command", "args"], [], []);

/// One terminal of a session, as its tab lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct TerminalInfo {
    /// The server's id for it.
    pub id: String,
    /// Its title, as the shell or a rename set it. Empty before the server names it.
    pub title: String,
    /// Its place among the session's terminals, from 1: what a default title says.
    pub number: i64,
    /// Listed only to hold a restored tab until the server lists the session's terminals.
    pub hidden: bool,
}
impl_record!(TerminalInfo, ["id", "title", "number", "hidden"], [], []);

/// How `Workspace.OpenFile` opens a file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct OpenFileOptions {
    /// Opens it in the preview tab, which the next preview replaces, instead of a kept one.
    pub preview: Option<bool>,
    /// The first line to select and scroll into view, from 1.
    pub start_line: Option<i64>,
    /// The last line to select. Defaults to `startLine`.
    pub end_line: Option<i64>,
}
impl_record!(OpenFileOptions, ["preview", "startLine", "endLine"], [], []);

/// The terminal tab `Terminal.OpenAsync` showed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct TerminalOpened {
    /// The terminal's id; `null | undefined` when the session has none and can't start one.
    pub id: Option<String>,
    /// Where a session's first terminal opens (Settings > Terminal): `side` or `bottom`.
    pub placement: String,
}
impl_record!(TerminalOpened, ["id", "placement"], [], []);

/// A page to open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct BrowserOpenSpec {
    /// The URL, or a local `:port`. Defaults to `about:blank`.
    pub url: String,
    /// The session whose side region gets the page's tab. Defaults to the routed session.
    pub session_id: Option<String>,
    /// Opens the tab without moving the keyboard: focus stays where it is.
    pub background: Option<bool>,
    /// The side-region pane (`side`, `split`, or `bottom`) to open the page's tab in.
    pub pane: Option<String>,
}
impl_record!(BrowserOpenSpec, ["url", "sessionId", "background", "pane"], [], []);

/// Where to show a page's tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct BrowserShowOptions {
    /// The session whose side region shows it. Defaults to the routed session.
    pub session_id: Option<String>,
    /// Selects the tab without moving the keyboard.
    pub background: Option<bool>,
}
impl_record!(BrowserShowOptions, ["sessionId", "background"], [], []);

/// One page of a session, as its tab lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct BrowserTabInfo {
    /// The host's id for it.
    pub id: String,
    /// Its address; empty for a blank page.
    pub url: String,
    /// Its title; empty before the page names itself.
    pub title: String,
    /// The page exists. A stored tab the engine never opened in this run is listed, not open.
    pub open: bool,
}
impl_record!(BrowserTabInfo, ["id", "url", "title", "open"], [], []);

/// Where the browser engine stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct BrowserEngine {
    /// Its state.
    pub state: BrowserEngineState,
    /// Why it failed, for `failed`.
    pub message: Option<String>,
    /// The engine that runs (or last ran) keeps a page's downloads for `BrowserTab.Files`; false before one has run, and for an engine from before downloads.
    pub downloads: bool,
    /// The engine that runs (or last ran) confines frame and sub-resource requests to the page's URL policy; false before one has run, and for an engine from before URL policy.
    pub policy: bool,
}
impl_record!(BrowserEngine, ["state", "message", "downloads", "policy"], [], []);

/// An element the user picked in a page with the element picker.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct BrowserPick {
    /// The page.
    pub tab_id: String,
    /// The element's `@eN` reference.
    pub r#ref: String,
    /// A CSS selector for it.
    pub selector: String,
}
impl_record!(BrowserPick, ["tabId", "ref", "selector"], [], []);

/// Where the app updater stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct UpdaterState {
    /// The phase.
    pub phase: UpdaterPhase,
    /// The available version.
    pub version: Option<String>,
    /// Download progress, 0 to 1.
    pub progress: Option<f64>,
    /// The release notes, as Markdown.
    pub notes: Option<String>,
    /// Why it failed.
    pub error: Option<String>,
}
impl_record!(UpdaterState, ["phase", "version", "progress", "notes", "error"], [], []);

/// A QR code's module matrix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct QrCode {
    /// Modules per side.
    pub size: i64,
    /// `size * size` modules, row by row: true is dark.
    #[serde(deserialize_with = "crate::lenient::seq")]
    pub modules: Vec<bool>,
    /// Its dark modules inside a 4-module quiet zone, as an icon `ui.icon` draws crisp at any size in its color.
    pub icon: String,
}
impl_record!(QrCode, ["size", "modules", "icon"], [], []);

/// Options for `Audio.StartCaptureAsync`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct AudioCaptureOptions {
    /// Optional input device id from `Audio.ListInputDevicesAsync`. Defaults to the system default microphone.
    pub device_id: Option<String>,
    /// Target sample rate in Hz (clamped to 8000..48000). Defaults to 16000.
    pub sample_rate: Option<i64>,
    /// Target channel count (1 mono or 2 stereo). Defaults to 1.
    pub channels: Option<i64>,
    /// Output buffer encoding (`wav` or `pcm16`). Defaults to `wav`.
    pub format: Option<AudioCaptureFormat>,
    /// Maximum recording duration in seconds (clamped to 1..600). Defaults to 120.
    pub max_seconds: Option<i64>,
}
impl_record!(AudioCaptureOptions, ["deviceId", "sampleRate", "channels", "format", "maxSeconds"], [], []);

/// One line of the plugin console.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ConsoleLine {
    /// The plugin that wrote it.
    pub plugin: String,
    /// How serious it is.
    pub level: ConsoleLevel,
    /// What it says. An error's traceback follows its first line.
    pub message: String,
    /// The `.js` file the message names, such as `init.js`.
    pub file: Option<String>,
    /// The line in `file`.
    pub line: Option<i64>,
    /// A `file://` link to that line, when the plugin runs from a folder.
    pub href: Option<String>,
    /// How many times it was written in a row.
    pub count: i64,
}
impl_record!(ConsoleLine, ["plugin", "level", "message", "file", "line", "href", "count"], [], []);
