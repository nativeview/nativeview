//! Live router handles connecting [`RouterState`], [`TabRouterState`], or [`Navigator`] to
//! [`super::router_devtools_plugin`] (`devtools` feature).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{current_scope_id, current_surface_waker, register_drain_hook, SurfaceWaker};

use crate::route::Routable;
use crate::stack::{NavigationError, NavigationTransition, RouterState};
use crate::tabs::TabRouterState;
use crate::view_ui::{Navigator, SharedDriver};

use super::inspect::{build_snapshot, RouterSnapshotData, TabInfoSnapshot};

pub(crate) trait RouterDevToolsBackend<R: Routable> {
    fn snapshot_data(&self) -> RouterSnapshotData;
    fn push(&self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    fn replace(&self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    fn go(&self, delta: isize) -> Result<NavigationTransition<R>, NavigationError>;
    fn apply_deep_link(&self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    fn dismiss_modal(&self) -> Result<NavigationTransition<R>, NavigationError>;
    fn clear_event_log(&self);
}

impl<R: Routable> RouterDevToolsBackend<R> for Rc<RefCell<RouterState<R>>> {
    fn snapshot_data(&self) -> RouterSnapshotData {
        let r = self.borrow();
        build_snapshot(
            r.entries(),
            r.cursor(),
            r.modals(),
            r.event_log().snapshot_vec(),
            None,
        )
    }
    fn push(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().push(route)
    }
    fn replace(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().replace(route)
    }
    fn go(&self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().go(delta)
    }
    fn apply_deep_link(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().apply_deep_link(route)
    }
    fn dismiss_modal(&self) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().dismiss_modal()
    }
    fn clear_event_log(&self) {
        self.borrow_mut().clear_event_log();
    }
}

impl<T: Copy + Eq + Ord + 'static, R: Routable> RouterDevToolsBackend<R>
    for Rc<RefCell<TabRouterState<T, R>>>
{
    fn snapshot_data(&self) -> RouterSnapshotData {
        let r = self.borrow();
        let stack = r.active_stack();
        let tab_info = Some(TabInfoSnapshot {
            active_index: r.active_tab_index(),
            active_id: r.active_tab_id().to_owned(),
            tab_count: r.tab_count(),
        });
        build_snapshot(
            stack.entries(),
            stack.cursor(),
            r.modals(),
            r.event_log().snapshot_vec(),
            tab_info,
        )
    }
    fn push(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().push(route)
    }
    fn replace(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().replace(route)
    }
    fn go(&self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().go(delta)
    }
    fn apply_deep_link(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().apply_deep_link(route)
    }
    fn dismiss_modal(&self) -> Result<NavigationTransition<R>, NavigationError> {
        self.borrow_mut().dismiss_modal()
    }
    fn clear_event_log(&self) {
        self.borrow_mut().clear_event_log();
    }
}

/// Cross-runtime reactive handle connecting a live [`Navigator<R>`] to
/// [`super::router_devtools_plugin`].
///
/// Mutations triggered from the DevTools plugin's isolated `ReactiveSurface` or headless `invoke()`
/// safely mutate the underlying [`crate::NavDriver<R>`] and wake the app surface's drain hook to
/// sync reactive signals (`rev`, `route_uri`) inside the app's own `ReactiveRuntime`.
pub struct ReactiveRouterHandle<R: Routable> {
    driver: SharedDriver<R>,
    pending_sync: Rc<Cell<bool>>,
    waker: SurfaceWaker,
}

impl<R: Routable> Clone for ReactiveRouterHandle<R> {
    fn clone(&self) -> Self {
        Self {
            driver: Rc::clone(&self.driver),
            pending_sync: Rc::clone(&self.pending_sync),
            waker: self.waker.clone(),
        }
    }
}

impl<R: Routable> ReactiveRouterHandle<R> {
    /// Captures the live driver backing `nav` and registers a pre-poll drain hook in the current
    /// reactive scope so DevTools mutations synchronize the app surface safely across runtimes.
    pub fn from_navigator(nav: Navigator<R>) -> Self {
        let scope = current_scope_id();
        let driver = nav.driver.with_untracked(Rc::clone);
        Self::from_parts(scope, driver, move || nav.notify_external_sync())
    }

    pub(crate) fn from_parts(
        scope: nativeview_reactive::ScopeId,
        driver: SharedDriver<R>,
        on_sync: impl Fn() + 'static,
    ) -> Self {
        let pending_sync = Rc::new(Cell::new(false));
        let pending_for_hook = Rc::clone(&pending_sync);
        let waker = current_surface_waker();
        let _ = register_drain_hook(scope, move || {
            if pending_for_hook.replace(false) {
                on_sync();
            }
        });
        Self {
            driver,
            pending_sync,
            waker,
        }
    }

    fn wake_app(&self) {
        self.pending_sync.set(true);
        self.waker.wake();
    }
}

impl<R: Routable> RouterDevToolsBackend<R> for ReactiveRouterHandle<R> {
    fn snapshot_data(&self) -> RouterSnapshotData {
        let d = self.driver.borrow();
        let entries = d.devtools_entries();
        let cursor = d.devtools_cursor();
        let modals = d.devtools_modals();
        let events = d.devtools_event_log_snapshot();
        let tab_info = d.devtools_tab_info().map(|(active_index, active_id, tab_count)| {
            TabInfoSnapshot {
                active_index,
                active_id,
                tab_count,
            }
        });
        build_snapshot(&entries, cursor, &modals, events, tab_info)
    }
    fn push(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.driver.borrow_mut().push(route);
        if res.is_ok() {
            self.wake_app();
        }
        res
    }
    fn replace(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.driver.borrow_mut().replace(route);
        if res.is_ok() {
            self.wake_app();
        }
        res
    }
    fn go(&self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.driver.borrow_mut().go(delta);
        if res.is_ok() {
            self.wake_app();
        }
        res
    }
    fn apply_deep_link(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.driver.borrow_mut().apply_deep_link(route);
        if res.is_ok() {
            self.wake_app();
        }
        res
    }
    fn dismiss_modal(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.driver.borrow_mut().dismiss_modal();
        if res.is_ok() {
            self.wake_app();
        }
        res
    }
    fn clear_event_log(&self) {
        self.driver.borrow_mut().devtools_clear_event_log();
    }
}

/// Cloneable type-erased live router handle consumed by [`super::router_devtools_plugin`].
pub struct RouterDevToolsHandle<R: Routable> {
    backend: Rc<dyn RouterDevToolsBackend<R>>,
}

impl<R: Routable> Clone for RouterDevToolsHandle<R> {
    fn clone(&self) -> Self {
        Self {
            backend: Rc::clone(&self.backend),
        }
    }
}

impl<R: Routable> RouterDevToolsHandle<R> {
    /// Captures a complete immutable snapshot of the live router state.
    pub fn snapshot_data(&self) -> RouterSnapshotData {
        self.backend.snapshot_data()
    }

    /// Pushes `route` onto the live router stack.
    pub fn push(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.backend.push(route)
    }

    /// Replaces the current route entry on the live router stack.
    pub fn replace(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.backend.replace(route)
    }

    /// Moves the history cursor by `delta` without truncating forward entries.
    pub fn go(&self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        self.backend.go(delta)
    }

    /// Applies a deep-link route onto the live router stack.
    pub fn apply_deep_link(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.backend.apply_deep_link(route)
    }

    /// Dismisses the top-most active modal overlay.
    pub fn dismiss_modal(&self) -> Result<NavigationTransition<R>, NavigationError> {
        self.backend.dismiss_modal()
    }

    /// Clears the live router's bounded navigation & guard event log.
    pub fn clear_event_log(&self) {
        self.backend.clear_event_log();
    }
}

/// Conversion trait allowing [`super::router_devtools_plugin`] to accept
/// `Rc<RefCell<RouterState<R>>>`, [`ReactiveRouterHandle<R>`],
/// `Rc<RefCell<TabRouterState<T, R>>>`, or [`RouterDevToolsHandle<R>`] with full type inference.
pub trait IntoRouterHandle {
    /// Concrete [`Routable`] type managed by this router handle.
    type Route: Routable;

    /// Converts `self` into a [`RouterDevToolsHandle`].
    fn into_router_handle(self) -> RouterDevToolsHandle<Self::Route>;
}

impl<R: Routable> IntoRouterHandle for RouterDevToolsHandle<R> {
    type Route = R;

    fn into_router_handle(self) -> RouterDevToolsHandle<R> {
        self
    }
}

impl<R: Routable> IntoRouterHandle for Rc<RefCell<RouterState<R>>> {
    type Route = R;

    fn into_router_handle(self) -> RouterDevToolsHandle<R> {
        RouterDevToolsHandle {
            backend: Rc::new(self),
        }
    }
}

impl<R: Routable> IntoRouterHandle for ReactiveRouterHandle<R> {
    type Route = R;

    fn into_router_handle(self) -> RouterDevToolsHandle<R> {
        RouterDevToolsHandle {
            backend: Rc::new(self),
        }
    }
}

impl<T: Copy + Eq + Ord + 'static, R: Routable> IntoRouterHandle
    for Rc<RefCell<TabRouterState<T, R>>>
{
    type Route = R;

    fn into_router_handle(self) -> RouterDevToolsHandle<R> {
        RouterDevToolsHandle {
            backend: Rc::new(self),
        }
    }
}
