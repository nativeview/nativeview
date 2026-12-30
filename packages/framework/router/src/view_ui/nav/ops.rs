//! [`RouteOps`] implementations for outermost screens and hooks reading the nearest router.

use std::any::Any;

use nativeview_reactive::{on_cleanup, try_use_context, Memo};

use crate::guard::NavigationGuard;
use crate::route::Routable;
use crate::stack::{HistoryMode, NavigationError, RouteEntry, ViewId};

use super::scope::{Destination, RouteOps};
use super::Navigator;

pub(super) struct NoOps;

impl<R: Routable> RouteOps<R> for NoOps {
    fn href(&self, route: &R) -> String {
        route.to_path()
    }
    fn navigate(&self, _: R, _: Destination) -> Result<(), NavigationError> {
        Err(NavigationError::Blocked)
    }
    fn edit(&self, _: HistoryMode, _: &mut dyn FnMut(&mut R)) -> Result<(), NavigationError> {
        Err(NavigationError::Blocked)
    }
    fn part_of(&self, _: &dyn Any) -> Option<R> {
        None
    }
}

/// Operations of a screen of the outermost outlet, or of the frame around it (`view: None`).
pub(super) struct ScreenOps<R: Routable> {
    pub(super) nav: Navigator<R>,
    pub(super) view: Option<ViewId>,
}

impl<R: Routable> RouteOps<R> for ScreenOps<R> {
    fn below(&self, steps: isize) -> Option<RouteEntry<R>> {
        let _ = self.nav.rev.get();
        self.nav.with_driver(|driver| driver.entry_at(-steps))
    }

    fn pop(&self) -> Result<(), NavigationError> {
        self.nav.pop().map(drop)
    }

    fn can_pop_sync(&self) -> bool {
        self.nav.can_pop_sync()
    }

    fn has_modal(&self) -> bool {
        self.nav.has_modal()
    }

    fn href(&self, route: &R) -> String {
        self.nav.with_driver(|d| d.href_for(route))
    }

    fn navigate(&self, route: R, to: Destination) -> Result<(), NavigationError> {
        match to {
            Destination::History(HistoryMode::Push) => self.nav.push(route),
            Destination::History(HistoryMode::Replace) => self.nav.replace(route),
            Destination::Modal => self.nav.open_modal(route),
        }
        .map(drop)
    }

    fn preload(&self, route: R) {
        self.nav.preload(route);
    }

    fn edit(&self, mode: HistoryMode, f: &mut dyn FnMut(&mut R)) -> Result<(), NavigationError> {
        let current = self.nav.current_entry();
        if self.view.is_some_and(|view| current.views.first() != Some(&view)) {
            // A late write of a screen in the background must not change another one's address.
            return Err(NavigationError::NotShown);
        }
        let mut next = current.route.clone();
        f(&mut next);
        self.nav.apply_edit(mode, current, next)
    }

    #[expect(clippy::disallowed_methods, reason = "leave guards of nested routes do not know the outermost type")]
    fn part_of(&self, outermost: &dyn Any) -> Option<R> {
        outermost.downcast_ref::<R>().cloned()
    }
}

/// Registers `guard` for as long as the current view lives. To ask before unsaved work is lost,
/// use [`use_leave_guard`](super::use_leave_guard).
pub fn use_guard<R: Routable>(guard: impl NavigationGuard<R> + 'static) {
    let nav = use_router::<R>();
    let id = nav.add_guard(guard);
    on_cleanup(move || {
        nav.remove_guard(id);
    });
}

/// Returns the [`Navigator<R>`] from the nearest enclosing [`RouterProvider`](crate::RouterProvider)
/// or [`Tabs`](crate::Tabs).
pub fn use_router<R: Routable>() -> Navigator<R> {
    try_use_router::<R>().expect("use_router called outside a RouterProvider or Tabs scope")
}

/// Fallible variant of [`use_router`].
pub fn try_use_router<R: Routable>() -> Option<Navigator<R>> {
    try_use_context::<Navigator<R>>()
}

/// Returns a reactive [`Memo<Option<R>>`] tracking the top-most modal route.
pub fn use_active_modal<R: Routable>() -> Memo<Option<R>> {
    let nav = use_router::<R>();
    Memo::new(move || {
        let _ = nav.rev.get();
        nav.active_modal()
    })
}

/// Returns a reactive [`Memo<Option<R>>`] tracking the route denied with 403 Forbidden, if any.
pub fn use_forbidden_route<R: Routable>() -> Memo<Option<R>> {
    let nav = use_router::<R>();
    Memo::new(move || nav.forbidden_route())
}

/// Returns a reactive [`Memo<bool>`] tracking synchronous [`Navigator::can_pop_sync`].
pub fn use_can_pop_sync<R: Routable>() -> Memo<bool> {
    let nav = use_router::<R>();
    Memo::new(move || {
        let _ = nav.rev.get();
        nav.can_pop_sync()
    })
}
