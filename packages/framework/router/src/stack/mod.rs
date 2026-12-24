//! History stack and modal overlay state machine (`RouterState<R>`).

mod entry;

use crate::guard::{guard_fn, GuardChain, GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::Routable;
#[cfg(feature = "devtools")]
use crate::devtools::{RouterEventKind, RouterEventLog};

pub use entry::{
    HistoryMode, NavigationAction, NavigationError, NavigationTransition, RouteEntry,
};

/// Type-safe navigation history stack with cursor, forward history, isolated modal overlay stack,
/// and synchronous navigation guards.
#[derive(Debug, Clone)]
pub struct RouterState<R: Routable> {
    next_entry_id: u64,
    entries: Vec<RouteEntry<R>>,
    cursor: usize,
    modals: Vec<RouteEntry<R>>,
    guards: GuardChain<R>,
    #[cfg(feature = "devtools")]
    event_log: RouterEventLog,
}

impl<R: Routable> RouterState<R> {
    /// Creates a new router initialized with `initial` as the root entry (`entry_id = 1`).
    pub fn new(initial: R) -> Self {
        Self::with_starting_id(initial, 1)
    }

    pub(crate) fn with_starting_id(initial: R, first_entry_id: u64) -> Self {
        let root = RouteEntry::following(first_entry_id, initial, None);
        Self {
            next_entry_id: first_entry_id.saturating_add(1),
            entries: vec![root],
            cursor: 0,
            modals: Vec::new(),
            guards: GuardChain::new(),
            #[cfg(feature = "devtools")]
            event_log: RouterEventLog::new(),
        }
    }

    /// Returns the bounded navigation & guard telemetry event log (`devtools` feature).
    #[cfg(feature = "devtools")]
    #[inline]
    pub fn event_log(&self) -> &RouterEventLog {
        &self.event_log
    }

    /// Returns a mutable reference to the bounded event log (`devtools` feature).
    #[cfg(feature = "devtools")]
    #[inline]
    pub fn event_log_mut(&mut self) -> &mut RouterEventLog {
        &mut self.event_log
    }

    /// Clears all retained navigation & guard events (`devtools` feature).
    #[cfg(feature = "devtools")]
    #[inline]
    pub fn clear_event_log(&mut self) {
        self.event_log.clear();
    }

    pub(crate) fn alloc_id_from(&mut self, external_next_id: Option<&mut u64>) -> u64 {
        if let Some(counter) = external_next_id {
            let id = *counter;
            *counter = counter.saturating_add(1);
            self.next_entry_id = self.next_entry_id.max(*counter);
            id
        } else {
            let id = self.next_entry_id;
            self.next_entry_id = self.next_entry_id.saturating_add(1);
            id
        }
    }

    /// Sets the maximum redirect hops permitted for guards on this router.
    pub fn with_max_redirect_hops(mut self, max_hops: usize) -> Self {
        self.guards.set_max_redirect_hops(max_hops);
        self
    }

    /// Registers a synchronous [`NavigationGuard`] evaluated before every transition.
    pub fn add_guard(&mut self, guard: impl NavigationGuard<R> + 'static) -> GuardId {
        self.guards.add(guard)
    }

    /// Registers a synchronous closure guard evaluated before every transition.
    pub fn add_guard_fn<F>(&mut self, f: F) -> GuardId
    where
        F: Fn(&NavigationContext<'_, R>) -> GuardDecision<R> + Send + Sync + 'static,
    {
        self.guards.add(guard_fn(f))
    }

    /// Returns a reference to the guard chain.
    pub fn guards(&self) -> &GuardChain<R> {
        &self.guards
    }

    /// Returns a mutable reference to the guard chain.
    pub fn guards_mut(&mut self) -> &mut GuardChain<R> {
        &mut self.guards
    }

    /// Returns the active entry on the main navigation stack (ignoring modal overlays).
    #[inline]
    pub fn current(&self) -> &RouteEntry<R> {
        &self.entries[self.cursor]
    }

    /// Returns the active route on the main navigation stack.
    #[inline]
    pub fn current_route(&self) -> &R {
        &self.entries[self.cursor].route
    }

    /// Returns the top modal if one is open, otherwise the active stack entry.
    #[inline]
    pub fn top(&self) -> &RouteEntry<R> {
        self.modals.last().unwrap_or(&self.entries[self.cursor])
    }

    /// Returns the entire history slice (including forward entries after `cursor`).
    #[inline]
    pub fn entries(&self) -> &[RouteEntry<R>] {
        &self.entries
    }

    /// Zero-based index of the active entry within `entries()`.
    #[inline]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Active stack depth from root through cursor (`cursor + 1`, always `>= 1`).
    #[inline]
    pub fn depth(&self) -> usize {
        self.cursor + 1
    }

    /// Total history entries including forward entries reachable via `go(+delta)`.
    #[inline]
    pub fn history_len(&self) -> usize {
        self.entries.len()
    }

    /// Returns the entry `delta` steps from the active one, if any.
    #[inline]
    pub fn entry_at(&self, delta: isize) -> Option<&RouteEntry<R>> {
        self.entries.get(self.cursor.checked_add_signed(delta)?)
    }

    /// Returns `true` when at least one back entry exists (`cursor > 0`).
    #[inline]
    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    /// Returns the route immediately below the active entry (`cursor - 1`), if any.
    #[inline]
    pub fn previous_route(&self) -> Option<&R> {
        self.can_go_back().then(|| &self.entries[self.cursor - 1].route)
    }

    /// Returns the [`RouteEntry`] immediately below the active entry (`cursor - 1`), if any.
    #[inline]
    pub fn previous_entry(&self) -> Option<&RouteEntry<R>> {
        self.can_go_back().then(|| &self.entries[self.cursor - 1])
    }

    /// Synchronously predicts whether a Back action (`dismiss_modal` or `pop`) can succeed
    /// without mutating stack state, evaluating registered synchronous guards when popping.
    ///
    /// Used by Android Predictive Back (`OnBackInvokedCallback` / `BackHandler`) and iOS
    /// interactive edge-swipe back to decide synchronously before a gesture begins whether
    /// the router owns Back or should yield to the OS (e.g. Predictive Back-to-Home at root).
    pub fn can_pop_sync(&self) -> bool {
        self.can_pop_sync_with_guards(None)
    }

    pub(crate) fn can_pop_sync_with_guards(&self, extra_guards: Option<&GuardChain<R>>) -> bool {
        if !self.modals.is_empty() {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let guards = extra_guards.unwrap_or(&self.guards);
        if guards.is_empty() {
            return true;
        }
        let candidate = self.entries[self.cursor - 1].route.clone();
        guards
            .evaluate(Some(self.current_route()), candidate, NavigationAction::Pop)
            .into_result()
            .is_ok()
    }

    /// Returns `true` when at least one forward entry exists (`cursor + 1 < entries.len()`).
    #[inline]
    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    /// Active modal overlay stack (bottom to top).
    #[inline]
    pub fn modals(&self) -> &[RouteEntry<R>] {
        &self.modals
    }

    /// Top-most active modal, if any.
    #[inline]
    pub fn active_modal(&self) -> Option<&RouteEntry<R>> {
        self.modals.last()
    }

    /// Returns `true` if at least one modal overlay is open.
    #[inline]
    pub fn has_modal(&self) -> bool {
        !self.modals.is_empty()
    }

    /// Produces a [`NavigationTransition`] snapshot of the current state without mutating it.
    pub fn snapshot(&self) -> NavigationTransition<R> {
        let top = self.top();
        NavigationTransition {
            action: NavigationAction::Snapshot,
            entry_id: top.entry_id,
            route: top.route.clone(),
            views: top.views.clone(),
            stack_depth: self.depth() as u32,
            can_go_back: self.can_go_back(),
            can_go_forward: self.can_go_forward(),
            is_modal: !self.modals.is_empty(),
            active_tab_index: 0,
            active_tab_id: String::new(),
            redirect_hops: 0,
        }
    }

    pub(crate) fn resolve_guard_logged(
        guards: &GuardChain<R>,
        #[cfg(feature = "devtools")] event_log: &mut RouterEventLog,
        from: Option<&R>,
        target: R,
        action: NavigationAction,
    ) -> Result<(R, usize), NavigationError> {
        #[cfg(not(feature = "devtools"))]
        {
            guards.evaluate(from, target, action).into_result()
        }
        #[cfg(feature = "devtools")]
        {
            event_log.evaluate_guards(guards, from, target, action)
        }
    }

    fn eval_guard(
        &mut self,
        extra_guards: Option<&GuardChain<R>>,
        from: Option<&R>,
        target: R,
        action: NavigationAction,
    ) -> Result<(R, usize), NavigationError> {
        let guards = extra_guards.unwrap_or(&self.guards);
        Self::resolve_guard_logged(
            guards,
            #[cfg(feature = "devtools")]
            &mut self.event_log,
            from,
            target,
            action,
        )
    }

    fn make_transition(
        &self,
        action: NavigationAction,
        entry: &RouteEntry<R>,
        is_modal: bool,
        redirect_hops: usize,
    ) -> NavigationTransition<R> {
        NavigationTransition {
            action,
            entry_id: entry.entry_id,
            route: entry.route.clone(),
            views: entry.views.clone(),
            stack_depth: self.depth() as u32,
            can_go_back: self.can_go_back(),
            can_go_forward: self.can_go_forward(),
            is_modal,
            active_tab_index: 0,
            active_tab_id: String::new(),
            redirect_hops,
        }
    }

    /// Pushes `route` onto the stack, truncating any forward history after `cursor`.
    pub fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.push_with_action(route, NavigationAction::Push, None, None)
    }

    /// Applies an inbound deep-link route onto the stack (`NavigationAction::DeepLink`).
    pub fn apply_deep_link(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.push_with_action(route, NavigationAction::DeepLink, None, None)
    }

    pub(crate) fn push_with_action(
        &mut self,
        route: R,
        action: NavigationAction,
        extra_guards: Option<&GuardChain<R>>,
        external_id: Option<&mut u64>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        #[cfg(feature = "devtools")]
        let from_path = self.current_route().to_path();
        let from = self.entries[self.cursor].clone();
        let (target, hops) = self.eval_guard(extra_guards, Some(&from.route), route, action)?;
        if target == from.route {
            // Like a browser: going where one already is adds no entry.
            return Ok(self.make_transition(NavigationAction::Replace, &from, false, hops));
        }
        self.entries.truncate(self.cursor + 1);
        let entry_id = self.alloc_id_from(external_id);
        self.entries.push(RouteEntry::following(entry_id, target, Some(&from)));
        self.cursor = self.entries.len() - 1;
        #[cfg(feature = "devtools")]
        {
            let kind = if action == NavigationAction::DeepLink {
                RouterEventKind::DeepLink
            } else {
                RouterEventKind::Push
            };
            let to_path = self.entries[self.cursor].route.to_path();
            self.event_log.record(kind, from_path, to_path, format!("entry #{entry_id}"));
        }
        Ok(self.make_transition(action, &self.entries[self.cursor], false, hops))
    }

    /// Replaces the current entry at `cursor` with `route` without altering stack depth. The entry
    /// keeps its identity while `route` shows the same views.
    pub fn replace(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.replace_inner(route, None, None)
    }

    pub(crate) fn replace_inner(
        &mut self,
        route: R,
        extra_guards: Option<&GuardChain<R>>,
        external_id: Option<&mut u64>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        #[cfg(feature = "devtools")]
        let from_path = self.current_route().to_path();
        let from = self.entries[self.cursor].clone();
        let (target, hops) =
            self.eval_guard(extra_guards, Some(&from.route), route, NavigationAction::Replace)?;
        let same_view = from.route.shared_levels(&target) == target.levels();
        let entry_id = if same_view { from.entry_id } else { self.alloc_id_from(external_id) };
        self.entries[self.cursor] = RouteEntry::following(entry_id, target, Some(&from));
        #[cfg(feature = "devtools")]
        {
            let to_path = self.entries[self.cursor].route.to_path();
            self.event_log.record(RouterEventKind::Replace, from_path, to_path, format!("entry #{entry_id}"));
        }
        Ok(self.make_transition(NavigationAction::Replace, &self.entries[self.cursor], false, hops))
    }

    /// Pops the top stack entry (`cursor -= 1`) and removes popped entries above the new cursor.
    pub fn pop(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.pop_inner(None, None)
    }

    pub(crate) fn pop_inner(
        &mut self,
        extra_guards: Option<&GuardChain<R>>,
        external_id: Option<&mut u64>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        if self.cursor == 0 {
            return Err(NavigationError::CannotPopRoot);
        }
        #[cfg(feature = "devtools")]
        let from_path = self.current_route().to_path();
        let candidate = self.entries[self.cursor - 1].route.clone();
        let from = self.entries[self.cursor].route.clone();
        let (resolved, hops) =
            self.eval_guard(extra_guards, Some(&from), candidate.clone(), NavigationAction::Pop)?;
        self.cursor -= 1;
        self.entries.truncate(self.cursor + 1);
        if hops > 0 && resolved != candidate {
            let entry_id = self.alloc_id_from(external_id);
            self.entries[self.cursor] = RouteEntry::following(entry_id, resolved, None);
        }
        #[cfg(feature = "devtools")]
        {
            let to_path = self.entries[self.cursor].route.to_path();
            self.event_log.record(RouterEventKind::Pop, from_path, to_path, format!("depth {}", self.depth()));
        }
        Ok(self.make_transition(NavigationAction::Pop, &self.entries[self.cursor], false, hops))
    }

    /// Pops all entries above the root entry (`cursor = 0`), truncating the stack to `[root]`.
    pub fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.pop_to_root_inner(None, None)
    }

    pub(crate) fn pop_to_root_inner(
        &mut self,
        extra_guards: Option<&GuardChain<R>>,
        external_id: Option<&mut u64>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        if self.cursor == 0 {
            self.entries.truncate(1);
            return Ok(self.make_transition(NavigationAction::PopToRoot, &self.entries[0], false, 0));
        }
        #[cfg(feature = "devtools")]
        let from_path = self.current_route().to_path();
        let root_route = self.entries[0].route.clone();
        let from = self.entries[self.cursor].route.clone();
        let (resolved, hops) = self.eval_guard(
            extra_guards,
            Some(&from),
            root_route.clone(),
            NavigationAction::PopToRoot,
        )?;
        self.entries.truncate(1);
        self.cursor = 0;
        if hops > 0 && resolved != root_route {
            let entry_id = self.alloc_id_from(external_id);
            self.entries[0] = RouteEntry::following(entry_id, resolved, None);
        }
        #[cfg(feature = "devtools")]
        {
            let to_path = self.entries[0].route.to_path();
            self.event_log.record(RouterEventKind::Pop, from_path, to_path, "pop_to_root");
        }
        Ok(self.make_transition(NavigationAction::PopToRoot, &self.entries[0], false, hops))
    }

    /// Moves the history cursor by `delta` (negative = back, positive = forward) without truncating
    /// forward history.
    pub fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        self.go_inner(delta, None, None)
    }

    pub(crate) fn go_inner(
        &mut self,
        delta: isize,
        extra_guards: Option<&GuardChain<R>>,
        external_id: Option<&mut u64>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        let Some(target_idx) = self.cursor.checked_add_signed(delta).filter(|&i| i < self.entries.len()) else {
            return Err(NavigationError::HistoryOutOfBounds {
                cursor: self.cursor,
                len: self.entries.len(),
                delta,
            });
        };
        if delta == 0 {
            return Ok(self.make_transition(NavigationAction::Snapshot, &self.entries[self.cursor], false, 0));
        }
        #[cfg(feature = "devtools")]
        let from_path = self.current_route().to_path();
        let action = if delta < 0 { NavigationAction::Pop } else { NavigationAction::Push };
        let candidate = self.entries[target_idx].route.clone();
        let from = self.entries[self.cursor].route.clone();
        let (resolved, hops) = self.eval_guard(extra_guards, Some(&from), candidate.clone(), action)?;
        self.cursor = target_idx;
        if hops > 0 && resolved != candidate {
            let entry_id = self.alloc_id_from(external_id);
            self.entries[self.cursor] = RouteEntry::following(entry_id, resolved, None);
        }
        #[cfg(feature = "devtools")]
        {
            let kind = if delta < 0 { RouterEventKind::Back } else { RouterEventKind::Forward };
            let to_path = self.entries[self.cursor].route.to_path();
            self.event_log.record(kind, from_path, to_path, format!("delta {delta:+} (cursor {})", self.cursor));
        }
        Ok(self.make_transition(action, &self.entries[self.cursor], false, hops))
    }

    /// Gives the current entry the identity it had in an earlier document, and starts new
    /// identifiers at `next_id`.
    pub(crate) fn resume_current(&mut self, next_id: u64, identity: Option<(u64, Vec<u64>)>) {
        self.next_entry_id = self.next_entry_id.max(next_id);
        let entry = &mut self.entries[self.cursor];
        let (entry_id, views) = match identity {
            Some((id, views)) if views.len() == entry.route.levels() => (id, views),
            _ if next_id <= entry.entry_id => return,
            _ => {
                let id = self.next_entry_id;
                self.next_entry_id += 1;
                (id, vec![id; entry.route.levels()])
            }
        };
        entry.entry_id = entry_id;
        entry.views = views;
    }

    /// Goes to `entry`, which exists in the browser's history but not here yet, by inserting it at
    /// `index`.
    pub(crate) fn go_to_new(
        &mut self,
        index: usize,
        entry: RouteEntry<R>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        let index = index.min(self.entries.len());
        let action = if index <= self.cursor { NavigationAction::Pop } else { NavigationAction::Push };
        let from = self.current_route().clone();
        let (resolved, hops) = self.eval_guard(None, Some(&from), entry.route.clone(), action)?;
        let entry = if hops > 0 && resolved != entry.route {
            RouteEntry::following(entry.entry_id, resolved, None)
        } else {
            entry
        };
        self.entries.insert(index, entry);
        self.cursor = index;
        Ok(self.make_transition(action, &self.entries[index], false, hops))
    }

    /// Pushes `route` onto the isolated modal overlay stack without modifying main history.
    pub fn open_modal(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        #[cfg(feature = "devtools")]
        let from_path = self.top().route.to_path();
        let from = self.top().route.clone();
        let (resolved, hops) =
            self.eval_guard(None, Some(&from), route, NavigationAction::OpenModal)?;
        let entry_id = self.alloc_id_from(None);
        self.modals.push(RouteEntry::following(entry_id, resolved, None));
        #[cfg(feature = "devtools")]
        {
            let to_path = self.modals.last().expect("just pushed modal").route.to_path();
            self.event_log.record(RouterEventKind::ModalPush, from_path, to_path, format!("modal depth {}", self.modals.len()));
        }
        let top = self.modals.last().expect("just pushed modal");
        Ok(self.make_transition(NavigationAction::OpenModal, top, true, hops))
    }

    /// Dismisses the top-most modal without altering main history.
    pub fn dismiss_modal(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        let Some(dismissed) = self.modals.pop() else {
            return Err(NavigationError::NoActiveModal);
        };
        let is_modal = !self.modals.is_empty();
        #[cfg(feature = "devtools")]
        {
            let to_path = self.top().route.to_path();
            self.event_log.record(
                RouterEventKind::ModalPop,
                dismissed.route.to_path(),
                to_path,
                format!("remaining modals: {}", self.modals.len()),
            );
        }
        #[cfg(not(feature = "devtools"))]
        let _ = dismissed;
        Ok(self.make_transition(NavigationAction::DismissModal, self.top(), is_modal, 0))
    }

    /// Dismisses the top-most modal if one is open, otherwise pops the top route from the stack.
    pub fn pop_or_dismiss(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        if !self.modals.is_empty() { self.dismiss_modal() } else { self.pop() }
    }

    /// Dismisses all open modals without altering main history, returning the number dismissed.
    pub fn dismiss_all_modals(&mut self) -> usize {
        let count = self.modals.len();
        #[cfg(feature = "devtools")]
        if let Some(top_modal) = self.modals.last() {
            let from_path = top_modal.route.to_path();
            let to_path = self.entries[self.cursor].route.to_path();
            self.event_log.record(RouterEventKind::ModalPop, from_path, to_path, format!("dismissed {count} modal(s)"));
        }
        self.modals.clear();
        count
    }
}
