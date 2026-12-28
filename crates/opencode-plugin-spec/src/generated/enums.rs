//! The contract's string enums.
//! Generated from crates/opencode-plugin-spec/contract.json by `cargo run -p opencode-plugin-spec -- --write`. Do not edit.

use crate::string_enum;

string_enum! {
    /// Which half of a plugin runs the code.
    pub enum Half {
        /// One instance per window: the plugin's UI.
        Window = "window",
        /// One instance per process: workers, processes and shared state.
        App = "app",
    }
}

string_enum! {
    /// The operating system the host runs on.
    pub enum Platform {
        /// Windows.
        Windows = "windows",
        /// macOS.
        Macos = "macos",
        /// Linux.
        Linux = "linux",
        /// A browser host.
        Web = "web",
    }
}

string_enum! {
    /// The app build's release channel.
    pub enum Channel {
        /// A development build.
        Local = "local",
        /// A dev release build.
        Dev = "dev",
        /// A beta build.
        Beta = "beta",
        /// A production build.
        Prod = "prod",
    }
}

string_enum! {
    /// A light or dark color scheme.
    pub enum ColorScheme {
        /// Light.
        Light = "light",
        /// Dark.
        Dark = "dark",
    }
}

string_enum! {
    /// A status color for an icon or a pill.
    pub enum Tone {
        /// Done or passing.
        Success = "success",
        /// Needs attention.
        Warning = "warning",
        /// Failed or blocked.
        Danger = "danger",
        /// Under way, in the accent color.
        Accent = "accent",
    }
}

string_enum! {
    /// A toast's tone.
    pub enum ToastVariant {
        /// Neutral information.
        Default = "default",
        /// Something finished. Shows a check icon unless the toast sets `icon`.
        Success = "success",
        /// Something failed.
        Error = "error",
        /// Something is in progress. Use it with `persistent` and dismiss the toast when the work ends.
        Loading = "loading",
    }
}

string_enum! {
    /// The section of Settings › Shortcuts that lists a command.
    pub enum CommandSection {
        /// App-wide commands.
        General = "general",
        /// Commands on the current session.
        Session = "session",
        /// Moving between views and tabs.
        Navigation = "navigation",
        /// Model and agent choice.
        Model = "model",
        /// The terminal.
        Terminal = "terminal",
        /// The composer.
        Prompt = "prompt",
    }
}

string_enum! {
    /// Where a panel's narrow-screen view is offered.
    pub enum PanelMobileKind {
        /// A tab of the narrow view switcher, beside Session. It replaces the conversation.
        Tab = "tab",
        /// A row of the switcher's More drawer. It replaces the conversation.
        Menu = "menu",
        /// A row of the More drawer that opens inside the drawer, over the conversation.
        Drawer = "drawer",
    }
}

string_enum! {
    /// A host menu a menu item joins.
    pub enum MenuName {
        /// The + menu before the side panel's tabs, and the New tab view.
        SessionPanel = "session.panel",
        /// The Add server menu in Settings › Servers.
        ServerAdd = "server.add",
        /// The menu of each server row in Settings › Servers. `run` receives the row's server key.
        ServerRow = "server.row",
        /// A timeline message's action and context menu. `when`, `enabled`, and `run` receive the message id (and optional context object `{ sessionId, messageId, role, text }`).
        SessionMessage = "session.message",
    }
}

string_enum! {
    /// A submenu of the app menu bar.
    pub enum MenubarMenu {
        /// The app menu.
        App = "app",
        /// File.
        File = "file",
        /// Edit.
        Edit = "edit",
        /// View.
        View = "view",
        /// Go.
        Go = "go",
        /// Window.
        Window = "window",
        /// Help.
        Help = "help",
    }
}

string_enum! {
    /// A fixed place in the app's shell that a slot fills.
    pub enum SlotName {
        /// A full-width strip under the window content, above toasts.
        WindowBottom = "window.bottom",
        /// The end of the session header, before the usage numbers.
        SessionHeader = "session.header",
        /// Rows in the session's project and location menu.
        SessionLocationMenu = "session.location.menu",
        /// The actions after the side panel's tabs.
        SessionPanelEnd = "session.panel.end",
        /// The top of the side panel's New tab view, above its launchers.
        SessionPanelNew = "session.panel.new",
        /// Below the launchers of the side panel's New tab view, before Recently closed.
        SessionPanelNewList = "session.panel.new.list",
        /// Rendered in the Home view above the session list. Receives `{ server?, directory? }`.
        HomeMain = "home.main",
        /// Rendered directly below the new-session (draft) composer. Receives `{ server?, directory? }`.
        NewSessionComposerAfter = "new-session.composer.after",
        /// Rendered beneath each assistant turn in the session timeline. Receives `{ sessionId, messageId, model?, provider?, inputTokens, outputTokens, reasoningTokens, cacheReadTokens, cacheWriteTokens, cost, steps, completed }`.
        SessionMessageFooter = "session.message.footer",
        /// Custom rows appended to a timeline message's action and context menu. Receives `{ sessionId, messageId, role, text }`.
        SessionMessageMenu = "session.message.menu",
        /// Rendered as a custom section in the left navigation sidebar. Receives `{ server?, directory? }`.
        SidebarSection = "sidebar.section",
        /// Compact action area in the left navigation sidebar header. Receives `{ server?, directory? }`.
        SidebarHeader = "sidebar.header",
        /// A full-window overlay layer drawn above window chrome (for splash screens, HUDs and visual effects). Receives `{ server?, directory?, sessionId? }`.
        WindowOverlay = "window.overlay",
    }
}

string_enum! {
    /// A host settings page a settings page can add a section to.
    pub enum HostSettingsPage {
        /// Settings › General.
        General = "general",
        /// Settings › Servers.
        Servers = "servers",
    }
}

string_enum! {
    /// Where a contributed server stands.
    pub enum ServerState {
        /// Not running.
        Stopped = "stopped",
        /// Starting up.
        Starting = "starting",
        /// Waiting for the user to sign in.
        Auth = "auth",
        /// Reachable. `http` holds its endpoint.
        Ready = "ready",
        /// Could not start.
        Failed = "failed",
        /// Runs a version this app does not support.
        Incompatible = "incompatible",
    }
}

string_enum! {
    /// Where a plugin's panel tab is in a session.
    pub enum PanelState {
        /// Not in the session's tab strip.
        Closed = "closed",
        /// In the strip, not selected.
        Listed = "listed",
        /// Selected in its pane, with the side region hidden.
        Selected = "selected",
        /// Selected, with the side region on screen.
        Visible = "visible",
    }
}

string_enum! {
    /// How a layout change moves.
    pub enum Transition {
        /// The app's own motion.
        Default = "default",
        /// Lands at once, without motion.
        None = "none",
    }
}

string_enum! {
    /// How hover and press fills change.
    pub enum HoverTransition {
        /// The app's own fade.
        Default = "default",
        /// Lands at once.
        Instant = "instant",
    }
}

string_enum! {
    /// A side of an anchor.
    pub enum Side {
        /// Above.
        Top = "top",
        /// Below.
        Bottom = "bottom",
        /// Before, in left-to-right text.
        Left = "left",
        /// After, in left-to-right text.
        Right = "right",
    }
}

string_enum! {
    /// Alignment along an edge or an axis.
    pub enum Align {
        /// The start edge.
        Start = "start",
        /// Centered.
        Center = "center",
        /// The end edge.
        End = "end",
    }
}

string_enum! {
    /// How a stack places its children across its axis.
    pub enum UiAlign {
        /// At the start.
        Start = "start",
        /// Centered.
        Center = "center",
        /// At the end.
        End = "end",
        /// Stretched to fill. The default.
        Stretch = "stretch",
    }
}

string_enum! {
    /// How a stack places its children along its axis.
    pub enum UiJustify {
        /// Packed at the start. The default.
        Start = "start",
        /// Packed in the center.
        Center = "center",
        /// Packed at the end.
        End = "end",
        /// The first and last child at the edges, equal space between.
        Between = "between",
    }
}

string_enum! {
    /// How a `ui.frame` container arranges its children.
    pub enum UiDirection {
        /// A vertical stack. The default.
        Col = "col",
        /// A horizontal stack.
        Row = "row",
        /// No axis: children stack on top of each other.
        Box = "box",
    }
}

string_enum! {
    /// The edge of a panel its file sidebar sits on.
    pub enum PanelSidebarSide {
        /// The inline start: left in a left-to-right layout.
        Start = "start",
        /// The inline end: right in a left-to-right layout.
        End = "end",
    }
}

string_enum! {
    /// Which picker overlay the composer currently has open.
    pub enum ComposerPicker {
        /// The agent picker.
        Agent = "agent",
        /// The model picker.
        Model = "model",
        /// The model effort/variant picker.
        Effort = "effort",
        /// The model speed picker, for a model the server offers at faster or slower speeds.
        Speed = "speed",
        /// The draft project picker.
        Project = "project",
    }
}

string_enum! {
    /// A text weight.
    pub enum FontWeight {
        /// 400.
        Regular = "regular",
        /// 500.
        Medium = "medium",
        /// 600.
        Semibold = "semibold",
        /// 700.
        Bold = "bold",
    }
}

string_enum! {
    /// One of the user's font choices.
    pub enum FontFamily {
        /// The interface font.
        Sans = "sans",
        /// The code font.
        Mono = "mono",
    }
}

string_enum! {
    /// A button's look, as the app's own buttons.
    pub enum ButtonVariant {
        /// A filled neutral button. The default.
        Neutral = "neutral",
        /// A high-contrast filled button.
        Contrast = "contrast",
        /// An `accent` filled button.
        Primary = "primary",
        /// No fill until hovered.
        Ghost = "ghost",
        /// A ghost button with a muted label.
        GhostMuted = "ghost-muted",
        /// A bordered button.
        Outline = "outline",
        /// A destructive action.
        Danger = "danger",
        /// Primary form submission button.
        Submit = "submit",
    }
}

string_enum! {
    /// A control's size.
    pub enum ControlSize {
        /// Compact.
        Small = "small",
        /// The default.
        Normal = "normal",
        /// Large.
        Large = "large",
    }
}

string_enum! {
    /// A shadow from the app's elevation scale.
    pub enum Elevation {
        /// Slightly above the page: cards.
        Raised = "raised",
        /// Floats over content: popovers and menus.
        Floating = "floating",
        /// Over everything: dialogs.
        Overlay = "overlay",
    }
}

string_enum! {
    /// An element's accessibility role.
    pub enum Role {
        /// No role.
        None = "none",
        /// A group of related elements.
        Group = "group",
        /// A landmark region. Give it a `label`.
        Region = "region",
        /// A button.
        Button = "button",
        /// A link.
        Link = "link",
        /// An on and off switch.
        Switch = "switch",
        /// A checkbox.
        Checkbox = "checkbox",
        /// A radio button.
        Radio = "radio",
        /// A tab.
        Tab = "tab",
        /// A list.
        List = "list",
        /// A list item.
        Listitem = "listitem",
        /// A heading.
        Heading = "heading",
        /// An image. Give it a `label`.
        Img = "img",
        /// A live status message.
        Status = "status",
        /// A countdown or clock, which assistive technology leaves unannounced as it changes.
        Timer = "timer",
        /// An urgent message that assistive technology announces at once, such as a failure.
        Alert = "alert",
    }
}

string_enum! {
    /// The state of a contract another plugin provides.
    pub enum LiveState {
        /// Its provider is still loading or reloading.
        Pending = "pending",
        /// Provided. `Get` returns it.
        Active = "active",
        /// Its provider is off, absent, or does not run on this platform.
        Inactive = "inactive",
        /// Its provider failed to load or stopped.
        Failed = "failed",
    }
}

string_enum! {
    /// The state of a cached server read.
    pub enum ResourceStatus {
        /// Not answered yet. Holds the previous answer while a newer read loads.
        Loading = "loading",
        /// Answered.
        Ready = "ready",
        /// Failed. `error` says why.
        Error = "error",
    }
}

string_enum! {
    /// An HTTP method.
    pub enum HttpMethod {
        /// GET.
        Get = "GET",
        /// POST.
        Post = "POST",
        /// PUT.
        Put = "PUT",
        /// PATCH.
        Patch = "PATCH",
        /// DELETE.
        Delete = "DELETE",
        /// HEAD.
        Head = "HEAD",
    }
}

string_enum! {
    /// A process's output stream.
    pub enum ProcessStream {
        /// Standard output.
        Stdout = "stdout",
        /// Standard error.
        Stderr = "stderr",
    }
}

string_enum! {
    /// How a process encodes its output.
    pub enum TextEncoding {
        /// UTF-8. The default.
        Utf8 = "utf8",
        /// UTF-16 little-endian, such as `wsl.exe` on Windows.
        Utf16le = "utf16le",
    }
}

string_enum! {
    /// How a diff lays out its changes.
    pub enum DiffMode {
        /// Old and new side by side.
        Split = "split",
        /// One column.
        Unified = "unified",
    }
}

string_enum! {
    /// What a diff compares.
    pub enum DiffSource {
        /// The working tree against HEAD.
        Git = "git",
        /// The branch against its merge base.
        Branch = "branch",
        /// One session turn's changes.
        Turn = "turn",
        /// An in-memory custom diff created with `Diff.FromFiles` or `Diff.FromPatch`.
        Custom = "custom",
    }
}

string_enum! {
    /// How a diff's read went.
    pub enum DiffStatus {
        /// Not read yet, or a newer read is in flight.
        Loading = "loading",
        /// Read. `Files` holds the changes.
        Ready = "ready",
        /// The folder is not under version control.
        NoVcs = "no-vcs",
        /// The server can't be reached.
        Offline = "offline",
        /// The read failed. `Retry` reads again.
        Error = "error",
    }
}

string_enum! {
    /// How a file or folder changed.
    pub enum ChangeKind {
        /// Added.
        Add = "add",
        /// Deleted.
        Del = "del",
        /// Modified, or a folder whose files changed in more than one way.
        Mix = "mix",
    }
}

string_enum! {
    /// A pane of the session's side region.
    pub enum PanelPane {
        /// The side pane. The default.
        Side = "side",
        /// The bottom pane, under the conversation and the side pane.
        Bottom = "bottom",
        /// Where Settings › Terminal places a new terminal: the side or the bottom pane.
        Dock = "dock",
    }
}
