//! Line-delimited JSON wire protocol between `crates/browser-pane` and `opencode-browser-engine`.

mod messages;
pub use messages::{EngineMsg, HostMsg};

use rune::{Cursor, KeyPlatform, Mods, PointerButton};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MOD_SHIFT: u8 = 1 << 0;
pub const MOD_CTRL: u8 = 1 << 1;
pub const MOD_ALT: u8 = 1 << 2;
pub const MOD_CMD: u8 = 1 << 3;

/// The keys held, for the engine: Control, Alt, Shift and Meta (⌘, or the Windows key). `cmd` is
/// the primary key reported beside its own flag (`ctrl` off macOS, `logo` on it), so it adds
/// nothing unless an event names it alone (a script), where it stands for the primary key.
pub fn pack_mods(m: Mods) -> u8 {
    let mac = KeyPlatform::current() == KeyPlatform::Mac;
    let scripted = m.cmd && !m.ctrl && !m.logo;
    let mut bits = 0;
    if m.shift {
        bits |= MOD_SHIFT;
    }
    if m.ctrl || (scripted && !mac) {
        bits |= MOD_CTRL;
    }
    if m.alt {
        bits |= MOD_ALT;
    }
    if m.logo || (scripted && mac) {
        bits |= MOD_CMD;
    }
    bits
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerBtn {
    #[default]
    Primary,
    Secondary,
    Middle,
}

impl From<PointerButton> for PointerBtn {
    fn from(b: PointerButton) -> Self {
        match b {
            PointerButton::Secondary => Self::Secondary,
            PointerButton::Middle => Self::Middle,
            _ => Self::Primary,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorKind {
    #[default]
    Default,
    Pointer,
    Text,
    Crosshair,
    ResizeColumn,
    ResizeRow,
    Grab,
    Grabbing,
    NotAllowed,
    Move,
}

impl CursorKind {
    pub fn to_rune(self) -> Cursor {
        match self {
            Self::Default => Cursor::Default,
            Self::Pointer => Cursor::Pointer,
            Self::Text => Cursor::Text,
            Self::Crosshair => Cursor::Crosshair,
            Self::ResizeColumn => Cursor::ResizeColumn,
            Self::ResizeRow => Cursor::ResizeRow,
            Self::Grab => Cursor::Grab,
            Self::Grabbing => Cursor::Grabbing,
            Self::NotAllowed => Cursor::NotAllowed,
            Self::Move => Cursor::Move,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabSnapshot {
    pub tab_id: u64,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    pub cursor: CursorKind,
    /// Why the page shows no document: Chromium's net error for a main-frame load that failed, or
    /// `page_crashed` when its renderer went away. An engine from before it sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_error: Option<String>,
    /// Site favicon as a bounded `data:image/png;base64,...` data URL (`UP-109` `#65094`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    /// Isolation scope of this tab (with proxy credentials stripped), preserved across reconnects.
    #[serde(default, skip_serializing_if = "ContextKind::is_default")]
    pub context: ContextKind,
    /// Set on isolated `oc-preview://` tabs so browser chrome marks them as previews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<PreviewKindTag>,
    /// Whether this tab is agent-driven (preserved across reconnects).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_driven: bool,
    /// Counts main-frame document loads (`on_load_start`); unchanged by same-document URL changes.
    #[serde(default)]
    pub document: u64,
    /// Whether this tab has active audio playback (`HTMLMediaElement` / `AudioContext` via
    /// `TabMediaGate`) or active camera/microphone capture (`DisplayHandler::on_media_access_change`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub audible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewKindTag {
    Local,
    Remote,
    Artifact,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreviewSpec {
    Local { root: String, document: String },
    Remote { root: String, session_prefix: String, document: String },
    Artifact { artifact_id: String, path: String },
}

/// An element chosen with the visual element picker (`Overlay.setInspectMode`), ready to insert
/// as an `@eN` reference in the session composer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PickedElement {
    pub tab_id: u64,
    pub eref: String,
    pub backend_node_id: i64,
    pub selector: String,
    pub label: String,
    pub role: Option<String>,
    pub name: Option<String>,
    pub text: Option<String>,
    pub rect: [f32; 4],
}

/// Live toolbar button snapshot for one loaded extension (`apps/browser-engine/src/extensions/mod.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionActionSnapshot {
    pub ext_id: String,
    pub name: String,
    pub version: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub badge_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_text_color: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// A human download awaiting an OS Save dialog choice in the host app (`EngineMsg::DownloadSaveRequest`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadSaveRequest {
    pub tab_id: u64,
    pub id: u64,
    pub name: String,
    pub mime: String,
    pub executable: bool,
}

/// A file a page downloaded, kept in the engine's private downloads folder for the agent's tools
/// (Desktop's browser keeps them the same way: `gui-plugins/src/browser/files.ts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DownloadFile {
    /// `file_<n>`, unique in the engine's run.
    pub id: String,
    /// The name the page gave it.
    pub name: String,
    pub mime: String,
    /// Bytes received so far.
    pub bytes: u64,
    pub state: DownloadState,
    /// Where it is on this computer.
    pub path: String,
    /// Why it failed: `too_large` (over 5 MiB, Desktop's limit), `canceled`, or Chromium's
    /// interrupt reason (`network_failed`, `file_no_space`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Source URL captured by the engine in `on_before_download` before any post-download redirect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    Pending,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageDialog {
    pub id: u64,
    pub kind: DialogKind,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub default_text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
    Leave,
}

impl DialogKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Alert => "alert",
            Self::Confirm => "confirm",
            Self::Prompt => "prompt",
            Self::Leave => "leave",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionKind {
    Camera,
    Microphone,
    Location,
    Notifications,
    ClipboardRead,
}

impl PermissionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Location => "location",
            Self::Notifications => "notifications",
            Self::ClipboardRead => "clipboard-read",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SitePermissionEntry {
    pub origin: String,
    pub kind: PermissionKind,
    pub allow: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionPrompt {
    pub id: u64,
    pub origin: String,
    pub top_origin: String,
    pub kinds: Vec<PermissionKind>,
    #[serde(default)]
    pub is_media: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthChallenge {
    pub id: u64,
    pub origin: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub realm: String,
    pub scheme: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionMenuItemKind {
    #[default]
    Normal,
    Checkbox,
    Radio,
    Separator,
}

fn default_menu_enabled() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionMenuItem {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub kind: ExtensionMenuItemKind,
    #[serde(default)]
    pub checked: bool,
    #[serde(default = "default_menu_enabled")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ExtensionMenuItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionMenuGroup {
    pub ext_id: String,
    pub title: String,
    pub items: Vec<ExtensionMenuItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageContextMenu {
    pub id: u64,
    pub x: i32,
    pub y: i32,
    #[serde(default)]
    pub page_url: String,
    #[serde(default)]
    pub frame_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src_url: Option<String>,
    #[serde(default)]
    pub is_image: bool,
    #[serde(default)]
    pub has_image_contents: bool,
    #[serde(default)]
    pub is_editable: bool,
    #[serde(default)]
    pub selection_text: String,
    #[serde(default)]
    pub can_cut: bool,
    #[serde(default)]
    pub can_copy: bool,
    #[serde(default)]
    pub can_paste: bool,
    #[serde(default)]
    pub can_select_all: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub misspelled_word: Option<String>,
    #[serde(default)]
    pub suggestions: Vec<String>,
    /// Current profile spellcheck toggle state (populated when `is_editable && Ready.menu_extras`).
    #[serde(default)]
    pub spellcheck: bool,
    /// Enabled spellcheck BCP-47 dictionary tags (populated when `is_editable && Ready.menu_extras`).
    #[serde(default)]
    pub languages: Vec<String>,
    /// Offerable spellcheck BCP-47 dictionary tags (empty on macOS, as official).
    #[serde(default)]
    pub dictionaries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<ExtensionMenuGroup>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteProxyConfig {
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub realm: Option<String>,
}

impl std::fmt::Debug for RemoteProxyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteProxyConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username.as_ref().map(|_| "<redacted>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("realm", &self.realm)
            .finish()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContextKind {
    #[default]
    Default,
    /// Workspace preview (`oc-preview://`): distinct per `(workspace, grant)`.
    Preview { workspace: String, grant: String },
    /// Artifact preview: distinct namespace from workspace previews.
    Artifact { artifact_id: String },
    /// Per-tab ephemeral private context (keyed strictly by `tab_id`).
    Private,
    /// Per-remote-server isolated context keyed strictly by canonical server identity.
    RemoteServer {
        #[serde(alias = "partition")]
        server_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proxy: Option<RemoteProxyConfig>,
    },
}

impl ContextKind {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Default)
    }

    pub fn is_isolated(&self) -> bool {
        !self.is_default()
    }

    pub fn redacted(&self) -> Self {
        match self {
            Self::RemoteServer { server_id, .. } => {
                Self::RemoteServer { server_id: server_id.trim().to_owned(), proxy: None }
            }
            Self::Preview { workspace, grant } => {
                Self::Preview { workspace: workspace.trim().to_owned(), grant: grant.trim().to_owned() }
            }
            Self::Artifact { artifact_id } => Self::Artifact { artifact_id: artifact_id.trim().to_owned() },
            other => other.clone(),
        }
    }

    pub fn is_supported(&self, partitions: bool, remote_proxy: bool) -> bool {
        match self {
            Self::Default => true,
            Self::Preview { .. } | Self::Artifact { .. } | Self::Private => partitions,
            // Remote servers ALWAYS require an authenticated loopback tunnel proxy (never direct).
            Self::RemoteServer { .. } => partitions && remote_proxy,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContextMenuCommand {
    Back,
    Forward,
    Reload,
    HardReload,
    Cut,
    Copy,
    /// Cut routed through the host clipboard (`CopiedText` + `frame.del()`, never touching X11).
    CutToHost,
    /// Copy routed through the host clipboard (`CopiedText`, never touching X11).
    CopyToHost,
    Paste,
    PastePlain,
    SelectAll,
    CopyImage,
    SaveImage {
        url: String,
    },
    ReplaceMisspelling {
        word: String,
    },
    AddToDictionary {
        word: String,
    },
    ToggleSpellcheck,
    ToggleLanguage {
        value: String,
    },
    ExtensionItem {
        ext_id: String,
        item_id: String,
    },
}

fn default_cookie_path() -> String {
    "/".to_owned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CookieSameSite {
    #[default]
    Unspecified,
    NoRestriction,
    Lax,
    Strict,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireCookie {
    /// Leading dot for domain cookies (`.github.com`), bare host for host-only (`github.com`).
    pub host: String,
    pub name: String,
    pub value: String,
    #[serde(default = "default_cookie_path")]
    pub path: String,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    /// Unix timestamp in seconds; `None` for session cookies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<f64>,
    #[serde(default)]
    pub same_site: CookieSameSite,
}
