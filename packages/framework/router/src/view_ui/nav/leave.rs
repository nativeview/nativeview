//! [`use_leave_guard`]: asking before a view with unsaved work is left.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{on_cleanup, try_use_context, untrack, LocalSignal, ScopeId, Signal};

use crate::route::Routable;
use crate::stack::ViewId;

use super::scope::use_route_scope;

/// View a scope belongs to: the innermost outlet's live view signal (tracks preload promotion).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CurrentView(pub(crate) LocalSignal<ViewId>);

impl CurrentView {
    #[inline]
    pub(crate) fn peek(self) -> Option<ViewId> {
        self.0.try_with_untracked(|&v| v).ok()
    }
}

/// A navigation held up by [`use_leave_guard`].
///
/// The answer counts once, and only for this navigation: when the user has gone somewhere else, or
/// was asked about something else since, [`Self::proceed`] does nothing. To stay, drop it.
#[derive(Clone)]
pub struct LeaveAttempt {
    question: u64,
    guards: LeaveGuards,
    agree: Rc<dyn Fn() -> bool>,
}

impl LeaveAttempt {
    /// Leaves after all, e.g. once the user chose to discard the changes. Other guards of what is
    /// left are asked next. Returns whether the question was still open and nothing else is.
    pub fn proceed(&self) -> bool {
        let guards = &self.guards.0;
        if guards.open.get() != self.question {
            return false;
        }
        guards.open.set(0);
        if guards.asking.get() == self.question {
            // Decided inside of `on_leave`: the navigation goes on from there.
            guards.agreed.set(true);
            return true;
        }
        (self.agree)()
    }
}

/// Whether something is shown on a route of the outermost type.
type ShownFn = Rc<dyn Fn(&dyn Any) -> bool>;

#[derive(Clone)]
struct LeaveGuard {
    id: u64,
    view: Option<CurrentView>,
    /// Whether the guarded part of the view is still shown on a route of the outermost type.
    shown: ShownFn,
    when: Rc<dyn Fn() -> bool>,
    on_leave: Rc<dyn Fn(LeaveAttempt)>,
}

struct Inner {
    guards: RefCell<Vec<LeaveGuard>>,
    /// Counts registered and ended guards, for whoever watches [`LeaveGuards::holding`].
    changes: Signal<u64>,
    /// Guards that agreed to the end of the app: it ends, or the next Back ends it.
    let_go: RefCell<Vec<u64>>,
    next_id: Cell<u64>,
    /// The question an answer counts for (`0` when there is none), and the view that asked it.
    open: Cell<u64>,
    asked_in: Cell<Option<ViewId>>,
    /// The question whose `on_leave` runs right now, and whether it was answered there.
    asking: Cell<u64>,
    agreed: Cell<bool>,
}

/// The leave guards of one router.
#[derive(Clone)]
pub(crate) struct LeaveGuards(Rc<Inner>);

/// What a navigation leaves.
pub(crate) struct Leaving<'a, R> {
    /// Views on screen that will be gone.
    pub(crate) left: &'a [ViewId],
    /// Views on screen that stay, for another route.
    pub(crate) stay: &'a [ViewId],
    /// The route of the history afterwards.
    pub(crate) to: &'a R,
}

impl LeaveGuards {
    pub(crate) fn new_in_scope(scope: ScopeId) -> Self {
        Self(Rc::new(Inner {
            guards: RefCell::default(),
            changes: Signal::new_in_scope(scope, 0),
            let_go: RefCell::default(),
            next_id: Cell::new(0),
            open: Cell::new(0),
            asked_in: Cell::new(None),
            asking: Cell::new(0),
            agreed: Cell::new(false),
        }))
    }

    fn changed(&self) {
        if let Ok(cur) = self.0.changes.try_peek() {
            let _ = self.0.changes.try_set(cur.wrapping_add(1));
        }
        self.0.let_go.borrow_mut().clear();
    }

    /// Whether a guard of one of the views `shown` would ask now. Tracks the reader.
    pub(crate) fn holding(&self, shown: &[ViewId]) -> bool {
        let _ = self.0.changes.get();
        let concerned: Vec<LeaveGuard> = self.0.guards.borrow().iter().filter(|g| {
            !self.0.let_go.borrow().contains(&g.id)
                && g.view.and_then(CurrentView::peek).is_none_or(|view| shown.contains(&view))
        }).cloned().collect();
        // Every one is read, so that a change of any of them is heard.
        concerned.iter().filter(|g| (g.when)()).count() > 0
    }

    /// The guards `agreed` do not hold up the end of the app any more, until anything changes.
    pub(crate) fn let_go(&self, agreed: Vec<u64>) {
        self.changed();
        *self.0.let_go.borrow_mut() = agreed;
    }

    fn next_id(&self) -> u64 {
        self.0.next_id.set(self.0.next_id.get() + 1);
        self.0.next_id.get()
    }

    /// Asks every guard of what is left, innermost first, that did not agree already. `false` as
    /// soon as one holds the navigation up; `again` then goes on with those that agreed.
    pub(crate) fn all_agree<R: Routable>(
        &self,
        leaving: &Leaving<'_, R>,
        agreed: &mut Vec<u64>,
        again: &Rc<dyn Fn(Vec<u64>) -> bool>,
    ) -> bool {
        let concerned: Vec<LeaveGuard> = self.0.guards.borrow().iter().rev().filter(|g| match g.view.and_then(CurrentView::peek) {
            Some(view) => leaving.left.contains(&view) || (leaving.stay.contains(&view) && !(g.shown)(leaving.to)),
            None => !leaving.left.is_empty() || !(g.shown)(leaving.to),
        }).cloned().collect();
        self.ask(concerned, agreed, again)
    }

    /// The panel owns its own guard scope. Every editor inside leaves together.
    pub(crate) fn agree_to_dismiss(
        &self,
        agreed: &mut Vec<u64>,
        again: &Rc<dyn Fn(Vec<u64>) -> bool>,
    ) -> bool {
        let concerned = self.0.guards.borrow().iter().rev().cloned().collect();
        self.ask(concerned, agreed, again)
    }

    pub(crate) fn invalidate(&self) {
        self.0.open.set(0);
    }

    fn ask(&self, concerned: Vec<LeaveGuard>, agreed: &mut Vec<u64>, again: &Rc<dyn Fn(Vec<u64>) -> bool>) -> bool {
        for guard in concerned {
            if agreed.contains(&guard.id) || !untrack(|| (guard.when)()) {
                continue;
            }
            let mut so_far = agreed.clone();
            so_far.push(guard.id);
            let (question, again) = (self.next_id(), Rc::clone(again));
            self.0.open.set(question);
            self.0.asked_in.set(guard.view.and_then(CurrentView::peek));
            let outer = self.0.asking.replace(question);
            self.0.agreed.set(false);
            let agree = Rc::new(move || again(so_far.clone()));
            (guard.on_leave)(LeaveAttempt { question, guards: self.clone(), agree });
            self.0.asking.set(outer);
            if !self.0.agreed.replace(false) {
                return false;
            }
            agreed.push(guard.id);
        }
        true
    }

    /// The views `left` are gone. An answer to a question one of them asked would lead the user away
    /// from wherever they are by now.
    pub(crate) fn has_left(&self, left: &[ViewId]) {
        if self.0.asked_in.get().is_none_or(|view| left.contains(&view)) {
            self.0.open.set(0);
        }
        self.0.let_go.borrow_mut().clear();
    }
}

/// Holds up navigation away from this view while `when` returns `true`, for example while it has
/// unsaved text, and calls `on_leave` instead. [`LeaveAttempt::proceed`] continues the navigation,
/// right there or later. With several guards on what is left, each one is asked.
///
/// The guard ends with the view. Changing the state of the view (its query parameters) does not
/// leave it; for a part shown only in some state, see [`use_leave_guard_while`]. In a browser,
/// closing or reloading the window asks as well, in the browser's words. On other hosts, system
/// Back at the first entry and closing the window ask like every navigation.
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
    let scope = use_route_scope::<R>();
    let shown = move |to: &dyn Any| scope.ops().and_then(|ops| ops.part_of(to)).is_some_and(|route| shown(&route));
    guard_view(Rc::new(shown), when, on_leave);
}

fn guard_view(
    shown: ShownFn,
    when: impl Fn() -> bool + 'static,
    on_leave: impl Fn(LeaveAttempt) + 'static,
) {
    let guards = try_use_context::<LeaveGuards>()
        .expect("use_leave_guard called outside a RouterProvider or Tabs scope");
    let id = guards.next_id();
    guards.0.guards.borrow_mut().push(LeaveGuard {
        id,
        view: try_use_context::<CurrentView>(),
        shown,
        when: Rc::new(when),
        on_leave: Rc::new(on_leave),
    });
    guards.changed();
    on_cleanup(move || {
        guards.0.guards.borrow_mut().retain(|g| g.id != id);
        guards.changed();
    });
}
