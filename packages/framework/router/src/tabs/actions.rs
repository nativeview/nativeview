//! High-level navigation actions, stack operations, and [`NavigationPath`] persistence methods
//! on [`TabRouterState`].

use std::sync::Arc;

use crate::route::Routable;
use crate::stack::{
    NavigationError, NavigationPath, NavigationPathEntry, NavigationTransition, PathDecodeError,
    PathLimits, RouteEntry, RouterState, Step,
};

use super::TabRouterState;

impl<T: Copy + Eq + Ord + 'static, R: Routable> TabRouterState<T, R> {
    /// Switches to `tab`, preserving both tabs' independent back-stacks.
    ///
    /// Re-selecting the already-active tab pops its stack back to root (Expo Router /
    /// `UITabBarController` convention).
    pub fn select_tab(&mut self, tab: T) -> Result<NavigationTransition<R>, NavigationError> {
        let index = *self.index_by_key.get(&tab).ok_or(NavigationError::UnknownTab)?;
        self.step(Step::SwitchTab(index))
    }

    /// Selects a tab by its zero-based registration index.
    pub fn switch_tab_by_index(
        &mut self,
        index: usize,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::SwitchTab(index))
    }

    /// Selects a tab by its wire `tab_id` string.
    pub fn switch_tab_by_id(
        &mut self,
        tab_id: &str,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        let index = self
            .tabs
            .iter()
            .position(|slot| slot.id == tab_id)
            .ok_or(NavigationError::UnknownTab)?;
        self.step(Step::SwitchTab(index))
    }

    /// Pushes `route` onto the active tab's stack.
    pub fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Push(route))
    }

    /// Pushes `route` with an explicit per-instance `instance_id` onto the active tab's stack.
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

    /// Pops backward within the active tab's stack to the nearest entry matching `predicate`.
    pub fn pop_to(
        &mut self,
        predicate: impl Fn(&R) -> bool,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        let index = self
            .active_stack()
            .find_pop_to_index(&predicate)
            .ok_or(NavigationError::RouteNotFound)?;
        self.step(Step::PopToIndex(index))
    }

    /// Pops backward within the active tab's stack to the nearest entry equal to `target`.
    pub fn pop_to_route(&mut self, target: &R) -> Result<NavigationTransition<R>, NavigationError> {
        self.pop_to(|r| r == target)
    }

    /// Pops up to `count` entries from the active tab's stack, clamped to root.
    pub fn pop_n(&mut self, count: usize) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::PopN(count))
    }

    /// Atomically replaces the active tab's history stack with `routes`.
    pub fn replace_stack(
        &mut self,
        routes: Vec<R>,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        self.step(Step::Reset {
            routes,
            modals: Vec::new(),
        })
    }

    /// Alias for [`Self::replace_stack`]: atomically resets the active tab's stack to `routes`.
    pub fn reset(&mut self, routes: Vec<R>) -> Result<NavigationTransition<R>, NavigationError> {
        self.replace_stack(routes)
    }

    /// Captures a versioned [`NavigationPath`] for the active tab (including `active_tab_id` and
    /// shared modals).
    pub fn to_navigation_path(&self, schema_version: u32) -> NavigationPath<R> {
        let mut path = NavigationPath::from_router(self.active_stack(), schema_version);
        path.modals = self
            .modals
            .iter()
            .map(|e| NavigationPathEntry {
                route: e.route.clone(),
                instance_id: e.instance_id.clone(),
            })
            .collect();
        path.active_tab_id = Some(self.active_tab_id().to_owned());
        path
    }

    /// Restores active tab selection, stack entries, cursor, and shared modals from encoded bytes;
    /// leaves state untouched on corrupt/incompatible data.
    pub fn restore_navigation_path(
        &mut self,
        bytes: &[u8],
        expected_schema_version: u32,
        limits: PathLimits,
    ) -> Result<(), PathDecodeError> {
        let path = crate::stack::decode_navigation_path_with_limits::<R>(
            bytes,
            expected_schema_version,
            limits,
        )?;
        let target_idx = path
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().position(|s| s.id == id))
            .unwrap_or(self.active_index);
        let mut tab_path = path;
        let modals_only = std::mem::take(&mut tab_path.modals);
        let fallback = self.tabs[target_idx].stack.current_route().clone();
        let restored = RouterState::from_navigation_path_starting_at(
            tab_path,
            fallback,
            self.next_entry_id,
        );
        let mut next_id = self.next_entry_id.max(
            restored
                .entries()
                .iter()
                .map(|e| e.entry_id)
                .max()
                .unwrap_or(0)
                .saturating_add(1),
        );
        let mut rebuilt_modals = Vec::with_capacity(modals_only.len());
        for m in modals_only {
            rebuilt_modals.push(RouteEntry::following_with_id(
                next_id,
                m.route,
                m.instance_id,
                None,
            ));
            next_id = next_id.saturating_add(1);
        }
        self.active_index = target_idx;
        self.tabs[target_idx].stack = restored;
        if let Some(get_id) = &self.get_id {
            self.tabs[target_idx].stack.set_get_id(Arc::clone(get_id));
        }
        self.modals = rebuilt_modals;
        self.next_entry_id = next_id;
        Ok(())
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
        if self.has_modal() {
            self.dismiss_modal()
        } else {
            self.pop()
        }
    }

    /// Dismisses all open shared modals without touching any tab's back-stack.
    pub fn dismiss_all_modals(&mut self) -> usize {
        let count = self.modals.len();
        let _ = self.step(Step::DismissAllModals);
        count
    }
}
