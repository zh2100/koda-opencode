use opencode_kit::model::Message;
use opencode_kit::servers::TabKey;
use rune::Tx;
use serde_json::Value;

use crate::pickers::PickerHost as _;
use crate::tabs::{self, ClosedTab, Tab, TabKind};
use crate::{App, Route, TabStatus, shortcuts};

impl App {
    pub(crate) fn save_tabs(&mut self) {
        // Keep titles fresh for sessions outside the loaded list next launch.
        let here = crate::servers::runtime::active(self).clone();
        for t in self.tabs.iter_mut().filter(|t| t.kind == TabKind::Session && t.server == here) {
            if let Some(s) = self.sessions.iter().find(|s| s.id == t.id) {
                t.title = s.title.clone();
                t.directory = s.directory.clone();
            }
        }
        if self.persists() {
            // The mixed list and what `tabs.info` keeps of each, as Desktop's window file has them.
            let (mut list, info): (Vec<_>, serde_json::Map<String, Value>) = self.tabs.iter().map(Tab::to_doc).fold((Vec::new(), serde_json::Map::new()), |(mut list, mut info), (tab, i)| {
                if !i.is_empty() {
                    info.insert(tab.key().encode(), i.to_json());
                }
                list.push(tab.to_json());
                (list, info)
            });
            list.extend(self.kernel.slots.get(&crate::restore::RESTORE).unread_tabs.iter().cloned());
            crate::windows::store::save(&self.window, "tabs", &Value::Array(list));
            crate::windows::store::save(&self.window, "tabs.info", &Value::Object(info));
        }
    }

    /// The server listed its sessions or one session's info: a tab whose saved title or folder that
    /// changed is saved again, so a launch that can't reach the server still names its tabs (it was
    /// saved only when the tabs themselves changed).
    pub(crate) fn note_tab_titles(&mut self) {
        let here = crate::servers::runtime::active(self).clone();
        let stale = self.tabs.iter().filter(|t| t.kind == TabKind::Session && t.server == here).any(|t| {
            self.sessions.iter().find(|s| s.id == t.id).is_some_and(|s| s.title != t.title || s.directory != t.directory)
        });
        if stale {
            self.save_tabs();
        }
    }

    /// Whether `tab` belongs to a visible (non-hidden) server (`tabs.visible`, `opencode#67520`).
    pub(crate) fn tab_visible(&self, tab: &Tab) -> bool {
        !crate::servers::registry::is_hidden(self, &tab.server)
    }

    /// Updates server visibility and immediately leaves any session/draft on a hidden
    /// server (`packages/app/src/shell/tabs/tabs.tsx:373-398`, `opencode#67520`).
    pub(crate) fn set_server_hidden_tx(&mut self, key: &opencode_kit::servers::ServerKey, hidden: bool, tx: &mut Tx) {
        if hidden && !crate::servers::registry::can_hide(self, key) {
            return;
        }
        crate::projects::home::set_hidden(key, hidden);
        if hidden {
            self.leave_hidden_server(tx);
        }
    }

    /// Leaves a session or draft belonging to a hidden server.
    pub(crate) fn leave_hidden_server(&mut self, tx: &mut Tx) {
        let hidden_route = match &*self.route {
            Route::Session { server, .. } => crate::servers::registry::is_hidden(self, server),
            Route::Draft(id) => self.tabs.iter().any(|t| t.is_draft() && t.id == *id && !self.tab_visible(t)),
            Route::Home | Route::Automations => false,
        };
        if hidden_route {
            let next = self.home_return_uid()
                .or_else(|| self.nav_order().into_iter().find(|uid| self.inbox_target_exists(uid)));
            match next {
                Some(uid) => self.nav_select(&uid, tx),
                None => self.go_home(tx),
            }
        }
        let active = crate::servers::runtime::active(self).clone();
        if crate::servers::registry::is_hidden(self, &active)
            && let Some(first) = crate::servers::registry::visible(self).first()
        {
            crate::servers::runtime::switch(self, &first.key());
        }
    }

    /// Reorder the plugin-facing list. Inbox navigation follows its own visible rows.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.save_tabs();
    }

    /// The root of a session's family.
    pub fn root_of<'a>(&'a self, id: &'a str) -> &'a str {
        self.ancestors(id).last().unwrap_or(id)
    }

    /// A tab's mark, from its family's marks (`session_status`): busy while anything in the
    /// family works (unless it's waiting on you), then nothing for the open tab, then attention
    /// before unread.
    pub fn tab_status(&self, id: &str) -> Option<TabStatus> {
        match self.tab(id) {
            Some(t) if !t.is_draft() => self.tab_status_of(t),
            _ => self.status_here(id),
        }
    }

    /// Tab `t`'s mark: on a server the window isn't working against, as of when it last did.
    pub fn tab_status_of(&self, t: &Tab) -> Option<TabStatus> {
        if t.server != *crate::servers::runtime::active(self) {
            return self.checkout.snap(&t.server, &t.id);
        }
        self.status_here(&t.id)
    }

    /// Session `id`'s mark on the server the window works against.
    fn status_here(&self, id: &str) -> Option<TabStatus> {
        let marks = self.marks(id);
        if marks.busy {
            return Some(TabStatus::Busy);
        }
        let here = crate::servers::runtime::active(self);
        if matches!(&*self.route, Route::Session { server, id: open } if server == here && open == id)
            && !crate::session_menu::unread::manual(self, here, id)
        {
            return None;
        }
        if marks.attention {
            return Some(TabStatus::Attention);
        }
        let info = self.session(id).filter(|_| marks.unread)?;
        // As in the inbox, an unread run that failed gets the danger dot.
        Some(if info.outcome.as_deref() == Some("failed") { TabStatus::Failed } else { TabStatus::Unread })
    }

    /// Where the tab `key` names is: its `Tab::uid`, else the draft or session with that id, the
    /// checked-out server's first (a session id alone can name tabs on two keys of one server).
    pub(crate) fn tab_at(&self, key: &str) -> Option<usize> {
        let here = crate::servers::runtime::active(self);
        self.tabs
            .iter()
            .position(|t| t.uid_eq(key))
            .or_else(|| self.tabs.iter().position(|t| t.id == key && (t.is_draft() || t.server == *here)))
            .or_else(|| self.tabs.iter().position(|t| t.id == key))
    }

    /// The tab `key` names (`tab_at`).
    pub(crate) fn tab(&self, key: &str) -> Option<&Tab> {
        self.tab_at(key).map(|i| &self.tabs[i])
    }

    /// Home's button and shortcut return to the session or draft that opened Home.
    pub(crate) fn toggle_home(&mut self, tx: &mut Tx) -> bool {
        if self.route == Route::Home && !self.settings_open() {
            if let Some(uid) = self.home_return_uid() {
                self.gestures.home_return_tab.take();
                self.nav_select(&uid, tx);
            }
            return false;
        }
        self.go_home(tx);
        true
    }

    /// ⇧⌘B and the sidebar toggle in wide windows.
    pub(crate) fn toggle_sidebar(&mut self, tx: &mut Tx) -> bool {
        if !self.shows_sidebar() {
            return false;
        }
        // The side region's contents glide with its edge while the sidebar's flight moves it
        // (`panels::view::region_card`), and land at once again after.
        if self.side_open()
            && let Some(crate::panels::EdgeFlightEffect::WakeAfter(after)) = self
                .kernel
                .slots
                .get_mut(&crate::panels::SIDE)
                .edge_flight
                .step(crate::panels::EdgeFlightEvent::Started { now: *self.clock })
        {
            tx.wake_after(after);
        }
        *self.sidebar_open = !*self.sidebar_open;
        let event = if *self.sidebar_open { crate::layout_state::PeekEvent::DockOpened } else { crate::layout_state::PeekEvent::DockClosed };
        self.peek_event(event, *self.clock);
        if self.peek_state().due().is_some() {
            tx.wake_after(std::time::Duration::from_secs_f64(crate::layout_state::PEEK_HANDOFF_TIMEOUT));
        }
        true
    }

    /// Width reserved for the docked Inbox in a wide window.
    pub(crate) fn sidebar_shown_w(&self) -> f32 {
        if *self.sidebar_open && self.shows_sidebar() { *self.sidebar_w } else { 0.0 }
    }

    /// The open draft's folder, where its session will start; off a draft, the folder last picked.
    pub fn draft_dir(&self) -> &str {
        match &*self.route {
            Route::Draft(id) => self.tabs.iter().find(|t| t.id == *id).map_or(self.default_dir.as_str(), |t| t.directory.as_str()),
            _ => &self.default_dir,
        }
    }

    /// Picks the folder for the open draft (Desktop's `updateDraft`), and for drafts to come.
    pub fn set_draft_dir(&mut self, dir: String) {
        if self.can_reveal_outside() && !dir.is_empty() {
            let _ = self.pinned_local_root(&dir);
        }
        crate::view::draft_location::picked(self, &dir);
        self.forget_new_worktree();
        self.note_destination(&dir, "default");
        let open = match &*self.route {
            Route::Draft(id) => self.tabs.iter_mut().find(|t| t.id == *id && t.directory != dir),
            _ => None,
        };
        if let Some(tab) = open {
            tab.directory = dir.clone();
            self.save_tabs();
        }
        *self.default_dir = dir;
    }

    /// Drops empty draft tabs (other than `keep`) and clears their parked/history entries.
    fn prune_empty_drafts(&mut self, keep: Option<&str>) {
        let stale: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| t.is_draft() && keep != Some(t.id.as_str()) && !self.draft_has_content(&t.id))
            .map(|t| t.id.clone())
            .collect();
        if stale.is_empty() {
            return;
        }
        self.tabs.retain(|t| !stale.iter().any(|id| t.is_draft() && t.id == *id));
        for id in stale {
            self.forget_draft_history(&id);
            let r = self.kernel.slots.get_mut(&crate::restore::RESTORE);
            r.drafts.remove(&id);
            r.parked.remove(&id);
            self.kernel.slots.get_mut(&crate::add_menu::ADD_MENU).park(id, session_view::composer::mode::Mode::Normal);
        }
    }

    /// Adds a "New session" draft tab in the last folder picked and shows it (`newDraft`).
    ///
    /// The Inbox omits inactive empty drafts. Reuse the active one and prune stale drafts.
    pub(crate) fn open_draft_tab(&mut self) -> String {
        let dir = (*self.default_dir).clone();
        let here = crate::servers::runtime::active(self).clone();
        let id = {
            let current_empty = match &*self.route {
                Route::Draft(id) if !self.draft_has_content(id) => {
                    self.tabs.iter().find(|t| t.is_draft() && t.id == *id && t.server == here).map(|t| t.id.clone())
                }
                _ => None,
            };
            self.prune_empty_drafts(current_empty.as_deref());
            if let Some(id) = current_empty {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.is_draft() && t.id == id)
                    && tab.directory != dir
                {
                    tab.directory = dir.clone();
                    self.forget_new_worktree();
                }
                id
            } else {
                let id = tabs::draft_id();
                self.tabs.push(Tab::draft(id.clone(), dir.clone()));
                *self.route = Route::Draft(id.clone());
                id
            }
        };
        let _ = self.show_draft();
        self.apply_default_destination();
        // Official's `LocationProvider` (`workspaces/location.tsx:63-64`) resolves the draft's
        // directory on mount, bumping the project's `time.active` above untouched projects.
        if let Some(pid) = self.project_at(&dir).map(|p| p.id.clone()) {
            self.touch_project(&pid);
        }
        self.composer.focused = self.fixture_run.stage.is_none() && !session_view::style::touch_controls();
        self.save_tabs();
        id
    }

    /// Shows tab `key` (`tab_at`): a session tab opens its session, a draft tab its new-session
    /// page.
    pub fn select_tab(&mut self, key: &str, tx: &mut Tx) {
        #[cfg(feature = "frame-profile")]
        let _profile = crate::tab_profile::scope("select_tab");
        let Some(tab) = self.tab(key).cloned() else { return self.open(key, tx) };
        let changing = self.current_tab().as_deref() != Some(tab.uid().as_str());
        if changing && (tab.is_draft() || tab.server != *crate::servers::runtime::active(self)) {
            crate::shell::memory_reclaim::on_tab_switched(self);
        }
        // The window works against the tab's server from here on (`servers::runtime`).
        crate::servers::runtime::switch(self, &tab.server);
        if !tab.is_draft() {
            return self.open(&tab.id, tx);
        }
        self.close_settings();
        self.close_picker(false);
        *self.opening = None;
        *self.route = Route::Draft(tab.id);
        let _ = self.show_draft();
        if !crate::auto_focus_composer(tx) {
            self.composer.focused = false;
        } else if self.fixture_run.stage.is_none() {
            self.search.focused = false;
            self.kernel.slots.get_mut(&crate::find::FIND).input.focused = false;
            self.kernel.slots.get_mut(&crate::panels::SIDE).focus.blur();
            crate::plugin_host::blur_fields(self);
            self.composer.focused = true;
            tx.focus("prompt", tx.focus_visible());
        }
        tx.settle();
    }

    /// The Inbox lists the new session directly. Retire its draft and return the id for rollback.
    pub(crate) fn promote_draft(&mut self) -> Option<String> {
        let Route::Draft(draft) = (*self.route).clone() else { return None };
        let idx = self.tabs.iter().position(|t| t.id == draft)?;
        self.tabs.remove(idx);
        self.forget_draft_history(&draft);
        self.save_tabs();
        Some(draft)
    }

    /// A start failed: session `id`'s tab turns back into draft `draft` in its place (the
    /// promotion's rollback), or comes back at the end while its page is still showing.
    pub(crate) fn demote_session(&mut self, id: &str, draft: &str, directory: &str) {
        let back = Tab::draft(draft, directory);
        match self.tabs.iter_mut().find(|t| t.id == id) {
            Some(tab) => *tab = back,
            None if self.route == Route::here(id.to_owned()) => self.tabs.push(back),
            None => return,
        }
        self.save_tabs();
    }

    /// Closes tab `key` (`tab_at`).
    pub fn close_tab(&mut self, key: &str, tx: &mut Tx) {
        tx.instant();
        let Some(i) = self.tab_at(key) else { return };
        let uid = self.tabs[i].uid();
        let shown = self.current_tab().as_deref() == Some(uid.as_str());
        let next = shown.then(|| self.nav_order()).and_then(|order| {
            let index = order.iter().position(|k| k == &uid)?;
            order.get(index + 1).or_else(|| order[..index].last()).cloned()
        });
        let tab = self.tabs.remove(i);
        let (id, server, closed_session) = (tab.id.clone(), tab.server.clone(), tab.kind == TabKind::Session);
        match tab.kind {
            TabKind::Session => {
                // Its history goes where its server's sessions are known: the window's own fields
                // while it works against that server.
                crate::servers::runtime::with_server(self, &server, |s| s.forget_history(|s, x| s.root_of(x) == id));
                let prompted = crate::servers::runtime::with_server(self, &server, |s| s.prompted(&id)).unwrap_or(false);
                self.gestures.closed.push(ClosedTab { tab, index: i, prompted });
            }
            // Keep a nonempty draft for the toast's Undo, including attached files.
            TabKind::Draft if self.draft_has_content(&id) => {
                self.forget_draft_history(&id);
                if shown {
                    self.park_shown_draft();
                }
                let now = *self.now_ms;
                self.gestures.closed.push_draft(ClosedTab { tab, index: i, prompted: false }, now);
                crate::undo::offer(self, opencode_i18n::t!("rune.undo.draftClosed"), crate::undo::Undoable::DraftTab { draft: id.clone() });
            }
            // An empty one just goes.
            TabKind::Draft => {
                self.forget_draft_history(&id);
                let r = self.kernel.slots.get_mut(&crate::restore::RESTORE);
                r.drafts.remove(&id);
                r.parked.remove(&id);
                self.kernel.slots.get_mut(&crate::add_menu::ADD_MENU).park(id.clone(), session_view::composer::mode::Mode::Normal);
                if shown {
                    self.drop_shown_draft();
                }
            }
        }
        if shown {
            match next {
                Some(next) => self.nav_select(&next, tx),
                None => {
                    self.close_picker(false);
                    self.go_home(tx);
                    // Desktop leaves nothing focused on Home after its last tab (`fn-key-tab.close`),
                    // where the closed page's focus would fall to New session.
                    tx.blur();
                }
            }
        }
        if closed_session {
            crate::shell::memory_reclaim::on_tab_closed(self, &server, &id, shown);
            let still_open = self.tabs.iter().any(|t| !t.is_draft() && t.id == id)
                || matches!(&*self.route, Route::Session { id: rid, .. } if rid == &id);
            if !still_open {
                self.hibernate_browser_tabs_for_session(&id);
            }
        }
        self.save_tabs();
    }

    /// Reopens closed tab `target` (or the newest), at its old index or, with `append`, at the
    /// end as "Recently closed" does (`reopenClosedTab`).
    pub(crate) fn reopen_closed(&mut self, target: Option<&str>, append: bool, tx: &mut Tx) {
        let visible: std::collections::BTreeSet<_> = crate::servers::registry::visible(self).into_iter().map(|e| e.key()).collect();
        let hidden = crate::projects::home::hidden();
        let Some(entry) = self.gestures.closed.take_skip(&self.tabs, target, |e| hidden.contains(&e.tab.server) && !visible.contains(&e.tab.server)) else { return };
        let at = if append { self.tabs.len() } else { entry.index.min(self.tabs.len()) };
        let (id, uid, draft) = (entry.tab.id.clone(), entry.tab.uid(), entry.tab.is_draft());
        crate::servers::runtime::switch(self, &entry.tab.server);
        self.tabs.insert(at, entry.tab);
        // A draft comes back with what it held (its words and the rest stayed parked).
        if draft { self.select_tab(&uid, tx) } else { self.open(&id, tx) }
        self.save_tabs();
    }

    /// Puts closed tab `target` back at its old index without showing it: the page stays where
    /// it is. Its uid, if it was kept.
    pub(crate) fn put_back_closed(&mut self, target: &str) -> Option<String> {
        let entry = self.gestures.closed.take(&self.tabs, Some(target))?;
        let at = entry.index.min(self.tabs.len());
        let uid = entry.tab.uid();
        self.tabs.insert(at, entry.tab);
        self.save_tabs();
        Some(uid)
    }

    /// Whether session `id` had a prompt, so "Recently closed" lists it once closed (Desktop's
    /// `TabInfo.prompted`). One whose messages never loaded counts when the server has it.
    fn prompted(&self, id: &str) -> bool {
        match self.transcripts.get(id) {
            Some(t) => t.messages.iter().any(|m| matches!(m, Message::User { .. })),
            None => self.session(id).is_some(),
        }
    }

    fn forget_draft_history(&mut self, draft: &str) {
        self.sync_history();
        self.nav.forget(|p| matches!(&p.route, Route::Draft(id) if id == draft));
    }

    /// Open window tabs in strip order as canonical pure-data descriptors.
    pub(crate) fn tab_summaries(&self) -> Vec<opencode_runtime::TabSummary> {
        self.tabs.iter().map(Tab::summary).collect()
    }

    /// The tab the open page belongs to, if any (its `Tab::uid`): a draft's, or the root
    /// session's on the page's server.
    pub(crate) fn current_tab(&self) -> Option<String> {
        match &*self.route {
            Route::Draft(id) => self.tabs.iter().find(|t| t.id == *id).map(Tab::uid),
            Route::Session { id, server } => {
                let root = self.root_of(id);
                self.tabs.iter().find(|t| t.id == root && !t.is_draft() && t.server == *server).map(Tab::uid)
            }
            Route::Home | Route::Automations => None,
        }
    }

    /// Shortcuts follow the same Inbox rows in the sidebar and the narrow drawer
    /// (packages/app/src/shell/titlebar/inbox.tsx, createSessionRowNavigation).
    pub(crate) fn nav_order(&self) -> Vec<String> {
        let ui = self.kernel.slots.get(&crate::restore::RESTORE).inbox;
        let drafts = crate::view::inbox::draft_ids(self);
        self.inbox_order().visible_uids(ui, &drafts)
    }

    /// Keep the full server key across restarts, even before any Inbox rows are loaded.
    pub(crate) fn inbox_key(&self) -> Option<TabKey> {
        match &*self.route {
            Route::Session { id, server } => Some(TabKey::session(server.clone(), self.panel_root(id))),
            Route::Draft(id) => self.tab(id).filter(|t| t.is_draft()).map(Tab::key),
            Route::Home | Route::Automations => None,
        }
    }

    pub(crate) fn nav_current(&self) -> Option<String> {
        match &*self.route {
            Route::Session { id, server } => Some(tabs::session_uid(server, self.panel_root(id))),
            _ => self.current_tab(),
        }
    }

    pub(crate) fn home_return_uid(&self) -> Option<String> {
        let uid = match self.gestures.home_return_tab.as_ref()? {
            TabKey::Draft(id) => id.clone(),
            TabKey::Session { server, session_id } => tabs::session_uid(server, session_id),
        };
        self.inbox_target_exists(&uid).then_some(uid)
    }

    fn inbox_target_exists(&self, uid: &str) -> bool {
        if self.tab(uid).is_some_and(|t| t.is_draft() && self.tab_visible(t)) {
            return true;
        }
        self.find_inbox_target(uid).is_some_and(|(server, _)| !crate::servers::registry::is_hidden(self, &server))
    }

    pub(crate) fn nav_select(&mut self, id: &str, tx: &mut Tx) {
        if self.narrow() { self.tabs_drawer(crate::narrow::TabsEvent::Close, tx); }
        if self.tab(id).is_some_and(Tab::is_draft) {
            self.select_tab(id, tx);
        } else {
            self.open_inbox_session(id, tx);
        }
    }

    /// ⌘1–⌘9: the `n`th Inbox row from the top.
    pub(crate) fn select_nth(&mut self, n: usize, tx: &mut Tx) {
        if let Some(id) = self.nav_order().get(n).cloned() {
            self.nav_select(&id, tx);
            // A numbered pick scrolls the inbox's row into view; stepping doesn't (`inbox.tsx`
            // `navigate(key, reveal)`, `tab-strip.tsx` `createSessionRowNavigation`).
            crate::view::inbox::reveal(self, &id, tx);
        }
    }

    /// ⌃Tab, ⌥↑ and ⌥↓: step through Inbox rows, wrapping (`adjacentTabKey`).
    pub(crate) fn select_adjacent(&mut self, offset: i32, tx: &mut Tx) {
        let order = self.nav_order();
        let order: Vec<&str> = order.iter().map(String::as_str).collect();
        let current = self.nav_current();
        if let Some(id) = shortcuts::adjacent(&order, current.as_deref(), offset, |_| true) {
            self.nav_select(&id, tx);
        }
    }

    /// Previous and next unread session, wrapping within the visible Inbox rows.
    pub(crate) fn select_unread(&mut self, offset: i32, tx: &mut Tx) {
        let order = self.nav_order();
        let Some(current) = self.nav_current().filter(|c| order.contains(c)) else { return };
        let order: Vec<&str> = order.iter().map(String::as_str).collect();
        // In the inbox a row is unread while a result waits to be read: done or failed
        // (`inbox.tsx` `createSessionRowNavigation`'s `unread`, opencode#66327). One that waits
        // on a person stands in Needs attention and isn't stepped to.
        let ui = self.kernel.slots.get(&crate::restore::RESTORE).inbox;
        let unread = |e: &&crate::inbox_model::Entry<'_>| matches!(e.status, crate::inbox_model::InboxStatus::Done | crate::inbox_model::InboxStatus::Failed);
        let unread: Vec<_> = self.inbox_sections().rows(ui).into_iter().filter(unread).map(|e| e.key()).collect();
        let dot = |k: &str| unread.iter().any(|u| u == k);
        if let Some(id) = shortcuts::adjacent(&order, Some(&current), offset, dot) {
            self.nav_select(&id, tx);
        }
    }
}
