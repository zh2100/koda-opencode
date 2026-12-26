//! Static settings search catalog.

use super::*;


/// Desktop's rows, by page (`search-catalog.ts`).
pub(super) type Row = (
    Page,
    &'static str,
    opencode_i18n::Key,
    Option<opencode_i18n::Key>,
    Option<opencode_i18n::Key>,
    &'static str,
);

pub(super) const TIMELINE: Option<opencode_i18n::Key> = Some(key!("settings.timeline.title"));
pub(super) const NOTIFICATIONS: Option<opencode_i18n::Key> =
    Some(key!("settings.general.section.notifications"));
pub(super) const SOUNDS: Option<opencode_i18n::Key> = Some(key!("settings.general.section.sounds"));

pub(super) const ROWS: &[Row] = &[
    (
        Page::General,
        "settings-language",
        key!("settings.general.row.language.title"),
        None,
        None,
        "",
    ),
    (
        Page::General,
        "settings-shared-side-panel",
        key!("settings.general.row.sharedSidePanel.title"),
        Some(key!("settings.general.section.general")),
        Some(key!("settings.general.row.sharedSidePanel.description")),
        "right side panel review sidebar persist keep open sessions switch",
    ),
    (
        Page::General,
        "settings-new-session-start",
        key!("rune.settings.newSession.startIn.title"),
        None,
        Some(key!("rune.settings.newSession.startIn.description")),
        "new session start project default directory folder",
    ),
    (
        Page::General,
        "settings-new-session-worktree",
        key!("rune.settings.newSession.worktree.title"),
        None,
        Some(key!("rune.settings.newSession.worktree.defaultDescription")),
        "worktree workspace checkout new last used",
    ),
    (
        Page::General,
        "settings-auto-accept-permissions",
        key!("command.permissions.autoaccept.enable"),
        None,
        Some(key!("settings.permissions.autoAccept.default.description")),
        "permissions approve allow auto accept default",
    ),
    (
        Page::General,
        "settings-timeline-detail",
        key!("settings.timeline.detail"),
        TIMELINE,
        None,
        "thinking reasoning tools timeline summary detailed",
    ),
    (
        Page::General,
        "settings-background-activity",
        key!("settings.timeline.row.backgroundActivity.title"),
        TIMELINE,
        Some(key!("settings.timeline.row.backgroundActivity.description")),
        "capsule panel subagent shell background activity position alignment hidden left center right",
    ),
    (
        Page::General,
        "settings-timeline-width",
        key!("settings.timeline.row.width.title"),
        TIMELINE,
        Some(key!("settings.timeline.row.width.description")),
        "column line length measure narrow focused comfortable wide readability",
    ),
    (
        Page::General,
        "settings-fold-user-messages",
        key!("settings.timeline.row.foldUserMessages.title"),
        TIMELINE,
        Some(key!("settings.timeline.row.foldUserMessages.description")),
        "fold collapse long messages prompts read more",
    ),
    (
        Page::General,
        "settings-show-turn-diffs",
        key!("settings.timeline.row.turnDiffs.title"),
        TIMELINE,
        Some(key!("settings.timeline.row.turnDiffs.description")),
        "",
    ),
    (
        Page::General,
        "settings-wrap-code-blocks",
        key!("settings.timeline.row.wrapCodeBlocks.title"),
        TIMELINE,
        Some(key!("settings.timeline.row.wrapCodeBlocks.description")),
        "code wrap lines horizontal scroll",
    ),
    (
        Page::General,
        "settings-scroll-to-bottom-on-submit",
        key!("rune.settings.timeline.row.scrollToBottomOnSubmit.title"),
        TIMELINE,
        Some(key!(
            "rune.settings.timeline.row.scrollToBottomOnSubmit.description"
        )),
        "scroll bottom jump submit send stay in place",
    ),
    #[cfg(not(target_arch = "wasm32"))]
    (
        Page::General,
        "settings-file-links",
        key!("rune.settings.timeline.row.fileLinks.title"),
        TIMELINE,
        Some(key!("rune.settings.timeline.row.fileLinks.description")),
        "file link click open reveal finder explorer folder side panel viewer",
    ),
    (
        Page::General,
        "settings-show-custom-agents",
        key!("settings.general.row.showCustomAgents.title"),
        Some(key!("settings.general.section.general")),
        None,
        "",
    ),
    (
        Page::General,
        "settings-follow-up-behavior",
        key!("settings.general.row.followUpBehavior.title"),
        None,
        None,
        "queue steer follow up",
    ),
    (
        Page::General,
        "settings-question-submit-key",
        key!("settings.general.row.questionSubmitKey.title"),
        None,
        None,
        "question answer enter shift submit send keyboard newline multiline custom",
    ),
    (
        Page::General,
        "settings-pinch-zoom",
        key!("settings.general.row.pinchZoom.title"),
        None,
        None,
        "",
    ),
    (
        Page::General,
        "settings-spellcheck",
        key!("settings.general.row.spellcheck.title"),
        None,
        None,
        "spelling spell check dictionary",
    ),
    #[cfg(not(target_arch = "wasm32"))]
    (
        Page::General,
        "settings-keep-service-running",
        key!("settings.general.row.keepServiceRunning.title"),
        None,
        None,
        "background service server quit exit close tray stop",
    ),
    (
        Page::General,
        "settings-mobile-diff-wrap",
        key!("plugin.review.settings.wrapLines.title"),
        None,
        None,
        "diff wrap lines",
    ),
    (
        Page::Experimental,
        "settings-tab-groups",
        key!("settings.experimental.row.tabGroups.title"),
        None,
        Some(key!("settings.experimental.row.tabGroups.description")),
        "tab groups server project colors drag organize search sessions",
    ),
    (
        Page::Experimental,
        "settings-sidebar-sections",
        key!("rune.settings.experimental.row.sidebarSections.title"),
        None,
        Some(key!(
            "rune.settings.experimental.row.sidebarSections.description"
        )),
        "sections select multiple batch group headers collapse side tabs",
    ),
    (
        Page::Experimental,
        "settings-question-composer",
        key!("settings.experimental.row.questionComposer.title"),
        None,
        Some(key!(
            "settings.experimental.row.questionComposer.description"
        )),
        "question answers composer dock redesign",
    ),
    (
        Page::Experimental,
        "settings-new-code-mode-timeline",
        key!("settings.experimental.row.newCodeModeTimeline.title"),
        None,
        Some(key!(
            "settings.experimental.row.newCodeModeTimeline.description"
        )),
        "new code mode timeline flatten execute scripts tools",
    ),
    (
        Page::Experimental,
        "settings-smooth-timeline",
        key!("rune.settings.experimental.row.smoothTimeline.title"),
        None,
        Some(key!(
            "rune.settings.experimental.row.smoothTimeline.description"
        )),
        "motion animation pending working queue steer tray delivery",
    ),
    (
        Page::Experimental,
        "settings-readability",
        key!("rune.settings.experimental.row.readability.title"),
        None,
        Some(key!(
            "rune.settings.experimental.row.readability.description"
        )),
        "readability contrast line width measure typography halation font",
    ),
    (
        Page::Experimental,
        "settings-snooze-tabs",
        key!("rune.settings.experimental.row.snoozeTabs.title"),
        None,
        Some(key!(
            "rune.settings.experimental.row.snoozeTabs.description"
        )),
        "snooze later remind hide tabs away come back timer",
    ),
    (
        Page::Experimental,
        "settings-sidebar-organize",
        key!("settings.experimental.row.sidebarOrganize.title"),
        None,
        Some(key!(
            "settings.experimental.row.sidebarOrganize.description"
        )),
        "vertical side tabs projects recents organize sidebar",
    ),
    (
        Page::Appearance,
        "settings-color-scheme",
        key!("settings.general.row.colorScheme.title"),
        None,
        None,
        "dark mode light mode system",
    ),
    (
        Page::Appearance,
        "settings-theme",
        key!("settings.general.row.theme.title"),
        None,
        None,
        "",
    ),
    (
        Page::Appearance,
        "settings-ui-font",
        key!("settings.general.row.uiFont.title"),
        None,
        None,
        "interface typeface",
    ),
    (
        Page::Appearance,
        "settings-code-font",
        key!("settings.general.row.font.title"),
        None,
        None,
        "code typeface",
    ),
    (
        Page::Appearance,
        "settings-terminal-font",
        key!("settings.general.row.terminalFont.title"),
        None,
        None,
        "terminal typeface",
    ),
    (
        Page::Appearance,
        "settings-zoom",
        key!("settings.appearance.row.zoom.title"),
        None,
        None,
        "scale size text font larger bigger accessibility",
    ),
    (
        Page::Appearance,
        "settings-reduce-motion",
        key!("settings.appearance.row.reduceMotion.title"),
        None,
        None,
        "animation accessibility",
    ),
    (
        Page::Appearance,
        "settings-text-renderer",
        key!("rune.textRendering.title"),
        None,
        Some(key!("rune.textRendering.description")),
        "font antialiasing smoothing windfoil directwrite cleartype retina",
    ),
    (
        Page::Notifications,
        "settings-notifications-agent",
        key!("settings.general.notifications.agent.title"),
        NOTIFICATIONS,
        Some(key!("settings.general.notifications.agent.description")),
        "desktop notifications agent",
    ),
    (
        Page::Notifications,
        "settings-notifications-permissions",
        key!("settings.general.notifications.permissions.title"),
        NOTIFICATIONS,
        Some(key!(
            "settings.general.notifications.permissions.description"
        )),
        "desktop notifications permissions",
    ),
    (
        Page::Notifications,
        "settings-notifications-questions",
        key!("settings.general.notifications.questions.title"),
        NOTIFICATIONS,
        Some(key!("settings.general.notifications.questions.description")),
        "desktop notifications questions mcp elicitation input",
    ),
    (
        Page::Notifications,
        "settings-notifications-errors",
        key!("settings.general.notifications.errors.title"),
        NOTIFICATIONS,
        Some(key!("settings.general.notifications.errors.description")),
        "desktop notifications errors",
    ),
    (
        Page::Notifications,
        "settings-sounds-agent",
        key!("settings.general.sounds.agent.title"),
        SOUNDS,
        Some(key!("settings.general.sounds.agent.description")),
        "sound audio agent",
    ),
    (
        Page::Notifications,
        "settings-sounds-permissions",
        key!("settings.general.sounds.permissions.title"),
        SOUNDS,
        Some(key!("settings.general.sounds.permissions.description")),
        "sound audio permissions",
    ),
    (
        Page::Notifications,
        "settings-sounds-questions",
        key!("settings.general.sounds.questions.title"),
        SOUNDS,
        Some(key!("settings.general.sounds.questions.description")),
        "sound audio questions mcp elicitation input",
    ),
    (
        Page::Notifications,
        "settings-sounds-errors",
        key!("settings.general.sounds.errors.title"),
        SOUNDS,
        Some(key!("settings.general.sounds.errors.description")),
        "sound audio errors",
    ),
    (
        Page::Notifications,
        "settings-sounds-interface",
        key!("settings.general.sounds.interface.title"),
        SOUNDS,
        Some(key!("settings.general.sounds.interface.description")),
        "sound audio interface effects wordmark logo",
    ),
    (
        Page::Models,
        "settings-title-model",
        key!("settings.models.titleModel.title"),
        None,
        Some(key!("settings.models.titleModel.description")),
        "title name thread regenerate ai model automatic small",
    ),
    (
        Page::Servers,
        "settings-shell",
        key!("settings.general.row.shell.title"),
        None,
        Some(key!("settings.general.row.shell.description")),
        "bash zsh powershell",
    ),
];

