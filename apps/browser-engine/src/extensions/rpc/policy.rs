use super::*;

/// Exact finite allow-list of supported shimmed event names (prevents unbounded `subscribers` OOM;
/// `review-rd274.md` §4).
pub(in crate::extensions) fn is_supported_event(name: &str) -> bool {
    matches!(
        name,
        "tabs.onCreated"
            | "tabs.onRemoved"
            | "tabs.onUpdated"
            | "tabs.onActivated"
            | "windows.onCreated"
            | "windows.onRemoved"
            | "windows.onFocusChanged"
            | "windows.onBoundsChanged"
            | "action.onClicked"
            | "webNavigation.onBeforeNavigate"
            | "webNavigation.onCommitted"
            | "webNavigation.onDOMContentLoaded"
            | "webNavigation.onCompleted"
            | "webNavigation.onErrorOccurred"
            | "webNavigation.onReferenceFragmentUpdated"
            | "webNavigation.onHistoryStateUpdated"
            | "contextMenus.onClicked"
            | "notifications.onClicked"
            | "notifications.onClosed"
            | "commands.onCommand"
    )
}

pub(in crate::extensions) fn is_event_allowed(manifest: &ExtensionManifest, name: &str) -> bool {
    if !is_supported_event(name) {
        return false;
    }
    let required: Option<&str> = if name.starts_with("webNavigation.") {
        Some("webNavigation")
    } else if name.starts_with("contextMenus.") {
        Some("contextMenus")
    } else if name.starts_with("notifications.") {
        Some("notifications")
    } else {
        None
    };
    required.is_none_or(|perm| manifest.has_permission(perm))
}

/// Exact method allow-list enforced in Rust before every shimmed RPC call (`review-rd274.md` §4).
pub(in crate::extensions) fn is_api_allowed(manifest: &ExtensionManifest, name: &str) -> bool {
    let required: Option<&str> = match name {
        "webNavigation.getFrame" | "webNavigation.getAllFrames" => Some("webNavigation"),
        "contextMenus.create" | "contextMenus.update" | "contextMenus.remove" | "contextMenus.removeAll" => {
            Some("contextMenus")
        }
        "notifications.create"
        | "notifications.update"
        | "notifications.clear"
        | "notifications.getAll"
        | "notifications.getPermissionLevel" => Some("notifications"),
        "cookies.getAllCookieStores" | "cookies.getPartitionKey" => Some("cookies"),
        "sidePanel.setOptions"
        | "sidePanel.getOptions"
        | "sidePanel.setPanelBehavior"
        | "sidePanel.getPanelBehavior"
        | "sidePanel.open"
        | "sidePanel.close" => Some("sidePanel"),
        "fontSettings.getFontList" | "fontSettings.getFont" | "fontSettings.setFont" | "fontSettings.clearFont" => {
            Some("fontSettings")
        }
        "history.search"
        | "history.getVisits"
        | "history.addUrl"
        | "history.deleteUrl"
        | "history.deleteRange"
        | "history.deleteAll" => Some("history"),
        "bookmarks.get"
        | "bookmarks.getChildren"
        | "bookmarks.getRecent"
        | "bookmarks.getTree"
        | "bookmarks.getSubTree"
        | "bookmarks.search"
        | "bookmarks.create"
        | "bookmarks.move"
        | "bookmarks.update"
        | "bookmarks.remove"
        | "bookmarks.removeTree" => Some("bookmarks"),
        "sessions.getRecentlyClosed" | "sessions.getDevices" | "sessions.restore" => Some("sessions"),
        "search.query" => Some("search"),
        "downloads.download"
        | "downloads.search"
        | "downloads.pause"
        | "downloads.resume"
        | "downloads.cancel"
        | "downloads.getFileIcon"
        | "downloads.open"
        | "downloads.show"
        | "downloads.showDefaultFolder"
        | "downloads.erase"
        | "downloads.removeFile"
        | "downloads.acceptDanger"
        | "downloads.setUiOptions"
        | "downloads.setShelfEnabled" => Some("downloads"),
        "management.getSelf"
        | "management.getAll"
        | "management.uninstallSelf"
        | "management.getPermissionWarningsByManifest" => None,
        "management.get"
        | "management.setEnabled"
        | "management.uninstall"
        | "management.launchApp"
        | "management.createAppShortcut"
        | "management.setLaunchType"
        | "management.getPermissionWarningsById"
        | "management.generateAppForLink" => None,
        "identity.getAuthToken"
        | "identity.getProfileUserInfo"
        | "identity.getAccounts"
        | "identity.removeCachedAuthToken"
        | "identity.clearAllCachedAuthTokens"
        | "identity.launchWebAuthFlow"
        | "identity.getRedirectURL" => Some("identity"),
        "tabs.query"
        | "tabs.get"
        | "tabs.getCurrent"
        | "tabs.create"
        | "tabs.update"
        | "tabs.remove"
        | "tabs.reload"
        | "tabs.highlight"
        | "windows.get"
        | "windows.getCurrent"
        | "windows.getLastFocused"
        | "windows.getAll"
        | "windows.create"
        | "windows.update"
        | "windows.remove"
        | "action.setTitle"
        | "action.getTitle"
        | "action.setIcon"
        | "action.setPopup"
        | "action.getPopup"
        | "action.setBadgeText"
        | "action.getBadgeText"
        | "action.setBadgeBackgroundColor"
        | "action.getBadgeBackgroundColor"
        | "action.setBadgeTextColor"
        | "action.getBadgeTextColor"
        | "action.enable"
        | "action.disable"
        | "action.isEnabled"
        | "action.getUserSettings"
        | "action.openPopup"
        | "permissions.getAll"
        | "permissions.contains"
        | "permissions.request"
        | "permissions.remove"
        | "commands.getAll"
        | "webRequest.handlerBehaviorChanged"
        | "extension.isAllowedFileSchemeAccess"
        | "extension.isAllowedIncognitoAccess"
        | "extension.setUpdateUrlData"
        | "runtime.openOptionsPage" => None,
        other if parse_privacy_call(other).is_some() => Some("privacy"),
        _ => return false,
    };
    required.is_none_or(|perm| manifest.has_permission(perm))
}
