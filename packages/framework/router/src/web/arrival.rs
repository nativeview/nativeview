//! What a history traversal of the browser (Back, Forward, an address typed by hand) led to.

use std::borrow::Cow;

use crate::route::Routable;
use crate::stack::{
    Arrived, NavDirection, NavigationError, NavigationTransition, Plan, RouteEntry, RouterState, Step, Views,
    Visit,
};

use super::{HistoryBackend, WebHistoryAdapter};

/// Reported when the browser went to another entry by itself and the router followed.
///
/// `delta` can be more than one entry (a long press on Back), and the entry can come from before a
/// reload: its identity is kept in `history.state`. A click on a `#part` link is a move of the
/// browser as well: it makes an entry after the current one, so it is reported with `delta` 1.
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

    /// The position the next step is counted from: where the browser is going, or where it is.
    pub(super) fn heading(&self) -> u32 {
        self.travel.unwrap_or(self.position)
    }

    /// `step`, checked and counted from where the browser is going, if it is on its way. What the
    /// router knows is no help then: it still shows the entry that is being left.
    pub(super) fn step_from_heading(&self, step: Step<R>) -> Result<Step<R>, NavigationError> {
        let Some(at) = self.travel else { return Ok(step) };
        match step {
            Step::Pop | Step::PopN(1..) if at == 0 => Err(NavigationError::CannotPopRoot),
            Step::PopN(count @ 1..) => Ok(Step::Go(-(count.min(at as usize) as isize))),
            Step::Go(delta) if delta != 0 && self.position_from_heading(delta).is_none() => {
                let (cursor, len) = (at as usize, self.last as usize + 1);
                Err(NavigationError::HistoryOutOfBounds { cursor, len, delta })
            }
            step => Ok(step),
        }
    }

    /// The position `delta` entries after [`Self::heading`], if this app has an entry there.
    pub(super) fn position_from_heading(&self, delta: isize) -> Option<u32> {
        let position = i64::from(self.heading()).checked_add(delta as i64)?;
        u32::try_from(position).ok().filter(|&at| at <= self.last)
    }

    /// Sends the browser `delta` entries on, to an entry that only it knows.
    pub(super) fn travel(&mut self, delta: isize) {
        self.travel = self.position_from_heading(delta);
        self.go(delta);
    }

    /// Makes the entry at `position` the current one, wherever the browser is going by now.
    pub(super) fn go_to(&mut self, position: u32) {
        let from = self.heading();
        (self.travel, self.position) = (None, position);
        self.go(position as isize - from as isize);
    }

    /// `history.go(0)` would load the page again.
    fn go(&mut self, delta: isize) {
        if delta != 0 {
            self.backend.go(delta);
        }
    }

    /// Where the browser went by itself, as a plan. `None` if it is where the router already is, or
    /// at an address of someone else. A step the guards refuse is undone in the browser.
    pub fn plan_arrival(&mut self, router: &mut RouterState<R>) -> Option<Result<Plan<R>, NavigationError>> {
        if self.backend.is_going() {
            return None;
        }
        let travel = self.travel.take();
        let state = self.backend.current_state();
        if state.as_ref().is_some_and(|s| s.entry_id == router.current().entry_id) {
            // Our own step has arrived.
            self.note_last(router.current());
            return None;
        }
        let (target, anchor) = self.parse_href(&self.backend.current_href())?;
        // An entry without a state is one the browser made after the current one.
        let position = state.as_ref().map_or(self.position + 1, |s| s.position);
        let sent = state.is_some() && travel == Some(position);
        let plan = match state {
            None => router.plan(Step::Adopt(target.clone())),
            Some(state) => {
                let instance_id = router
                    .get_id_ref()
                    .and_then(|f| f(&target))
                    .or_else(|| target.route_instance_id().map(Cow::into_owned));
                let views = Views::of_with_id(&target, instance_id.as_deref(), &state.serials, state.entry_id);
                let entry = RouteEntry { entry_id: state.entry_id, route: target.clone(), instance_id, views };
                let index = Some(self.index_for(router, position));
                router.plan(Step::Visit(Visit { entry, position: Some(position), index, truncate: false }))
            }
        };
        Some(match plan {
            Ok(mut plan) => {
                plan.position = Some(position);
                if let Step::Visit(again) = &mut plan.again {
                    again.position = Some(position);
                }
                // What the browser has may be older than what the router knows.
                plan.redirected |= plan.entry.route != target;
                plan.arrived = Some(Arrived { anchor, sent });
                Ok(plan)
            }
            Err(err) => {
                self.travel_from(position);
                Err(err)
            }
        })
    }

    /// Leaves the entry of a plan nobody carries out, if the browser is there already.
    pub fn refuse(&mut self, plan: &Plan<R>) {
        if let (Some(_), Some(position)) = (&plan.arrived, plan.position) {
            self.travel_from(position);
        }
    }

    pub(super) fn travel_from(&mut self, position: u32) {
        self.go(self.position as isize - position as isize);
    }

    /// Follows the browser to where it is (`popstate`). Returns the new route, or `None` when nothing
    /// changed or a guard refused.
    pub fn handle_popstate(&mut self, router: &mut RouterState<R>) -> Option<R> {
        self.follow(router).map(|(done, _)| done.route)
    }

    /// Like [`Self::handle_popstate`], and tells which entry was left and how far away it is. `None`
    /// also when the app itself had sent the browser there, as [`Step::Pop`] does after a reload.
    pub fn handle_popstate_arrival(&mut self, router: &mut RouterState<R>) -> Option<HistoryArrival<R>> {
        self.follow(router)?.1
    }

    fn follow(
        &mut self,
        router: &mut RouterState<R>,
    ) -> Option<(NavigationTransition<R>, Option<HistoryArrival<R>>)> {
        let from = (router.current().entry_id, self.position);
        let plan = self.plan_arrival(router)?.ok()?;
        let by_browser = plan.follows_browser();
        let done = self.commit(router, plan);
        let arrival = by_browser.then(|| HistoryArrival::new(from, self.position, &done));
        Some((done, arrival))
    }
}
