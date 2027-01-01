//! History stack and modal overlay state machine (`RouterState<R>`).

mod entry;
pub mod path;
mod plan;
pub mod storage;
mod views;

use std::fmt;
use std::sync::Arc;

use crate::guard::{guard_fn, GuardChain, GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::Routable;
#[cfg(feature = "devtools")]
use crate::devtools::{RouterEventKind, RouterEventLog};

pub use entry::{
    HistoryMode, NavDirection, NavigationAction, NavigationError, NavigationTransition, RouteEntry,
};
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub use storage::WebPathStorage;
pub use path::{
    decode_navigation_path, decode_navigation_path_with_limits, encode_navigation_path,
    encode_navigation_path_with_limits, NavigationPath, NavigationPathEntry, PathDecodeError,
    PathEncodeError, PathLimits, DEFAULT_MAX_PATH_BYTES, DEFAULT_MAX_PATH_DEPTH,
    DEFAULT_MAX_PATH_ID_BYTES, DEFAULT_MAX_PATH_MODALS, DEFAULT_MAX_PATH_URI_BYTES,
    NAVIGATION_PATH_MAGIC, NAVIGATION_PATH_VERSION,
};
pub use storage::{
    decode_path_hex, encode_path_hex, MemoryPathStorage, PathPersistence, PathStorage,
};
pub use plan::{Plan, Step, Visit};
pub(crate) use plan::{Arrived, Edit, GetIdFn, Planner};
pub use views::{ViewId, Views};

/// Type-safe navigation history stack with cursor, forward history, isolated modal overlay stack,
/// and synchronous navigation guards.
#[derive(Clone)]
pub struct RouterState<R: Routable> {
    next_entry_id: u64,
    entries: Vec<RouteEntry<R>>,
    cursor: usize,
    modals: Vec<RouteEntry<R>>,
    guards: GuardChain<R>,
    get_id: Option<Arc<GetIdFn<R>>>,
    #[cfg(feature = "devtools")]
    event_log: RouterEventLog,
}

impl<R: Routable> fmt::Debug for RouterState<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RouterState")
            .field("next_entry_id", &self.next_entry_id)
            .field("entries", &self.entries)
            .field("cursor", &self.cursor)
            .field("modals", &self.modals)
            .field("guards", &self.guards)
            .field("has_get_id", &self.get_id.is_some())
            .finish()
    }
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
            get_id: None,
            #[cfg(feature = "devtools")]
            event_log: RouterEventLog::new(),
        }
    }

    /// Configures a per-instance identity resolver (`get_id`) distinguishing stack entries and
    /// retention slots (e.g. `/user/1` vs `/user/2` or `/editor?doc=a` vs `/editor?doc=b`).
    pub fn with_get_id(
        mut self,
        get_id: impl Fn(&R) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.set_get_id(Arc::new(get_id));
        self
    }

    /// Sets or replaces the per-instance identity resolver (`get_id`) and refreshes the root entry
    /// if the stack has not navigated yet (taking precedence over `Routable::route_instance_id`).
    pub fn set_get_id(&mut self, get_id: Arc<GetIdFn<R>>) {
        if self.entries.len() == 1 && self.cursor == 0 {
            let root = &mut self.entries[0];
            if let Some(id) = (get_id)(&root.route) {
                root.views = Views::of_with_id(&root.route, Some(&id), &[], root.entry_id);
                root.instance_id = Some(id);
            }
        }
        self.get_id = Some(get_id);
    }

    pub(crate) fn resolve_instance_id(&self, route: &R) -> Option<String> {
        self.get_id
            .as_deref()
            .and_then(|f| f(route))
            .or_else(|| route.route_instance_id().map(std::borrow::Cow::into_owned))
    }

    pub(crate) fn get_id_ref(&self) -> Option<&GetIdFn<R>> {
        self.get_id.as_deref()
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
            direction: NavDirection::Replace,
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

    fn transition(&self, plan: &Plan<R>) -> NavigationTransition<R> {
        let is_reset_modal = matches!(plan.edit, Edit::Reset { .. }) && !self.modals.is_empty();
        let shown = if is_reset_modal {
            self.top()
        } else {
            &plan.entry
        };
        NavigationTransition {
            action: plan.action,
            direction: plan.direction,
            entry_id: shown.entry_id,
            route: shown.route.clone(),
            views: shown.views.clone(),
            stack_depth: self.depth() as u32,
            can_go_back: self.can_go_back(),
            can_go_forward: self.can_go_forward(),
            is_modal: (plan.is_modal() || is_reset_modal) && !self.modals.is_empty(),
            active_tab_index: 0,
            active_tab_id: String::new(),
            redirect_hops: plan.hops,
        }
    }

    /// Where `step` leads, with every guard asked. Changes nothing.
    pub fn plan(&mut self, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        let mut planner = Planner {
            guards: &self.guards,
            get_id: self.get_id.as_deref(),
            #[cfg(feature = "devtools")]
            event_log: &mut self.event_log,
            next_id: self.next_entry_id,
        };
        let base = &self.entries[self.cursor];
        match planner.plan_modal(&self.modals, base, &step) {
            Some(plan) => plan,
            None => planner.plan(&self.entries, self.cursor, step),
        }
    }

    /// [`Self::plan`] with the guards and ids of a tab router.
    pub(crate) fn plan_with(&mut self, planner: &mut Planner<'_, R>, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        planner.plan(&self.entries, self.cursor, step)
    }

    /// Carries out a plan made for the history as it is.
    pub fn commit(&mut self, plan: Plan<R>) -> NavigationTransition<R> {
        #[cfg(feature = "devtools")]
        self.record_event(&plan);
        self.next_entry_id = self.next_entry_id.max(plan.entry.entry_id.saturating_add(1));
        match &plan.edit {
            Edit::Stay | Edit::Travel(_) => {}
            Edit::Append { before } => {
                if let Some(before) = before {
                    self.entries[self.cursor].route = before.clone();
                }
                self.entries.truncate(self.cursor + 1);
                self.entries.push(plan.entry.clone());
                self.cursor += 1;
            }
            Edit::Set => self.entries[self.cursor] = plan.entry.clone(),
            &Edit::Move { index, truncate } => {
                self.cursor = index;
                if truncate {
                    self.entries.truncate(index + 1);
                }
                self.entries[index] = plan.entry.clone();
            }
            &Edit::Insert { index } => {
                self.entries.insert(index, plan.entry.clone());
                self.cursor = index;
            }
            Edit::Reset { entries, modals } => {
                let max_id = entries
                    .iter()
                    .chain(modals.iter())
                    .map(|e| e.entry_id)
                    .max()
                    .unwrap_or(0);
                self.next_entry_id = self.next_entry_id.max(max_id.saturating_add(1));
                self.entries = entries.clone();
                self.cursor = self.entries.len().saturating_sub(1);
                self.modals = modals.clone();
            }
            Edit::OpenModal => self.modals.push(plan.entry.clone()),
            Edit::CloseModals(count) => self.modals.truncate(self.modals.len().saturating_sub(*count)),
        }
        self.transition(&plan)
    }

    /// [`Self::commit`] of a plan about `modals` that lie above this stack and others.
    pub(crate) fn commit_modals(&mut self, plan: Plan<R>, modals: &mut Vec<RouteEntry<R>>) -> NavigationTransition<R> {
        std::mem::swap(&mut self.modals, modals);
        let transition = self.commit(plan);
        std::mem::swap(&mut self.modals, modals);
        transition
    }

    fn step(&mut self, step: Step<R>) -> Result<NavigationTransition<R>, NavigationError> {
        let plan = self.plan(step)?;
        Ok(self.commit(plan))
    }

    #[cfg(feature = "devtools")]
    fn record_event(&mut self, plan: &Plan<R>) {
        let (kind, detail) = match (&plan.edit, plan.action) {
            (Edit::Travel(_), _) | (Edit::Stay, _) => return,
            (Edit::Append { .. }, NavigationAction::DeepLink) => (RouterEventKind::DeepLink, format!("entry #{}", plan.entry.entry_id)),
            (Edit::Append { .. }, _) => (RouterEventKind::Push, format!("entry #{}", plan.entry.entry_id)),
            (Edit::Set, _) => (RouterEventKind::Replace, format!("entry #{}", plan.entry.entry_id)),
            (Edit::Reset { entries, .. }, _) => (RouterEventKind::Replace, format!("reset ({} entries)", entries.len())),
            (Edit::Move { .. }, NavigationAction::PopToRoot) => (RouterEventKind::Pop, "pop_to_root".to_owned()),
            (&Edit::Move { index, truncate: true }, _) => (RouterEventKind::Pop, format!("depth {}", index + 1)),
            (&(Edit::Move { index, .. } | Edit::Insert { index }), _) => {
                let delta = index as isize - self.cursor as isize;
                let kind = if delta < 0 { RouterEventKind::Back } else { RouterEventKind::Forward };
                (kind, format!("delta {delta:+} (cursor {index})"))
            }
            (Edit::OpenModal, _) => (RouterEventKind::ModalPush, format!("modal depth {}", self.modals.len() + 1)),
            (Edit::CloseModals(1), _) => (RouterEventKind::ModalPop, format!("remaining modals: {}", self.modals.len().saturating_sub(1))),
            (Edit::CloseModals(count), _) => (RouterEventKind::ModalPop, format!("dismissed {count} modal(s)")),
        };
        let from = if plan.is_modal() { self.top() } else { self.current() };
        let (from, to) = (from.route.to_path(), plan.entry.route.to_path());
        self.event_log.record(kind, from, to, detail);
    }

    /// Goes to `route` in a new entry; the entries after the current one end.
    pub fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Push(route))
    }

    /// Goes to `route` in a new entry tagged with an explicit per-instance key `instance_id`
    /// (`get_id` semantics) so pushing duplicate routes creates separate stack & retention entries.
    pub fn push_with_id(
        &mut self,
        route: R,
        instance_id: impl Into<String>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::PushWithId {
            route,
            instance_id: instance_id.into(),
        })
    }

    /// Applies an inbound deep-link route onto the stack (`NavigationAction::DeepLink`).
    pub fn apply_deep_link(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::DeepLink(route))
    }

    /// Goes to `route` in place of the current entry, which keeps its identity while `route` shows
    /// the same views.
    pub fn replace(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Replace(route))
    }

    /// Goes back by one entry; the entries after it end.
    pub fn pop(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Pop)
    }

    /// Goes back to the first entry; the entries after it end.
    pub fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::PopToRoot)
    }

    /// Pops backward to the nearest entry in `0..=cursor` matching `predicate`.
    /// Returns `Err(NavigationError::RouteNotFound)` if no matching entry exists.
    pub fn pop_to(
        &mut self,
        predicate: impl Fn(&R) -> bool,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        let index = self
            .find_pop_to_index(&predicate)
            .ok_or(NavigationError::RouteNotFound)?;
        self.step(Step::PopToIndex(index))
    }

    /// Pops backward to the nearest entry equal to `target`.
    pub fn pop_to_route(&mut self, target: &R) -> Result<NavigationTransition<R>, NavigationError> {
        self.pop_to(|r| r == target)
    }

    pub(crate) fn find_pop_to_index(&self, predicate: &dyn Fn(&R) -> bool) -> Option<usize> {
        (0..=self.cursor).rev().find(|&i| predicate(&self.entries[i].route))
    }

    /// Pops up to `count` entries, clamped to the root entry (never empties the stack below root).
    pub fn pop_n(&mut self, count: usize) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::PopN(count))
    }

    /// Atomically replaces the history stack with `routes` (clears modals, single transition).
    /// Returns `Err(NavigationError::EmptyStack)` when `routes` is empty.
    pub fn replace_stack(&mut self, routes: Vec<R>) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Reset {
            routes,
            modals: Vec::new(),
        })
    }

    /// Alias for [`Self::replace_stack`]: atomically resets the stack to `routes`.
    pub fn reset(&mut self, routes: Vec<R>) -> Result<NavigationTransition<R>, NavigationError> {
        self.replace_stack(routes)
    }

    /// Atomically resets the history stack to `routes` and the modal overlay stack to `modals`.
    pub fn reset_with_modals(
        &mut self,
        routes: Vec<R>,
        modals: Vec<R>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Reset { routes, modals })
    }

    /// Captures a versioned serializable [`NavigationPath`] snapshot for cold-restart persistence.
    pub fn to_navigation_path(&self, schema_version: u32) -> NavigationPath<R> {
        NavigationPath::from_router(self, schema_version)
    }

    /// Constructs a [`RouterState`] restored from `path`, falling back cleanly to `fallback` if
    /// `path` is empty or has an out-of-bounds cursor.
    pub fn from_navigation_path(path: NavigationPath<R>, fallback: R) -> Self {
        Self::from_navigation_path_starting_at(path, fallback, 1)
    }

    pub(crate) fn from_navigation_path_starting_at(
        path: NavigationPath<R>,
        fallback: R,
        start_id: u64,
    ) -> Self {
        let Some((entries, cursor, modals, next_entry_id)) =
            storage::build_entries_from_path(path, start_id)
        else {
            return Self::with_starting_id(fallback, start_id);
        };
        Self {
            next_entry_id,
            entries,
            cursor,
            modals,
            guards: GuardChain::new(),
            get_id: None,
            #[cfg(feature = "devtools")]
            event_log: RouterEventLog::new(),
        }
    }

    /// Decodes `bytes` and restores the stack if valid and matching `expected_schema_version`;
    /// leaves the router untouched and returns the decode error on corrupt/incompatible data.
    pub fn restore_navigation_path(
        &mut self,
        bytes: &[u8],
        expected_schema_version: u32,
    ) -> Result<(), PathDecodeError> {
        self.restore_navigation_path_with_limits(bytes, expected_schema_version, PathLimits::default())
    }

    /// Like [`Self::restore_navigation_path`] with explicit [`PathLimits`].
    pub fn restore_navigation_path_with_limits(
        &mut self,
        bytes: &[u8],
        expected_schema_version: u32,
        limits: PathLimits,
    ) -> Result<(), PathDecodeError> {
        let path = decode_navigation_path_with_limits::<R>(bytes, expected_schema_version, limits)?;
        let Some((entries, cursor, modals, next_id)) =
            storage::build_entries_from_path(path, self.next_entry_id)
        else {
            return Err(PathDecodeError::InvalidDepth {
                count: 0,
                max: limits.max_depth,
            });
        };
        self.entries = entries;
        self.cursor = cursor;
        self.modals = modals;
        self.next_entry_id = next_id;
        Ok(())
    }

    /// Goes back (`delta < 0`) or forward without ending any entry.
    pub fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Go(delta))
    }

    /// Gives the current entry the identity it had in an earlier document, and starts new
    /// identifiers at `next_id`.
    pub(crate) fn resume_current(&mut self, next_id: u64, identity: Option<(u64, Vec<u64>)>) {
        self.next_entry_id = self.next_entry_id.max(next_id);
        let entry = &mut self.entries[self.cursor];
        if let Some((id, serials)) = identity {
            entry.entry_id = id;
            entry.views = Views::of_with_id(&entry.route, entry.instance_id.as_deref(), &serials, id);
        } else if next_id > entry.entry_id {
            entry.entry_id = self.next_entry_id;
            entry.views = Views::of_with_id(
                &entry.route,
                entry.instance_id.as_deref(),
                &[],
                self.next_entry_id,
            );
            self.next_entry_id += 1;
        }
    }

    /// Opens `route` on the modal stack; the history stays as it is.
    pub fn open_modal(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::OpenModal(route))
    }

    /// Dismisses the top-most modal without altering main history.
    pub fn dismiss_modal(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::DismissModal)
    }

    /// Dismisses the top-most modal if one is open, otherwise pops the top route from the stack.
    pub fn pop_or_dismiss(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        if !self.modals.is_empty() { self.dismiss_modal() } else { self.pop() }
    }

    /// Dismisses all open modals without altering main history, returning the number dismissed.
    pub fn dismiss_all_modals(&mut self) -> usize {
        let count = self.modals.len();
        let _ = self.step(Step::DismissAllModals);
        count
    }
}
