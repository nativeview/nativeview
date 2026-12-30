//! Multi-tab navigation state machine (`TabRouterState<T, R>`) with independent per-tab back-stacks,
//! re-tap pop-to-root semantics, and a shared modal overlay stack.

mod actions;
mod chrome;
pub use chrome::{TabBadge, TabBarAccessory, TabBarAdaptation, TabBarMinimizeBehavior, TabBarScroll};

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

#[cfg(feature = "devtools")]
use crate::devtools::{RouterEventKind, RouterEventLog};
use crate::guard::{guard_fn, GuardChain, GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::Routable;
use crate::stack::{
    Edit, GetIdFn, NavDirection, NavigationAction, NavigationError, NavigationTransition, Plan,
    Planner, RouteEntry, RouterState, Step, ViewId,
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
    /// Optional display label, defaulting to the root document title or stable tab ID.
    pub label: Option<std::borrow::Cow<'static, str>>,
    /// Optional tab status.
    pub badge: TabBadge,
}

impl<T, R> TabSpec<T, R> {
    /// Creates a tab descriptor with `key`, wire `id`, and initial `root` route.
    pub fn new(key: T, id: impl Into<String>, root: R) -> Self {
        Self {
            key,
            id: id.into(),
            root,
            label: None,
            badge: TabBadge::None,
        }
    }

    /// Override the label displayed in the tab strip and sidebar.
    pub fn label(mut self, text: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.label = Some(text.into());
        self
    }

    /// Attach an unread mark, count or short status.
    pub fn badge(mut self, badge: impl Into<TabBadge>) -> Self {
        self.badge = badge.into();
        self
    }
}

#[derive(Debug, Clone)]
struct TabSlot<T, R: Routable> {
    key: T,
    id: String,
    stack: RouterState<R>,
    label: std::borrow::Cow<'static, str>,
    badge: TabBadge,
}

/// Expo Router / `UITabBarController`-style tab router with independent history stacks per tab `T`
/// and a shared modal overlay stack.
#[derive(Clone)]
pub struct TabRouterState<T: Copy + Eq + Ord + 'static, R: Routable> {
    tabs: Vec<TabSlot<T, R>>,
    index_by_key: BTreeMap<T, usize>,
    active_index: usize,
    next_entry_id: u64,
    modals: Vec<RouteEntry<R>>,
    guards: GuardChain<R>,
    get_id: Option<Arc<GetIdFn<R>>>,
    #[cfg(feature = "devtools")]
    event_log: RouterEventLog,
}

impl<T: Copy + Eq + Ord + fmt::Debug + 'static, R: Routable> fmt::Debug for TabRouterState<T, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TabRouterState")
            .field("tabs", &self.tabs)
            .field("active_index", &self.active_index)
            .field("next_entry_id", &self.next_entry_id)
            .field("modals", &self.modals)
            .field("guards", &self.guards)
            .field("has_get_id", &self.get_id.is_some())
            .finish()
    }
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
            let label = spec.label.or_else(|| spec.root.document_title())
                .unwrap_or_else(|| spec.id.clone().into());
            let stack = RouterState::with_starting_id(spec.root, next_entry_id);
            next_entry_id = next_entry_id.saturating_add(1);
            tabs.push(TabSlot {
                key: spec.key,
                id: spec.id,
                label,
                badge: spec.badge,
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
            get_id: None,
            #[cfg(feature = "devtools")]
            event_log: RouterEventLog::new(),
        })
    }

    /// Configures a shared per-instance identity resolver (`get_id`) across all tab stacks.
    pub fn with_get_id(
        mut self,
        get_id: impl Fn(&R) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.set_get_id(Arc::new(get_id));
        self
    }

    /// Sets or replaces the shared per-instance identity resolver (`get_id`) across all tabs.
    pub fn set_get_id(&mut self, get_id: Arc<GetIdFn<R>>) {
        for slot in &mut self.tabs {
            slot.stack.set_get_id(Arc::clone(&get_id));
        }
        self.get_id = Some(get_id);
    }

    pub(crate) fn resolve_instance_id(&self, route: &R) -> Option<String> {
        self.get_id
            .as_deref()
            .and_then(|f| f(route))
            .or_else(|| route.route_instance_id().map(std::borrow::Cow::into_owned))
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
            direction: NavDirection::Replace,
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
            get_id: self.get_id.as_deref(),
            #[cfg(feature = "devtools")]
            event_log: &mut self.event_log,
            next_id: self.next_entry_id,
        };
        let active = self.active_index;
        let base = self.tabs[active].stack.current();
        if let Some(plan) = planner.plan_modal(&self.modals, base, &step) {
            return plan.map(|plan| Plan { tab: active, ..plan });
        }
        if let Step::HydrateTab {
            tab_index,
            routes,
            modals,
        } = step
        {
            let tab = match tab_index {
                Some(idx) if idx < self.tabs.len() => idx,
                Some(_) => return Err(NavigationError::UnknownTab),
                None => active,
            };
            let mut plan = self.tabs[tab].stack.plan_with(
                &mut planner,
                Step::Reset {
                    routes: routes.clone(),
                    modals: modals.clone(),
                },
            )?;
            plan.tab = tab;
            plan.again = Step::HydrateTab {
                tab_index: Some(tab),
                routes,
                modals,
            };
            return Ok(plan);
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
            let id_str = planner.resolve_instance_id(&target, None);
            (
                Edit::Append { before: None },
                RouteEntry::following_with_id(planner.next_id, target, id_str, Some(shown)),
            )
        } else {
            (Edit::Stay, shown.clone())
        };
        Ok(Plan {
            edit,
            entry,
            action,
            direction: NavDirection::Replace,
            hops,
            redirected,
            tab,
            position: None,
            arrived: None,
            again: step,
        })
    }

    /// Plans an atomic hydration of `target_tab` (or active tab when `None`), its stack, and
    /// shared modals without mutating state until committed.
    pub(crate) fn plan_hydrate_tab_stack(
        &mut self,
        target_tab: Option<T>,
        routes: Vec<R>,
        modals: Vec<R>,
    ) -> Result<Plan<R>, NavigationError> {
        let tab = match target_tab {
            Some(key) => *self
                .index_by_key
                .get(&key)
                .ok_or(NavigationError::UnknownTab)?,
            None => self.active_index,
        };
        let mut planner = Planner {
            guards: &self.guards,
            get_id: self.get_id.as_deref(),
            #[cfg(feature = "devtools")]
            event_log: &mut self.event_log,
            next_id: self.next_entry_id,
        };
        let mut plan = self.tabs[tab].stack.plan_with(
            &mut planner,
            Step::Reset {
                routes: routes.clone(),
                modals: modals.clone(),
            },
        )?;
        plan.tab = tab;
        plan.again = Step::HydrateTab {
            tab_index: Some(tab),
            routes,
            modals,
        };
        Ok(plan)
    }

    /// Atomically switches to `target_tab` (if specified), replaces that tab's stack with
    /// `routes`, and replaces the shared modal stack with `modals`.
    pub fn hydrate_tab_stack(
        &mut self,
        target_tab: Option<T>,
        routes: Vec<R>,
        modals: Vec<R>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        let plan = self.plan_hydrate_tab_stack(target_tab, routes, modals)?;
        Ok(self.commit(plan))
    }

    pub(crate) fn bar_items(&self) -> impl Iterator<Item = (T, &str, &TabBadge)> {
        self.tabs.iter().map(|t| (t.key, t.label.as_ref(), &t.badge))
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
            get_id: self.get_id.as_deref(),
            #[cfg(feature = "devtools")]
            event_log: &mut self.event_log,
            next_id: self.next_entry_id,
        };
        let stack = &self.tabs[tab].stack;
        let direction = match action {
            NavigationAction::Pop | NavigationAction::PopToRoot => NavDirection::Backward,
            NavigationAction::Push | NavigationAction::DeepLink => NavDirection::Forward,
            _ => NavDirection::Replace,
        };
        let mut plan = planner.reach_entry(
            &self.tabs[self.active_index].stack.current().route,
            visit.entry.clone(),
            action,
            direction,
        )?;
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
        if let Edit::Reset { entries, modals } = &plan.edit {
            let max_id = entries
                .iter()
                .chain(modals.iter())
                .map(|e| e.entry_id)
                .max()
                .unwrap_or(0);
            self.next_entry_id = self.next_entry_id.max(max_id.saturating_add(1));
        }
        self.next_entry_id = self.next_entry_id.max(plan.entry.entry_id.saturating_add(1));
        self.active_index = plan.tab;
        let modal = plan.is_modal();
        let is_reset = matches!(plan.edit, Edit::Reset { .. });
        let slot = &mut self.tabs[plan.tab];
        #[cfg(feature = "devtools")]
        let mark = slot.stack.event_log().last_seq();
        let mut transition = if modal || is_reset {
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

    pub(super) fn step(&mut self, step: Step<R>) -> Result<NavigationTransition<R>, NavigationError> {
        let plan = self.plan(step)?;
        Ok(self.commit(plan))
    }
}
