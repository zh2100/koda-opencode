use opencode_kit::client::PathAttachment;
use opencode_kit::model::Attachment;
use rune::{El, KeyEvent, TextEdit, Transition, Tx, spacer};

use crate::TimelineHost;
use crate::palette::Pal;

/// Host hooks for the shared session composer. Defaults give a minimal host auto-grow,
/// attachment chips, image paste, `+` attach button, and Send / Stop with ~20 lines of glue,
/// while letting OpenCode (Rune) plug in its pickers, slash/mention menus, queue face, and dictation.
pub trait ComposerHost: TimelineHost {
    fn composer_edit(&self) -> &TextEdit;
    fn composer_edit_mut(&mut self) -> &mut TextEdit;

    fn composer_busy(&self) -> bool {
        self.active_session_id()
            .is_some_and(|id| self.is_session_live(id))
    }
    fn composer_send(&mut self, tx: &mut Tx);
    fn composer_send_in_place(&mut self, tx: &mut Tx) {
        self.composer_send(tx);
    }
    fn composer_shift_held(&self) -> bool {
        false
    }
    fn composer_stop(&mut self, tx: &mut Tx);

    fn composer_attachments(&self) -> &[Attachment] {
        &[]
    }
    fn composer_remove_attachment(&mut self, _identity: &str) {}
    fn composer_paste_attachment(&mut self, _attachment: Attachment) -> bool {
        false
    }
    /// Files pasted from the clipboard (Finder's ⌘C); true when the host attached them.
    fn composer_paste_files(&mut self, _files: &[std::path::PathBuf]) -> bool {
        false
    }
    fn composer_pick_attachment(&mut self, _tx: &mut Tx) {}

    fn composer_path_attachments(&self) -> &[PathAttachment] {
        &[]
    }
    fn composer_remove_path_attachment(&mut self, _path: &str) {}
    /// Uploads still copying, by id, file name and percent sent.
    fn composer_uploading(&self) -> Vec<(String, String, u32)> {
        Vec::new()
    }
    /// The upload card's cancel.
    fn composer_cancel_upload(&mut self, _id: &str) {}
    fn composer_quote_chips(&self, _p: &Pal) -> Vec<El> {
        Vec::new()
    }
    fn composer_has_extra_payload(&self) -> bool {
        false
    }

    /// The key of the suggestion row the composer's popover highlights (`@`, `/`), which the
    /// prompt names as its active descendant while focus stays in it.
    fn composer_active_option(&self) -> Option<String> {
        None
    }
    fn composer_placeholder(&self) -> String {
        opencode_i18n::t!("ui.promptInput.placeholder.normal", slash = "/", at = "@")
    }
    /// Optional inline plugin ghost text `(text, kind)` (`"suggestion" | "hint" | "status"`),
    /// hidden while IME composing and rendered without shifting composer layout height.
    fn composer_ghost_text(&self) -> Option<(&str, &str)> {
        None
    }
    fn composer_shell_mode(&self) -> bool {
        false
    }
    /// The host renders the touch actions below the window, independently of the editor.
    fn composer_docked_actions(&self) -> bool {
        false
    }
    /// The app's spell checking setting (Desktop's `spellcheck`): the prompt marks misspelled
    /// words while it is on, outside shell mode (`editor.tsx:318`).
    fn composer_spellcheck(&self) -> bool {
        false
    }
    fn composer_dictating(&self) -> bool {
        false
    }
    /// The composer sits on docks above it (`data-dock-border-underlay`, a session's): a 0.5 pt
    /// ring of the page's colour under its elevation masks the tray edges it overlaps.
    fn composer_border_underlay(&self) -> bool {
        false
    }
    /// A queued prompt is open in the composer for an edit: Return confirms it, never stops.
    fn composer_editing(&self) -> bool {
        false
    }
    fn composer_face(&self, _p: &Pal) -> Option<Vec<El>> {
        None
    }
    fn composer_face_transition(&self) -> Transition {
        Transition::none()
    }
    /// Whether the face draws its own surfaces (the Classic question's raised body over its
    /// footer tray), so the composer's card steps back while it shows.
    fn composer_face_bare(&self) -> bool {
        false
    }
    fn composer_toolbar_items(&self, _p: &Pal, _scope: &str, _queues: bool) -> Vec<El> {
        vec![spacer().key("room").h(28.0).min_w(0.0)]
    }
    fn composer_below_toolbar(&self, _p: &Pal) -> Option<El> {
        None
    }
    /// The height the composer holds while previews of other sizes replace its draft (Desktop's
    /// history list keeps the height it opened over, `editor.tsx:249`).
    fn composer_held_height(&self) -> Option<f32> {
        None
    }
    fn composer_on_change(&mut self, _tx: &mut Tx) {}
    fn composer_set_hovered(&mut self, _hovered: bool) {}
    fn composer_on_key(&mut self, _ev: &KeyEvent, _tx: &mut Tx) -> bool {
        false
    }
    /// Right-click on an inline mention pill inside the composer (`El::on_pill_secondary`).
    fn composer_on_pill_secondary(
        &mut self,
        _id: &str,
        _press: rune::PointerPress,
        _tx: &mut Tx,
    ) -> bool {
        false
    }
}
