//! A restored subagent shares its root's panel before the server lists its ancestors.
//! `tabs.recent.key` also serves as Home's return destination. Only the matching
//! `routeSessionId` proves a parent relationship (packages/app/src/shell/tabs/tabs.tsx).

use opencode_kit::servers::{ServerKey, TabKey};
use rune::Tracked;

use crate::{App, Route};

#[derive(Debug, Default)]
pub enum PageTab {
    #[default]
    Unsaid,
    Held { server: ServerKey, session: String, root: String },
}

enum Event<'a> {
    Restore(&'a Route, Option<&'a TabKey>, Option<&'a str>),
    Leave,
}

fn step(state: &mut PageTab, event: Event<'_>) {
    match event {
        Event::Restore(Route::Session { server, id }, Some(TabKey::Session { server: on, session_id }), Some(child))
            if server == on && id == child && id != session_id => {
                *state = PageTab::Held { server: server.clone(), session: id.clone(), root: session_id.clone() };
            }
        _ => *state = PageTab::Unsaid,
    }
}

pub(crate) fn restore(s: &mut App, key: Option<&TabKey>, child: Option<&str>) {
    step(&mut s.launch.page_tab, Event::Restore(&s.route, key, child));
}

pub(crate) fn left(s: &mut App) {
    if let PageTab::Held { server, session, .. } = &Tracked::untracked(&s.launch).page_tab
        && (s.route.server() != Some(server) || !s.route.is_session(session))
    {
        step(&mut s.launch.page_tab, Event::Leave);
    }
}

pub(crate) fn root_of<'a>(s: &'a App, sid: &'a str) -> &'a str {
    match &Tracked::untracked(&s.launch).page_tab {
        PageTab::Held { server, session, root } if session == sid && s.route.server() == Some(server)
            && (crate::servers::runtime::active(s) != server || s.missing_ancestor(sid).is_some()) => root,
        _ => s.root_of(sid),
    }
}
