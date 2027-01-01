//! What a history traversal of the browser (Back, Forward, an address typed by hand) led to.

use crate::route::Routable;
use crate::stack::{NavDirection, NavigationTransition, RouterState};

use super::{HistoryBackend, WebHistoryAdapter};

/// Reported when the browser went to another entry by itself and the router followed.
///
/// `delta` can be more than one entry (a long press on Back), and the entry can come from before a
/// reload: its identity is kept in `history.state`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryArrival<R> {
    /// [`RouteEntry::entry_id`](crate::RouteEntry::entry_id) that was left.
    pub from_entry_id: u64,
    /// [`RouteEntry::entry_id`](crate::RouteEntry::entry_id) shown now.
    pub entry_id: u64,
    /// [`NavDirection::Backward`] or [`NavDirection::Forward`] by the sign of `delta`. Without a
    /// distance, the direction of the transition.
    pub direction: NavDirection,
    /// `position - from_position`: `-3` for three entries back.
    pub delta: isize,
    /// Zero-based position in the browser's history that was left.
    pub from_position: u32,
    /// Zero-based position in the browser's history now.
    pub position: u32,
    /// The route shown now, after redirects of guards.
    pub route: R,
}

impl<R: Clone> HistoryArrival<R> {
    /// `from` and `position` are places before and after `done`.
    pub(crate) fn new(from: (u64, u32), position: u32, done: &NavigationTransition<R>) -> Self {
        let (from_entry_id, from_position) = from;
        let delta = position as isize - from_position as isize;
        let direction = match delta {
            0 => done.direction,
            1.. => NavDirection::Forward,
            _ => NavDirection::Backward,
        };
        Self {
            from_entry_id,
            entry_id: done.entry_id,
            direction,
            delta,
            from_position,
            position,
            route: done.route.clone(),
        }
    }
}

impl<R: Routable, H: HistoryBackend> WebHistoryAdapter<R, H> {
    /// Zero-based position among the entries of this app in the browser's history.
    #[inline]
    pub fn position(&self) -> u32 {
        self.position
    }

    /// Like [`Self::handle_popstate`], and tells which entry was left and how far away it is.
    pub fn handle_popstate_arrival(&mut self, router: &mut RouterState<R>) -> Option<HistoryArrival<R>> {
        let from = (router.current().entry_id, self.position);
        let plan = self.plan_arrival(router)?.ok()?;
        let done = self.commit(router, plan);
        Some(HistoryArrival::new(from, self.position, &done))
    }
}
