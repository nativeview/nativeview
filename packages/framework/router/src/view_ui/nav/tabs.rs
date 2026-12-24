//! [`TabNavigator`]: the [`Navigator`] of a router with tabs.

use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;

use nativeview_reactive::{try_use_context, LocalSignal, Memo, Signal};

use crate::route::Routable;
use crate::stack::{NavigationError, NavigationTransition};
use crate::tabs::TabRouterState;

use super::Navigator;

/// Navigation handle provided by [`crate::Tabs`]: a [`Navigator`] of the active tab's stack that
/// also switches tabs.
pub struct TabNavigator<T: Copy + Eq + Ord + 'static, R: Routable> {
    pub(crate) nav: Navigator<R>,
    pub(crate) state: LocalSignal<Rc<RefCell<TabRouterState<T, R>>>>,
    pub(crate) active_tab_index: Signal<u32>,
}

impl<T: Copy + Eq + Ord + 'static, R: Routable> Copy for TabNavigator<T, R> {}

impl<T: Copy + Eq + Ord + 'static, R: Routable> Clone for TabNavigator<T, R> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Copy + Eq + Ord + 'static, R: Routable> Deref for TabNavigator<T, R> {
    type Target = Navigator<R>;

    #[inline]
    fn deref(&self) -> &Navigator<R> {
        &self.nav
    }
}

impl<T: Copy + Eq + Ord + 'static, R: Routable> TabNavigator<T, R> {
    fn with_state<Out>(&self, f: impl FnOnce(&mut TabRouterState<T, R>) -> Out) -> Out {
        let rc = self.state.with_untracked(Rc::clone);
        f(&mut rc.borrow_mut())
    }

    /// Flat active tab index signal stored in `StateSlab` for SSR/hot-reload snapshots.
    #[inline]
    pub fn active_tab_index_signal(&self) -> Signal<u32> {
        self.active_tab_index
    }

    /// Returns the currently active tab key.
    pub fn active_tab(&self) -> T {
        self.with_state(|s| s.active_tab())
    }

    /// Returns the zero-based registration index of the active tab.
    pub fn active_tab_index(&self) -> usize {
        self.with_state(|s| s.active_tab_index())
    }

    /// Switches to `tab` (or pops the active tab to root when re-selected).
    pub fn select_tab(&self, tab: T) -> Result<NavigationTransition<R>, NavigationError> {
        let index = self
            .with_state(|s| s.tab_keys().iter().position(|&key| key == tab))
            .ok_or(NavigationError::UnknownTab)?;
        self.switch_tab_by_index(index)
    }

    /// Switches to the tab at zero-based registration `index`.
    pub fn switch_tab_by_index(
        &self,
        index: usize,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        let target = self.with_state(|s| s.route_after_switch(index));
        let this = *self;
        self.nav.may_leave(target.as_ref(), move |_| drop(this.switch_tab_by_index(index)))?;
        let done = self.nav.step(|_| self.with_state(|s| s.switch_tab_by_index(index)))?;
        self.active_tab_index.set(done.active_tab_index);
        Ok(done)
    }
}

/// Returns the [`TabNavigator<T, R>`] from the nearest enclosing [`Tabs`].
pub fn use_tab_navigator<T: Copy + Eq + Ord + 'static, R: Routable>() -> TabNavigator<T, R> {
    try_use_tab_navigator::<T, R>()
        .expect("use_tab_navigator called outside a Tabs scope")
}

/// Fallible variant of [`use_tab_navigator`].
pub fn try_use_tab_navigator<T: Copy + Eq + Ord + 'static, R: Routable>() -> Option<TabNavigator<T, R>> {
    try_use_context::<TabNavigator<T, R>>()
}

/// Returns a reactive [`Memo<T>`] tracking the active tab key `T`.
pub fn use_active_tab<T: Copy + Eq + Ord + 'static, R: Routable>() -> Memo<T> {
    let tabs = use_tab_navigator::<T, R>();
    Memo::new(move || {
        let _ = tabs.nav.rev.get();
        tabs.active_tab()
    })
}
