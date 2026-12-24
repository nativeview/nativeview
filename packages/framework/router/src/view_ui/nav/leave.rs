//! [`use_leave_guard`]: asking before a view with unsaved work is left.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{on_cleanup, try_use_context, untrack};

use crate::route::Routable;
use crate::stack::{RouteEntry, ViewId};

use super::scope::use_route_scope;

/// View a scope belongs to: the innermost outlet's.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CurrentView(pub(crate) ViewId);

/// A navigation held up by [`use_leave_guard`].
#[derive(Clone)]
pub struct LeaveAttempt {
    proceed: Rc<dyn Fn()>,
}

impl LeaveAttempt {
    /// Leaves after all, e.g. once the user chose to discard the changes.
    pub fn proceed(&self) {
        (self.proceed)();
    }
}

/// Whether something is shown on a route of the outermost type.
type ShownFn = Rc<dyn Fn(&dyn Any) -> bool>;

struct LeaveGuard {
    id: u64,
    view: Option<ViewId>,
    /// Whether the guarded part of the view is still shown on a route of the outermost type.
    shown: ShownFn,
    when: Rc<dyn Fn() -> bool>,
    on_leave: Rc<dyn Fn(LeaveAttempt)>,
}

#[derive(Default)]
struct Inner {
    guards: RefCell<Vec<LeaveGuard>>,
    next_id: Cell<u64>,
    /// Set while a held up navigation proceeds.
    open: Cell<bool>,
}

/// The leave guards of one router.
#[derive(Clone, Default)]
pub(crate) struct LeaveGuards(Rc<Inner>);

impl LeaveGuards {
    /// Whether going from `from` to `to` may happen now. Otherwise the innermost guard that holds
    /// it up has been told, with `again` to repeat it.
    pub(crate) fn may_leave<R: Routable>(
        &self,
        from: &RouteEntry<R>,
        to: &R,
        again: impl Fn() + 'static,
    ) -> bool {
        if self.0.open.get() || self.0.guards.borrow().is_empty() {
            return true;
        }
        let shared = from.views.shared_with(&from.views.then(to, u64::MAX));
        let asked = self
            .0
            .guards
            .borrow()
            .iter()
            .rev()
            .filter(|g| match g.view {
                // A view in the background is not left: it was left before and is kept.
                Some(view) => from.views.iter().position(|&v| v == view).is_some_and(|level| shared <= level || !(g.shown)(to)),
                None => shared < from.views.len() || !(g.shown)(to),
            })
            .map(|g| (Rc::clone(&g.when), Rc::clone(&g.on_leave)))
            .collect::<Vec<_>>();
        let Some((_, on_leave)) = asked.into_iter().find(|(when, _)| untrack(|| when())) else {
            return true;
        };
        let this = self.clone();
        on_leave(LeaveAttempt {
            proceed: Rc::new(move || {
                this.0.open.set(true);
                again();
            }),
        });
        false
    }

    /// The navigation that was let through is done.
    pub(crate) fn close(&self) {
        self.0.open.set(false);
    }
}

/// Holds up navigation away from this view while `when` returns `true`, for example while it has
/// unsaved text, and calls `on_leave` instead. [`LeaveAttempt::proceed`] continues the navigation.
///
/// The guard ends with the view. Changing the state of the view (its query parameters) does not
/// leave it; for a part shown only in some state, see [`use_leave_guard_while`]. In a browser,
/// closing or reloading the window asks as well, in the browser's words.
///
/// ```rust
/// use nativeview_reactive::{LocalSignal, Signal};
/// use nativeview_router::{use_leave_guard, LeaveAttempt};
///
/// fn editor(text: Signal<bool>, question: LocalSignal<Option<LeaveAttempt>>) {
///     use_leave_guard(move || text.get(), move |attempt| question.set(Some(attempt)));
/// }
/// ```
pub fn use_leave_guard(when: impl Fn() -> bool + 'static, on_leave: impl Fn(LeaveAttempt) + 'static) {
    guard_view(Rc::new(|_| true), when, on_leave);
}

/// [`use_leave_guard`] for a part of a view that is shown only while the route satisfies `shown`,
/// such as the panel of a tab: other tabs leave it, too.
///
/// ```rust
/// use nativeview_reactive::Signal;
/// use nativeview_router::{define_routes, use_leave_guard_while};
///
/// define_routes! {
///     pub enum AppRoute {
///         #[route("/document")]
///         Document { #[query(default)] notes: bool },
///     }
/// }
///
/// fn notes_panel(unsaved: Signal<bool>) {
///     use_leave_guard_while(
///         |route: &AppRoute| matches!(route, AppRoute::Document { notes: true }),
///         move || unsaved.get(),
///         |_attempt| { /* ask */ },
///     );
/// }
/// ```
pub fn use_leave_guard_while<R: Routable>(
    shown: impl Fn(&R) -> bool + 'static,
    when: impl Fn() -> bool + 'static,
    on_leave: impl Fn(LeaveAttempt) + 'static,
) {
    let ops = use_route_scope::<R>().ops();
    guard_view(Rc::new(move |to| ops.part_of(to).is_some_and(|route| shown(&route))), when, on_leave);
}

fn guard_view(
    shown: ShownFn,
    when: impl Fn() -> bool + 'static,
    on_leave: impl Fn(LeaveAttempt) + 'static,
) {
    let guards = try_use_context::<LeaveGuards>()
        .expect("use_leave_guard called outside a RouterProvider or Tabs scope");
    let when: Rc<dyn Fn() -> bool> = Rc::new(when);
    let id = guards.0.next_id.replace(guards.0.next_id.get() + 1);
    guards.0.guards.borrow_mut().push(LeaveGuard {
        id,
        view: try_use_context::<CurrentView>().map(|v| v.0),
        shown,
        when: Rc::clone(&when),
        on_leave: Rc::new(on_leave),
    });
    on_cleanup(move || guards.0.guards.borrow_mut().retain(|g| g.id != id));

    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    {
        // Only while there is something to lose: the listener keeps the page out of the browser's
        // back/forward cache.
        let question = Rc::new(RefCell::new(None));
        let on_end = Rc::clone(&question);
        on_cleanup(move || {
            on_end.take();
        });
        nativeview_reactive::create_effect(move || {
            question.replace(when().then(crate::web::CloseQuestion::new));
        });
    }
}
