use rune::time::Instant;

use super::HistoryEvent;

impl crate::App {
    /// The event stream is back: the silence is over, whatever the open session's read says.
    pub(crate) fn stream_back(&mut self) {
        if let Some(pool) = &self.pages.pool {
            pool.forgive();
        }
        self.tell_stall();
    }

    pub(crate) fn stream_lost(&self) {
        if let Some(pool) = &self.pages.pool {
            pool.clear_ready();
        }
    }

    /// A place coming back whose row is older than what's loaded (`session_view::returning`)
    /// reads on up to it, a page at a time, as a reader scrolling up would.
    pub(crate) fn read_toward_place(&mut self, id: &str, tx: &mut rune::Tx) -> bool {
        if self.pages.pool.is_some() {
            let server = self.pages.server().to_owned();
            let before = self.pages.histories.get(&server, id).cloned();
            let changed = self.step_history(
                id,
                HistoryEvent::NearTop {
                    now: Instant::now(),
                },
                tx,
            );
            let after = self.pages.histories.get(&server, id).cloned();
            return changed || before != after;
        }
        false
    }

    /// Reads the page before the open session's oldest message once its timeline nears the
    /// top. It lands above what's on screen without moving it: the virtual list holds its
    /// first visible row (Rune `VirtualList::anchor_delta`).
    /// Reads the page before `id`'s oldest loaded message, as the reader's scroll to the top
    /// would (Find opened on a message not loaded yet). Nothing while one is on its way.
    pub(crate) fn read_older(&mut self, id: &str, tx: &mut rune::Tx) -> bool {
        if self.pages.pool.is_none() {
            return false;
        }
        self.step_history(
            id,
            HistoryEvent::NearTop {
                now: Instant::now(),
            },
            tx,
        )
    }

    pub(super) fn load_older(&mut self, tx: &mut rune::Tx) -> bool {
        let crate::Route::Session { id, .. } = &*self.route else {
            return false;
        };
        if *self.pages.near_top.borrow() != *id || self.pages.pool.is_none() {
            return false;
        }
        let id = id.clone();
        self.step_history(
            &id,
            HistoryEvent::NearTop {
                now: Instant::now(),
            },
            tx,
        )
    }
}
