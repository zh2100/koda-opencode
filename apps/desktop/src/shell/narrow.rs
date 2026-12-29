//! Desktop host adapter for `opencode-feature-narrow` (`features/narrow`).

pub use opencode_feature_narrow::*;

use opencode_kernel::{Feature, KernelBuilder};
use opencode_plugin_spec::PanelMobileKind;
use rune::{El, Tx};
use session_view::palette::Pal;

use crate::{App, Route};

impl NarrowHost for App {
    fn narrow_state(&self) -> &Narrow {
        &self.layout.narrow
    }

    fn narrow_state_mut(&mut self) -> &mut Narrow {
        &mut self.layout.narrow
    }

    fn stage_active(&self) -> bool {
        self.fixture_run.stage.is_some()
    }

    fn settings_open(&self) -> bool {
        App::settings_open(self)
    }

    fn is_home_route(&self) -> bool {
        self.route == Route::Home && !App::settings_open(self)
    }

    fn chrome(&self) -> NarrowChrome {
        let c = crate::view::chrome();
        NarrowChrome { hairline: c.hairline, bottom: c.bottom }
    }

    fn current_entry(&self) -> Option<NarrowTab> {
        match &*self.route {
            Route::Draft(id) => {
                let draft = self.tab(id)?;
                Some(NarrowTab { uid: draft.uid(), title: crate::tabs::draft_title(self.draft_text(id).as_deref()), is_draft: true, status: None })
            }
            Route::Session { id, server } => {
                let root = self.root_of(id);
                let title = self.session(root).or_else(|| self.inbox_archived().iter().find(|info| info.id == root))
                    .map(|info| info.title.as_str()).unwrap_or_default();
                Some(NarrowTab { uid: crate::tabs::session_uid(server, root), title: crate::tabs::tab_title(title), is_draft: false, status: self.tab_status(root) })
            }
            Route::Home | Route::Automations => None,
        }
    }

    fn inbox_count(&self) -> usize {
        self.nav_order().len()
    }

    fn inbox_list(&self, p: &Pal) -> El {
        crate::view::inbox::inbox(self, p, (12.0, 12.0))
    }

    fn tab_avatar(&self, p: &Pal, _: &str) -> El {
        let Route::Session { id, .. } = &*self.route else { return rune::el() };
        let Some(info) = self.session(self.root_of(id)) else { return rune::el() };
        let project = self.project_for_session(info);
        crate::icons::badge(self, p, project, &crate::view::project_or_dir(project, &info.directory))
    }

    fn narrow_views(&self) -> Vec<NarrowView> {
        crate::plugin_host::panels::narrow_views(self)
            .into_iter()
            .map(|(id, v)| {
                let icon = {
                    let plugin = id.split_once(':').map_or("", |(p, _)| p);
                    crate::plugin_host::icons::resolve(plugin, v.icon.as_deref().unwrap_or("window-analytics"))
                };
                NarrowView {
                    id,
                    title: v.title,
                    order: v.order,
                    kind: match v.kind {
                        PanelMobileKind::Tab => Kind::Tab,
                        PanelMobileKind::Drawer => Kind::Drawer,
                        _ => Kind::Menu,
                    },
                    icon,
                }
            })
            .collect()
    }

    fn location_trigger(&self, p: &Pal, session_id: &str) -> Option<El> {
        let info = self.session(session_id)?;
        let project = self.project_for_session(info);
        let name = crate::view::project_or_dir(project, &info.directory);
        let worktree = info
            .parent
            .is_none()
            .then(|| crate::view::location::worktree_name(self, project, &info.directory))
            .flatten();
        let collapse = if info.parent.is_some() { 2 } else { 0 };
        Some(crate::view::location::trigger(self, p, project, &name, worktree.as_deref(), collapse))
    }

    fn render_narrow_panel(&self, p: &Pal, session_id: &str, view: &str, view_title: Option<&str>, width: f32) -> El {
        let Some(reg) = self.resolve_side_region() else { return rune::el() };
        let fallback;
        let plugin_tab = crate::panels::split_panel_key(view).and_then(|(plugin, tab)| {
            let title = view_title?;
            let provider = self.find_panel(plugin)?;
            Some((provider, crate::panels::PanelTabDesc::new(tab, title)))
        });
        let (provider, tab) = match plugin_tab {
            Some((provider, tab)) => {
                fallback = tab;
                (provider, &fallback)
            }
            None => {
                let stored = self.kernel.slots.get(&crate::panels::SIDE).sessions.get(self.panel_root(session_id)).map(|st| &st.tab_state.tabs);
                let active = stored.and_then(|t| t.active.clone()).filter(|k| k.starts_with(&format!("{view}:")));
                match active
                    .as_deref()
                    .and_then(|k| reg.entry(k))
                    .or_else(|| reg.entries.iter().find(|e| e.plugin == view && !e.tab.hidden))
                {
                    Some(e) => (e.provider, &e.tab),
                    None => {
                        let Some(provider) = self.find_panel(view) else { return rune::el() };
                        fallback = crate::panels::PanelTabDesc::new("", "");
                        (provider, &fallback)
                    }
                }
            }
        };
        let ctx = crate::panels::PanelViewCtx {
            plugin: provider.plugin,
            session_id: &reg.view_session,
            directory: &reg.directory,
            project_id: &reg.project_id,
            pane: crate::panels::SessionPane::Side,
            pane_size: (width, 600.0),
            env_scale: 1.0,
            tab,
            visible: true,
            focused: self.kernel.slots.get(&crate::panels::SIDE).focus.is_focused(),
            mobile: true,
        };
        provider.render(self, p, &ctx)
    }

    fn on_enter_narrow_view(&mut self, session_id: &str, view: &str, tx: &mut Tx) {
        if view == "terminal:main" && self.active_session_id() == Some(session_id) {
            self.first_terminal(tx);
        }
    }

    fn sync_narrow_review_wrap(&mut self) {
        let wrap = self.settings.mobile_diff_wrap;
        if self.kernel.slots.get(&crate::review::REVIEW).sessions.values().any(|sr| sr.narrow.wraps_otherwise(wrap)) {
            for sr in self.kernel.slots.get_mut(&crate::review::REVIEW).sessions.values_mut() {
                sr.narrow.set_wrap(wrap);
            }
        }
    }

    fn open_settings(&mut self) {
        App::open_settings(self);
    }

    fn new_session(&mut self, tx: &mut Tx) {
        App::new_session(self, tx);
    }

    fn toggle_home(&mut self, tx: &mut Tx) {
        App::toggle_home(self, tx);
    }
}

impl App {
    pub fn narrow(&self) -> bool {
        narrow(self)
    }

    pub fn shows_sidebar(&self) -> bool {
        shows_sidebar(self)
    }

    pub fn narrow_view(&self) -> &str {
        narrow_view(self)
    }

    pub fn select_narrow_view(&mut self, session: &str, view: &str, tx: &mut Tx) {
        select_narrow_view(self, session, view, tx);
    }

    pub fn place_narrow(&mut self, session: &str, key: &str, was: (crate::panels::state::Visibility, bool)) -> bool {
        if place_narrow(self, session, key) {
            let st = self.session_side_mut(session);
            (st.visibility, st.bottom_open) = was;
            return true;
        }
        false
    }

    pub fn tabs_drawer(&mut self, event: TabsEvent, tx: &mut Tx) {
        tabs_drawer(self, event, tx);
    }

    pub fn more_drawer(&mut self, event: MoreEvent, tx: &mut Tx) {
        more_drawer(self, event, tx);
    }
}

/// Kernel feature registration for narrow-window layout and drawers.
pub struct NarrowFeature;

impl Feature<App> for NarrowFeature {
    fn id(&self) -> &'static str {
        "feature.narrow"
    }

    fn register(&self, builder: &mut KernelBuilder<App>) {
        builder.register_overlay(
            opencode_kernel::OverlayRegistration::<App>::new("narrow.sheet")
                .with_render(crate::overlays::layer::SURFACE_POPOVER, |s, cx| {
                    let p = crate::palette::pal(s.dark(cx));
                    sheet::layer(s, p, cx)
                })
                // Visually at the bottom (SURFACE_POPOVER), kept in `key_band::POPUP` after
                // `overlay.popup` and ahead of `key_band::MODAL` to preserve existing key
                // precedence (flagged for review).
                .with_key_in(crate::overlays::key_band::POPUP, |s, ev, tx| key(s, ev, tx))
                .after_key("overlay.popup"),
        );
        // Update the drawer after the sidebar responds to the window width.
        builder
            .schedule(crate::tick::stage::REACT_SHELL, "narrow.poll", |s, now, tx| poll(s, now, tx))
            .after("layout_state.poll");
    }
}
