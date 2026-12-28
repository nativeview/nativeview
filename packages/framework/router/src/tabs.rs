//! Multi-tab navigation state machine (`TabRouterState<T, R>`) with independent per-tab back-stacks,
//! re-tap pop-to-root semantics, and a shared modal overlay stack.

use std::collections::BTreeMap;

#[cfg(feature = "devtools")]
use crate::devtools::{RouterEventKind, RouterEventLog};
use crate::guard::{guard_fn, GuardChain, GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::Routable;
use crate::stack::{
    Edit, NavigationAction, NavigationError, NavigationTransition, Plan, Planner, RouteEntry, RouterState, Step, ViewId,
};

/// Registration descriptor for one tab inside [`TabRouterState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSpec<T, R> {
    /// Typed tab key enum or identifier.
    pub key: T,
    /// Stable wire/channel string identifier for this tab.
    pub id: String,
    /// Initial root route for this tab's independent stack.
    pub root: R,
}

impl<T, R> TabSpec<T, R> {
    /// Creates a tab descriptor with `key`, wire `id`, and initial `root` route.
    pub fn new(key: T, id: impl Into<String>, root: R) -> Self {
        Self {
            key,
            id: id.into(),
            root,
        }
    }
}

#[derive(Debug, Clone)]
struct TabSlot<T, R: Routable> {
    key: T,
    id: String,
    stack: RouterState<R>,
}

/// Expo Router / `UITabBarController`-style tab router with independent history stacks per tab `T`
/// and a shared modal overlay stack.
#[derive(Debug, Clone)]
pub struct TabRouterState<T: Copy + Eq + Ord + 'static, R: Routable> {
    tabs: Vec<TabSlot<T, R>>,
    index_by_key: BTreeMap<T, usize>,
    active_index: usize,
    next_entry_id: u64,
    modals: Vec<RouteEntry<R>>,
    guards: GuardChain<R>,
    #[cfg(feature = "devtools")]
    event_log: RouterEventLog,
}

impl<T: Copy + Eq + Ord + 'static, R: Routable> TabRouterState<T, R> {
    /// Creates a tab router from `(tab_key, root_route)` pairs, assigning deterministic string IDs
    /// (`"tab-0"`, `"tab-1"`, ...).
    pub fn new(tabs: Vec<(T, R)>, initial_tab: T) -> Result<Self, NavigationError> {
        let specs = tabs
            .into_iter()
            .enumerate()
            .map(|(idx, (key, root))| TabSpec::new(key, format!("tab-{idx}"), root))
            .collect();
        Self::with_specs(specs, initial_tab)
    }

    /// Creates a tab router from explicit [`TabSpec`] descriptors preserving registration order.
    pub fn with_specs(
        specs: Vec<TabSpec<T, R>>,
        initial_tab: T,
    ) -> Result<Self, NavigationError> {
        if specs.is_empty() {
            return Err(NavigationError::InvalidTabConfig(
                "at least one tab is required",
            ));
        }

        let mut tabs = Vec::with_capacity(specs.len());
        let mut index_by_key = BTreeMap::new();
        let mut next_entry_id = 1u64;

        for (idx, spec) in specs.into_iter().enumerate() {
            if index_by_key.insert(spec.key, idx).is_some() {
                return Err(NavigationError::InvalidTabConfig("duplicate tab key"));
            }
            let stack = RouterState::with_starting_id(spec.root, next_entry_id);
            next_entry_id = next_entry_id.saturating_add(1);
            tabs.push(TabSlot {
                key: spec.key,
                id: spec.id,
                stack,
            });
        }

        let Some(&active_index) = index_by_key.get(&initial_tab) else {
            return Err(NavigationError::InvalidTabConfig(
                "initial tab not found in tab specs",
            ));
        };

        Ok(Self {
            tabs,
            index_by_key,
            active_index,
            next_entry_id,
            modals: Vec::new(),
            guards: GuardChain::new(),
            #[cfg(feature = "devtools")]
            event_log: RouterEventLog::new(),
        })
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

    /// Configures the maximum redirect hops allowed for shared guards.
    pub fn with_max_redirect_hops(mut self, max_hops: usize) -> Self {
        self.guards.set_max_redirect_hops(max_hops);
        self
    }

    /// Registers a synchronous [`NavigationGuard`] shared across all tabs and modals.
    pub fn add_guard(&mut self, guard: impl NavigationGuard<R> + 'static) -> GuardId {
        self.guards.add(guard)
    }

    /// Registers a synchronous closure guard shared across all tabs and modals.
    pub fn add_guard_fn<F>(&mut self, f: F) -> GuardId
    where
        F: Fn(&NavigationContext<'_, R>) -> GuardDecision<R> + Send + Sync + 'static,
    {
        self.guards.add(guard_fn(f))
    }

    /// Removes a guard. Returns whether it was registered.
    pub fn remove_guard(&mut self, id: GuardId) -> bool {
        self.guards.remove(id)
    }

    /// Returns a reference to the shared guard chain.
    #[inline]
    pub fn guards(&self) -> &GuardChain<R> {
        &self.guards
    }

    /// Currently active tab key.
    #[inline]
    pub fn active_tab(&self) -> T {
        self.tabs[self.active_index].key
    }

    /// Zero-based registration index of the active tab.
    #[inline]
    pub fn active_tab_index(&self) -> usize {
        self.active_index
    }

    /// Wire identifier string of the active tab.
    #[inline]
    pub fn active_tab_id(&self) -> &str {
        &self.tabs[self.active_index].id
    }

    /// Number of registered tabs.
    #[inline]
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Ordered tab keys in registration order.
    pub fn tab_keys(&self) -> Vec<T> {
        self.tabs.iter().map(|slot| slot.key).collect()
    }

    /// Returns the active tab's underlying [`RouterState`].
    #[inline]
    pub fn active_stack(&self) -> &RouterState<R> {
        &self.tabs[self.active_index].stack
    }

    /// Looks up the independent [`RouterState`] for `tab`.
    pub fn tab_stack(&self, tab: T) -> Option<&RouterState<R>> {
        let &idx = self.index_by_key.get(&tab)?;
        Some(&self.tabs[idx].stack)
    }

    /// Active route entry on the active tab's stack (ignoring modal overlays).
    #[inline]
    pub fn current(&self) -> &RouteEntry<R> {
        self.active_stack().current()
    }

    /// Active route on the active tab's stack.
    #[inline]
    pub fn current_route(&self) -> &R {
        self.active_stack().current_route()
    }

    /// Top-most shared modal if any, otherwise the active tab's current entry.
    #[inline]
    pub fn top(&self) -> &RouteEntry<R> {
        self.modals.last().unwrap_or_else(|| self.current())
    }

    /// Active stack depth of the currently selected tab.
    #[inline]
    pub fn depth(&self) -> usize {
        self.active_stack().depth()
    }

    /// Returns `true` if the active tab can navigate back.
    #[inline]
    pub fn can_go_back(&self) -> bool {
        self.active_stack().can_go_back()
    }

    /// Returns the route immediately below the active tab's current entry, if any.
    #[inline]
    pub fn previous_route(&self) -> Option<&R> {
        self.active_stack().previous_route()
    }

    /// Returns the [`RouteEntry`] immediately below the active tab's current entry, if any.
    #[inline]
    pub fn previous_entry(&self) -> Option<&RouteEntry<R>> {
        self.active_stack().previous_entry()
    }

    /// Returns the outermost view of every tab's current entry (used by `KeepTabs` retention).
    pub fn tab_current_views(&self) -> Vec<ViewId> {
        self.tabs
            .iter()
            .map(|t| t.stack.current().views[0])
            .collect()
    }

    /// Synchronously predicts whether a Back action (`dismiss_modal` or active-tab `pop`) can
    /// succeed without mutating router state, evaluating shared synchronous guards when popping.
    pub fn can_pop_sync(&self) -> bool {
        if !self.modals.is_empty() {
            return true;
        }
        self.active_stack()
            .can_pop_sync_with_guards(Some(&self.guards))
    }

    /// Returns `true` if the active tab can navigate forward.
    #[inline]
    pub fn can_go_forward(&self) -> bool {
        self.active_stack().can_go_forward()
    }

    /// Active shared modal overlay stack (bottom to top).
    #[inline]
    pub fn modals(&self) -> &[RouteEntry<R>] {
        &self.modals
    }

    /// Top-most active shared modal, if any.
    #[inline]
    pub fn active_modal(&self) -> Option<&RouteEntry<R>> {
        self.modals.last()
    }

    /// Returns `true` if at least one shared modal overlay is open.
    #[inline]
    pub fn has_modal(&self) -> bool {
        !self.modals.is_empty()
    }

    /// Returns a snapshot of the active tab and modal state without mutating state.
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
            active_tab_index: self.active_index as u32,
            active_tab_id: self.tabs[self.active_index].id.clone(),
            redirect_hops: 0,
        }
    }

    /// Where `step` leads, with every guard asked. Changes nothing.
    pub fn plan(&mut self, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        let mut planner = Planner {
            guards: &self.guards,
            #[cfg(feature = "devtools")]
            event_log: &mut self.event_log,
            next_id: self.next_entry_id,
        };
        let active = self.active_index;
        let base = self.tabs[active].stack.current();
        if let Some(plan) = planner.plan_modal(&self.modals, base, &step) {
            return plan.map(|plan| Plan { tab: active, ..plan });
        }
        let Step::SwitchTab(tab) = step else {
            let plan = self.tabs[active].stack.plan_with(&mut planner, step)?;
            return Ok(Plan { tab: active, ..plan });
        };
        let Some(slot) = self.tabs.get(tab) else { return Err(NavigationError::UnknownTab) };
        if tab == active {
            // Like tab bars do: the active tab goes back to its root.
            let plan = self.tabs[active].stack.plan_with(&mut planner, Step::PopToRoot)?;
            return Ok(Plan { tab, again: step, ..plan });
        }
        let shown = slot.stack.current();
        let action = NavigationAction::SwitchTab;
        let (target, hops) = planner.resolve(&base.route, shown.route.clone(), action)?;
        let redirected = target != shown.route;
        let (edit, entry) = if redirected {
            (Edit::Append { before: None }, RouteEntry::following(planner.next_id, target, Some(shown)))
        } else {
            (Edit::Stay, shown.clone())
        };
        Ok(Plan { edit, entry, action, hops, redirected, tab, position: None, arrived: None, again: step })
    }

    pub(crate) fn tab_current_entry(&self, index: usize) -> Option<&RouteEntry<R>> {
        self.tabs.get(index).map(|slot| slot.stack.current())
    }

    pub(crate) fn restore_tab(&mut self, tab: T, route: R) -> Option<R> {
        let &target = self.index_by_key.get(&tab)?;
        match self.guards.evaluate(Some(self.current_route()), route.clone(), NavigationAction::DeepLink).into_result() {
            Ok((resolved, _)) => {
                self.active_index = target;
                let _ = self.tabs[target].stack.replace(resolved);
                None
            }
            Err(NavigationError::Forbidden) => Some(route),
            Err(_) => None,
        }
    }

    pub(crate) fn resume_tabs(&mut self, first_id: u64, identity: Option<(u64, Vec<u64>)>) {
        let restored = identity.as_ref().map_or(0, |(id, _)| *id);
        let mut next = first_id.max(restored).max(self.next_entry_id).saturating_add(1);
        let active = &mut self.tabs[self.active_index].stack;
        active.resume_current(next, identity);
        next = next.max(active.current().entry_id.saturating_add(1));
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if index != self.active_index {
                tab.stack.resume_current(next, None);
                next = tab.stack.current().entry_id.saturating_add(1);
            }
        }
        self.next_entry_id = next;
    }

    /// A browser visit moves the cursor of its own stack. Resolve guards from the
    /// currently shown screen, even when the target belongs to a different tab.
    pub(crate) fn visit_tab(
        &mut self, tab: T, visit: crate::Visit<R>, action: NavigationAction,
    ) -> Result<Plan<R>, NavigationError> {
        let tab = *self.index_by_key.get(&tab).ok_or(NavigationError::UnknownTab)?;
        let mut planner = Planner {
            guards: &self.guards,
            #[cfg(feature = "devtools")]
            event_log: &mut self.event_log,
            next_id: self.next_entry_id,
        };
        let stack = &self.tabs[tab].stack;
        let mut plan = planner.reach_entry(&self.tabs[self.active_index].stack.current().route, visit.entry.clone(), action)?;
        plan.edit = match stack.entries().iter().position(|e| e.entry_id == visit.entry.entry_id) {
            Some(index) => Edit::Move { index, truncate: false },
            None => Edit::Insert { index: stack.entries().partition_point(|e| e.entry_id < visit.entry.entry_id) },
        };
        plan.tab = tab;
        plan.position = visit.position;
        plan.again = Step::Visit(visit);
        Ok(plan)
    }

    /// Carries out a plan made for the tabs as they are.
    pub fn commit(&mut self, plan: Plan<R>) -> NavigationTransition<R> {
        #[cfg(feature = "devtools")]
        if plan.action == NavigationAction::SwitchTab {
            let (from, to) = (self.current_route().to_path(), plan.entry.route.to_path());
            self.event_log.record(RouterEventKind::Replace, from, to, format!("switch tab -> {}", self.tabs[plan.tab].id));
        }
        self.next_entry_id = self.next_entry_id.max(plan.entry.entry_id.saturating_add(1));
        self.active_index = plan.tab;
        let modal = plan.is_modal();
        let slot = &mut self.tabs[plan.tab];
        #[cfg(feature = "devtools")]
        let mark = slot.stack.event_log().last_seq();
        let mut transition = if modal {
            slot.stack.commit_modals(plan, &mut self.modals)
        } else {
            slot.stack.commit(plan)
        };
        #[cfg(feature = "devtools")]
        self.event_log.mirror_since(slot.stack.event_log(), mark, Some(&slot.id));
        transition.active_tab_index = self.active_index as u32;
        transition.active_tab_id.clone_from(&slot.id);
        transition
    }

    fn step(&mut self, step: Step<R>) -> Result<NavigationTransition<R>, NavigationError> {
        let plan = self.plan(step)?;
        Ok(self.commit(plan))
    }

    /// Switches to `tab`, preserving both tabs' independent back-stacks.
    ///
    /// Re-selecting the already-active tab pops its stack back to root (Expo Router /
    /// `UITabBarController` convention).
    pub fn select_tab(&mut self, tab: T) -> Result<NavigationTransition<R>, NavigationError> {
        let index = *self.index_by_key.get(&tab).ok_or(NavigationError::UnknownTab)?;
        self.step(Step::SwitchTab(index))
    }

    /// Selects a tab by its zero-based registration index.
    pub fn switch_tab_by_index(&mut self, index: usize) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::SwitchTab(index))
    }

    /// Selects a tab by its wire `tab_id` string.
    pub fn switch_tab_by_id(&mut self, tab_id: &str) -> Result<NavigationTransition<R>, NavigationError> {
        let index = self.tabs.iter().position(|slot| slot.id == tab_id).ok_or(NavigationError::UnknownTab)?;
        self.step(Step::SwitchTab(index))
    }

    /// Pushes `route` onto the active tab's stack.
    pub fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Push(route))
    }

    /// Applies a deep-link route onto the active tab's stack.
    pub fn apply_deep_link(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::DeepLink(route))
    }

    /// Replaces the active tab's current route entry.
    pub fn replace(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Replace(route))
    }

    /// Pops one entry from the active tab's stack.
    pub fn pop(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Pop)
    }

    /// Pops the active tab's stack back to its root entry.
    pub fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::PopToRoot)
    }

    /// Moves the active tab's history cursor by `delta`.
    pub fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Go(delta))
    }

    /// Opens a modal overlay shared across all tabs without mutating any tab's back-stack.
    pub fn open_modal(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::OpenModal(route))
    }

    /// Dismisses the top-most shared modal overlay.
    pub fn dismiss_modal(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::DismissModal)
    }

    /// Dismisses the top-most shared modal if one is open, otherwise pops the active tab's stack.
    pub fn pop_or_dismiss(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        if self.has_modal() { self.dismiss_modal() } else { self.pop() }
    }

    /// Dismisses all open shared modals without touching any tab's back-stack.
    pub fn dismiss_all_modals(&mut self) -> usize {
        let count = self.modals.len();
        let _ = self.step(Step::DismissAllModals);
        count
    }
}
