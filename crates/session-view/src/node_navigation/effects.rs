use super::*;
use rune::Tx;

/// Hosts with a separate timeline scheduler still need to deliver a jump once its row
/// becomes available (packages/app/src/session/timeline/interaction.ts, cursor.jump).
pub fn poll_pending<S: TimelineHost>(s: &mut S, tx: &mut Tx) -> bool {
    let store = s.navigation_store();
    let Some(session) = s.active_session_id() else {
        store.deactivate();
        return false;
    };
    let scope = {
        let active = store.active.borrow();
        let Some(scope) = active.as_ref() else {
            return false;
        };
        scope.clone()
    };
    if scope.session_id != session
        || scope.source_id != s.transcript_source_id()
        || scope.service_generation != s.navigation_service_generation()
    {
        store.deactivate();
        rune::Tracked::touch(&store.repaint);
        return true;
    }
    let mut changed = rail::poll(s, &scope, tx);
    for effect in s.navigation_store().take_pending(&scope) {
        changed |= apply_effect(s, &scope, effect, tx);
    }
    changed
}

/// Executes a navigation effect at the host boundary. The state machine remains free of scrolling,
/// timers, and history I/O, while every effect still has one shared execution path.
pub fn apply_effect<S: TimelineHost>(
    s: &mut S,
    scope: &NavigationScope,
    effect: NavigationEffect,
    tx: &mut Tx,
) -> bool {
    match effect {
        NavigationEffect::None => false,
        NavigationEffect::ScrollToRow(row_key) => {
            let session = &scope.session_id;
            let marks = s.ends().recall.marks(session);
            let pos = s.navigation_store().scroll.get().offset;
            let key = format!("scroll-{session}");
            tx.stop_scroll(&key);
            if !s.reduced_motion()
                && let Some(y) = marks.drawn_offset(&row_key)
            {
                tx.scroll_to(key, 0., (pos + y - 60.).max(0.));
            } else {
                tx.scroll_key_to(row_key, 60.0);
            }
            tx.request_poll();
            true
        }
        NavigationEffect::RequestProjectionRetry => {
            tx.wake_after(std::time::Duration::ZERO);
            true
        }
        NavigationEffect::RequestHistoryRetry => {
            let accepted = s.request_navigation_history(&scope.session_id, tx);
            if !accepted {
                s.navigation_store()
                    .retry_effect(scope, NavigationEffect::RequestHistoryRetry);
                tx.wake_after(std::time::Duration::from_millis(100));
            }
            accepted
        }
        NavigationEffect::Clear => {
            if let NavigationState::Unavailable { reason, .. } = s.navigation_store().state(scope) {
                s.navigation_failed(reason);
            }
            s.navigation_store().close(scope);
            true
        }
    }
}

/// Closes the active node preview without changing the timeline's scroll or focus target.
/// Window-level Escape dispatchers can use this before handling lower-priority layers.
pub fn close_preview<S: TimelineHost>(s: &mut S, tx: &mut Tx) -> bool {
    let Some(session) = s.active_session_id().map(str::to_owned) else {
        return false;
    };
    let scope = NavigationScope::new(s.transcript_source_id(), session, s.navigation_service_generation());
    if matches!(s.navigation_store().preview(&scope), PreviewState::Away) {
        return false;
    }
    if matches!(s.navigation_store().clear_preview(&scope), PreviewEffect::Changed) {
        tx.motion_curve(rune::Curve::tween(0.16, rune::Easing::EASE_OUT));
        true
    } else {
        false
    }
}
