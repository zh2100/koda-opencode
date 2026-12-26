//! Worktree lifecycle actions and inspection.

use super::*;

/// Tells the deletes' machine `event` and runs what it asks for.
pub fn dispatch(s: &mut dyn SettingsHost, event: Event) {
    let was_confirming = s.settings_pages().worktrees.delete.confirming();
    let state = std::mem::take(&mut s.settings_pages_mut().worktrees.delete);
    let (next, effects) = delete::step(state, event);
    let is_confirming = next.confirming();
    s.settings_pages_mut().worktrees.delete = next;
    if !was_confirming && is_confirming {
        s.on_overlay_opened(WORKTREE_DELETE_OVERLAY_ID, None);
    } else if was_confirming && !is_confirming {
        s.on_overlay_closed(WORKTREE_DELETE_OVERLAY_ID);
    }
    for e in effects {
        run(s, e);
    }
}

/// Fires the machine's due timers; true when one fired.
pub fn poll(s: &mut dyn SettingsHost, tx: &mut Tx) -> bool {
    if !s.settings_pages().worktrees.delete.removed.is_empty() {
        let keys: Vec<String> = s
            .projects()
            .iter()
            .flat_map(|p| s.project_worktrees(&p.id, &p.directory))
            .map(|d| path::trim(&d).to_owned())
            .collect();
        if s.settings_pages()
            .worktrees
            .delete
            .removed
            .iter()
            .any(|k| !keys.contains(k))
        {
            dispatch(s, Event::InventorySynced { keys });
        }
    }
    let now = s.now_ms();
    if s.settings_pages().worktrees.timers.is_empty() {
        return false;
    }
    let st = &mut s.settings_pages_mut().worktrees;
    let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut st.timers)
        .into_iter()
        .partition(|(at, _)| *at <= now);
    st.timers = later;
    if let Some(next) = st.timers.iter().map(|(at, _)| *at).min() {
        tx.wake_after(std::time::Duration::from_millis((next - now).max(0) as u64));
    }
    for (_, d) in &due {
        let event = match *d {
            Due::Inspect(attempt) => Event::InspectTimedOut { attempt },
            Due::Delete(attempt) => Event::DeleteTimedOut { attempt },
            Due::Collapse(attempt) => {
                // Animate the empty-state wrapper opening when the last collapsed row leaves.
                tx.motion_curve(COLLAPSE);
                Event::CollapseCompleted { attempt }
            }
        };
        dispatch(s, event);
    }
    !due.is_empty()
}

fn timer(s: &mut dyn SettingsHost, ms: i64, due: Due) {
    let at = s.now_ms() + ms;
    s.settings_pages_mut().worktrees.timers.push((at, due));
}

fn stop(s: &mut dyn SettingsHost, due: Due) {
    s.settings_pages_mut()
        .worktrees
        .timers
        .retain(|(_, d)| *d != due);
}

fn run(s: &mut dyn SettingsHost, effect: Effect) {
    match effect {
        Effect::InspectRun {
            attempt,
            directory,
            project_worktree,
            active,
        } => {
            timer(s, delete::INSPECT_TIMEOUT_MS, Due::Inspect(attempt));
            let linked = !sessions_in(s, &directory).is_empty();
            s.spawn_job(SettingsJob::ActiveServer(
                SettingsRequest::InspectWorktree {
                    attempt,
                    directory,
                    project_worktree,
                    active,
                    linked,
                },
            ));
        }
        Effect::InspectStop { attempt } => stop(s, Due::Inspect(attempt)),
        Effect::DeleteRun {
            attempt,
            target,
            force,
            active,
        } => {
            timer(s, delete::DELETE_TIMEOUT_MS, Due::Delete(attempt));
            let linked = !sessions_in(s, &target.directory).is_empty();
            s.spawn_job(SettingsJob::ActiveServer(SettingsRequest::DeleteWorktree {
                attempt,
                target,
                force,
                active,
                linked,
            }));
        }
        Effect::DeleteTimerStop { attempt } => stop(s, Due::Delete(attempt)),
        Effect::CollapseStart { attempt } => timer(s, delete::COLLAPSE_MS, Due::Collapse(attempt)),
        Effect::Finalize { target } => s.list_worktrees(&target.project),
        Effect::ToastSkipped { reason } => {
            let why = match reason {
                Skip::Blocked(i) if i.active => {
                    t!("settings.workspaces.delete.blocked.active").to_owned()
                }
                Skip::Blocked(i) => messages(i).into_iter().next().unwrap_or_default(),
                Skip::Failed(Some(m)) => m,
                Skip::Failed(None) | Skip::TimedOut => t!("common.requestFailed").to_owned(),
            };
            s.toast_say(t!("workspace.delete.failed.title").into(), why);
        }
    }
}

/// What a check found that stops a delete (`inspectionMessages`): linked sessions, then local changes.
pub(crate) fn messages(i: Inspection) -> Vec<String> {
    let mut out = Vec::new();
    if i.linked {
        out.push(t!("settings.workspaces.delete.blocked.linked").to_owned());
    }
    if i.dirty {
        out.push(t!("workspace.status.dirty").to_owned());
    }
    if i.unchecked {
        out.push(t!("workspace.status.unchecked").to_owned());
    }
    out
}

/// A worktree's check (`inspect`, `workspaces.tsx:208-235`, `opencode#67891`): working changes,
/// branch changes, project checkout presence, active folder, and linked sessions.
pub(crate) fn inspect_on_server(
    srv: &Server,
    directory: &str,
    project_worktree: &str,
    active: Option<&str>,
    linked: bool,
) -> Option<Inspection> {
    let loc = format!("location%5Bdirectory%5D={}", percent_encode(directory));
    let listed = |v: Value| {
        v.get("data")
            .unwrap_or(&v)
            .as_array()
            .is_some_and(|a| !a.is_empty())
    };
    let working = listed(srv.get(&format!("/api/vcs/status?{loc}")).ok()?);
    let branch = listed(srv.get(&format!("/api/vcs/diff?{loc}&mode=branch")).ok()?);
    // A worktree's repository lives in the project's checkout; without it git can't read the
    // worktree and status/diff above come back empty instead of failing (`workspaces.tsx:219-227`).
    let checkout = match srv.get(&format!(
        "/api/fs/list?{loc}&path={}",
        percent_encode(project_worktree)
    )) {
        Ok(_) => true,
        Err(e)
            if matches!(
                e.kind,
                opencode_kit::wire_error::WireKind::Status { status: 404, .. }
            ) =>
        {
            false
        }
        Err(_) => return None,
    };
    Some(Inspection {
        active: active.is_some_and(|a| contains(directory, a)),
        linked,
        dirty: checkout && (working || branch),
        unchecked: !checkout,
    })
}

/// `getRelativeTime` (`shell/time.ts`): "Just now", "5m ago", "3h ago", "2d ago", then local date.
pub fn relative_time(now: i64, then: i64) -> String {
    let s = (now - then).div_euclid(1000);
    let m = s.div_euclid(60);
    let h = s.div_euclid(3600);
    let d = s.div_euclid(86_400);
    match () {
        _ if s < 60 => t!("common.time.justNow").into(),
        _ if m < 60 => t!("common.time.minutesAgo.short", count = m),
        _ if h < 24 => t!("common.time.hoursAgo.short", count = h),
        _ if d < 7 => t!("common.time.daysAgo.short", count = d),
        _ => {
            let (at, today) = (rune::LocalTime::at(then), rune::LocalTime::at(now));
            let style = if at.year == today.year {
                opencode_i18n::date::Style::MonthDay
            } else {
                opencode_i18n::date::Style::MonthDayYear
            };
            opencode_i18n::date::format(style, opencode_ui::style::moment(at))
        }
    }
}



