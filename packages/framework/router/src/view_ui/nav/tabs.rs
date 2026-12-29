//! [`TabNavigator`] and tab-reselect hooks ([`use_tab_reselect`], [`use_tab_reselect_for`]).

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

use nativeview_reactive::{on_cleanup, try_use_context, LocalSignal, Memo, ReadSignal, Signal};

use crate::deeplink::{DeepLinkHydrationError, DeepLinkHydrationLimits, DeepLinkPlan};
use crate::route::Routable;
use crate::stack::{NavigationError, NavigationTransition, Step};
use crate::tabs::TabRouterState;

use super::lifecycle::try_use_is_focused;
use super::Navigator;

type ReselectCb = Rc<RefCell<dyn FnMut()>>;

struct ReselectEntry {
    id: u64,
    tab_index: Option<usize>,
    focused: Option<ReadSignal<bool>>,
    cb: ReselectCb,
}

#[derive(Default)]
struct ReselectInner {
    next_id: Cell<u64>,
    entries: RefCell<Vec<ReselectEntry>>,
}

/// Non-generic context provided by [`crate::Tabs`] so [`use_tab_reselect`] requires zero type
/// parameters and automatically filters out suspended/blurred tabs.
#[derive(Clone, Default)]
pub(crate) struct TabReselectContext(Rc<ReselectInner>);

impl TabReselectContext {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn register(
        &self,
        tab_index: Option<usize>,
        focused: Option<ReadSignal<bool>>,
        cb: impl FnMut() + 'static,
    ) {
        let id = self.0.next_id.get().wrapping_add(1).max(1);
        self.0.next_id.set(id);
        self.0.entries.borrow_mut().push(ReselectEntry {
            id,
            tab_index,
            focused,
            cb: Rc::new(RefCell::new(cb)),
        });
        let inner = Rc::clone(&self.0);
        on_cleanup(move || {
            inner.entries.borrow_mut().retain(|e| e.id != id);
        });
    }

    pub(crate) fn emit(&self, active_tab_index: usize) {
        let matching: Vec<ReselectCb> = self
            .0
            .entries
            .borrow()
            .iter()
            .filter(|e| {
                let tab_ok = e.tab_index.is_none_or(|idx| idx == active_tab_index);
                let focus_ok = e.focused.is_none_or(|sig| {
                    nativeview_reactive::untrack(|| sig.try_read()).unwrap_or(false)
                });
                tab_ok && focus_ok
            })
            .map(|e| Rc::clone(&e.cb))
            .collect();
        for cb in matching {
            if let Ok(mut f) = cb.try_borrow_mut() {
                (f)();
            }
        }
    }
}

/// Navigation handle provided by [`crate::Tabs`]: a [`Navigator`] of the active tab's stack that
/// also switches tabs.
pub struct TabNavigator<T: Copy + Eq + Ord + 'static, R: Routable> {
    pub(crate) nav: Navigator<R>,
    pub(crate) state: LocalSignal<Rc<RefCell<TabRouterState<T, R>>>>,
    pub(crate) active_tab_index: Signal<u32>,
    pub(crate) reselect: LocalSignal<TabReselectContext>,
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

    /// Switches to `tab` (or pops the active tab to root and fires [`use_tab_reselect`] hooks
    /// when `tab` is already active).
    pub fn select_tab(&self, tab: T) -> Result<NavigationTransition<R>, NavigationError> {
        let index = self
            .with_state(|s| s.tab_keys().iter().position(|&key| key == tab))
            .ok_or(NavigationError::UnknownTab)?;
        self.switch_tab_by_index(index)
    }

    /// Switches to the tab at zero-based registration `index`, firing [`use_tab_reselect`] hooks
    /// if `index` is already the active tab and the transition commits (including after a deferred
    /// [`crate::LeaveAttempt::proceed`]).
    pub fn switch_tab_by_index(
        &self,
        index: usize,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        self.nav.run(Step::SwitchTab(index))
    }

    /// Atomically hydrates a declarative [`DeepLinkPlan`] targeting a tab, its synthetic
    /// back-stack, and shared modals while respecting synchronous guards and [`crate::use_leave_guard`].
    pub fn hydrate_deep_link(
        &self,
        plan: &DeepLinkPlan<R, T>,
        limits: DeepLinkHydrationLimits,
    ) -> Result<NavigationTransition<R>, DeepLinkHydrationError> {
        plan.validate(limits)?;
        let tab_index = match plan.tab {
            Some(key) => Some(
                self.with_state(|s| s.tab_keys().iter().position(|&k| k == key))
                    .ok_or(DeepLinkHydrationError::Navigation(
                        NavigationError::UnknownTab,
                    ))?,
            ),
            None => None,
        };
        let done = self
            .nav
            .run(Step::HydrateTab {
                tab_index,
                routes: plan.stack.clone(),
                modals: plan.modals.clone(),
            })
            .map_err(DeepLinkHydrationError::Navigation)?;
        if plan.drawer_open == Some(false) {
            self.nav.close_enclosing_drawers();
        }
        Ok(done)
    }
}

/// Returns the [`TabNavigator<T, R>`] from the nearest enclosing [`crate::Tabs`].
pub fn use_tab_navigator<T: Copy + Eq + Ord + 'static, R: Routable>() -> TabNavigator<T, R> {
    try_use_tab_navigator::<T, R>().expect("use_tab_navigator called outside a Tabs scope")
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

/// Registers a scoped callback invoked when the user activates the *already-active* tab (enabling
/// standard iOS/Android scroll-to-top and pop-to-root ergonomics).
///
/// Automatically respects screen focus so retained inactive tabs (`RetentionPolicy::KeepTabs`)
/// never fire falsely, and cleans up on scope unmount.
pub fn use_tab_reselect(cb: impl FnMut() + 'static) {
    let Some(reselect) = try_use_context::<TabReselectContext>() else {
        return;
    };
    let focused = try_use_is_focused();
    reselect.register(None, focused, cb);
}

/// Registers a scoped callback invoked specifically when `tab` is re-selected while already active
/// (useful both inside tab screens and inside tab bar shell components).
pub fn use_tab_reselect_for<T: Copy + Eq + Ord + 'static, R: Routable>(
    tab: T,
    cb: impl FnMut() + 'static,
) {
    let Some(tabs) = try_use_tab_navigator::<T, R>() else {
        return;
    };
    let Some(index) = tabs.with_state(|s| s.tab_keys().iter().position(|&k| k == tab)) else {
        return;
    };
    if let Ok(reselect) = tabs.reselect.try_with_untracked(Clone::clone) {
        reselect.register(Some(index), None, cb);
    }
}
