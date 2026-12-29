//! Scoped screen lifecycle hooks: [`use_is_focused`], [`use_focus_effect`],
//! [`on_transition_start`], and [`on_transition_end`].
//!
//! Focus state and cleanup callbacks live in the slot's unsuspended wrapper scope so blur cleanups
//! run synchronously even when `RetentionPolicy::KeepStack` or `KeepTabs` immediately suspends the
//! route's reactive scope, and re-entrant navigations inside callbacks never trigger borrow panics.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{on_cleanup, try_use_context, ReadSignal, ScopeId, Signal};

use crate::stack::NavDirection;

/// Whether a screen transition event represents entering or exiting the active foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransitionKind {
    /// This screen is entering the active foreground.
    Enter,
    /// This screen is exiting the active foreground.
    Exit,
}

/// Lifecycle payload delivered to [`on_transition_start`] and [`on_transition_end`] hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionEvent {
    /// Enter or exit phase for the listening screen.
    pub kind: TransitionKind,
    /// Authoritative navigation direction (`Forward`, `Backward`, or `Replace`).
    pub direction: NavDirection,
    /// `true` on [`on_transition_end`] when the transition was interrupted or reversed mid-flight.
    pub interrupted: bool,
}

type FocusEffectRunner = Rc<RefCell<dyn FnMut() -> Box<dyn FnOnce()>>>;
type CleanupBox = Box<dyn FnOnce()>;
type FocusEffectSnapshot = (Rc<Cell<bool>>, FocusEffectRunner, Rc<RefCell<Option<CleanupBox>>>);
type TransitionCb = Rc<RefCell<dyn FnMut(TransitionEvent)>>;

struct FocusEffectEntry {
    id: u64,
    alive: Rc<Cell<bool>>,
    runner: FocusEffectRunner,
    cleanup: Rc<RefCell<Option<CleanupBox>>>,
}

#[derive(Default)]
struct LifecycleInner {
    next_id: Cell<u64>,
    focus_effects: RefCell<Vec<FocusEffectEntry>>,
    transition_starts: RefCell<Vec<(u64, TransitionCb)>>,
    transition_ends: RefCell<Vec<(u64, TransitionCb)>>,
}

impl LifecycleInner {
    fn next_id(&self) -> u64 {
        let next = self.next_id.get().wrapping_add(1).max(1);
        self.next_id.set(next);
        next
    }
}

/// Per-screen (or router-shell) focus and transition lifecycle controller provided in context.
#[derive(Clone)]
pub(crate) struct ScreenLifecycleHandle {
    focused: Signal<bool>,
    inner: Rc<LifecycleInner>,
}

impl ScreenLifecycleHandle {
    /// Creates a lifecycle handle in `scope` (typically the unsuspended slot wrapper scope).
    pub(crate) fn new_in_scope(scope: ScopeId, initial_focused: bool) -> Self {
        Self {
            focused: Signal::new_in_scope(scope, initial_focused),
            inner: Rc::new(LifecycleInner::default()),
        }
    }

    /// Returns a read-only reactive focus signal (`true` iff frontmost & uncovered by modal).
    #[inline]
    pub(crate) fn read_focused(&self) -> ReadSignal<bool> {
        self.focused.read_only()
    }

    /// Reads current focus without tracking (returns `false` safely if scope was disposed).
    #[inline]
    pub(crate) fn is_focused_untracked(&self) -> bool {
        self.focused.try_peek().unwrap_or(false)
    }

    /// Updates focus state, running focus effects on `false -> true` and blur cleanups on
    /// `true -> false` safely without holding outer `RefCell` borrows across user callbacks.
    pub(crate) fn set_focused(&self, next: bool) {
        let Ok(prev) = self.focused.try_peek() else {
            return;
        };
        if prev == next {
            return;
        }
        let _ = self.focused.try_set(next);
        if next {
            self.run_focus_effects();
        } else {
            self.run_blur_cleanups();
        }
    }

    fn run_focus_effects(&self) {
        let snapshot: Vec<FocusEffectSnapshot> = self
            .inner
            .focus_effects
            .borrow()
            .iter()
            .map(|e| (Rc::clone(&e.alive), Rc::clone(&e.runner), Rc::clone(&e.cleanup)))
            .collect();
        for (alive, runner, cleanup_slot) in snapshot {
            if !self.is_focused_untracked() {
                break;
            }
            if !alive.get() || cleanup_slot.borrow().is_some() {
                continue;
            }
            let Ok(mut f) = runner.try_borrow_mut() else {
                continue;
            };
            let cleanup = (f)();
            drop(f);
            if alive.get() && self.is_focused_untracked() {
                *cleanup_slot.borrow_mut() = Some(cleanup);
            } else {
                // Screen blurred or child scope disposed during the focus effect: clean up now.
                cleanup();
            }
        }
    }

    fn run_blur_cleanups(&self) {
        let cleanups: Vec<CleanupBox> = self
            .inner
            .focus_effects
            .borrow()
            .iter()
            .filter_map(|e| e.cleanup.borrow_mut().take())
            .collect();
        for cleanup in cleanups {
            cleanup();
        }
    }

    /// Invokes every registered [`on_transition_start`] callback for this screen.
    pub(crate) fn emit_transition_start(&self, event: TransitionEvent) {
        let listeners: Vec<TransitionCb> = self
            .inner
            .transition_starts
            .borrow()
            .iter()
            .map(|(_, cb)| Rc::clone(cb))
            .collect();
        for cb in listeners {
            if let Ok(mut f) = cb.try_borrow_mut() {
                (f)(event);
            }
        }
    }

    /// Invokes every registered [`on_transition_end`] callback for this screen.
    pub(crate) fn emit_transition_end(&self, event: TransitionEvent) {
        let listeners: Vec<TransitionCb> = self
            .inner
            .transition_ends
            .borrow()
            .iter()
            .map(|(_, cb)| Rc::clone(cb))
            .collect();
        for cb in listeners {
            if let Ok(mut f) = cb.try_borrow_mut() {
                (f)(event);
            }
        }
    }

    /// Runs any remaining focus-effect cleanups when the owning slot is disposed.
    pub(crate) fn dispose(&self) {
        self.run_blur_cleanups();
        self.inner.focus_effects.borrow_mut().clear();
        self.inner.transition_starts.borrow_mut().clear();
        self.inner.transition_ends.borrow_mut().clear();
    }

    fn register_focus_effect<C>(&self, mut effect: impl FnMut() -> C + 'static)
    where
        C: FnOnce() + 'static,
    {
        let id = self.inner.next_id();
        let alive = Rc::new(Cell::new(true));
        let runner: FocusEffectRunner = Rc::new(RefCell::new(move || {
            let cleanup = effect();
            Box::new(cleanup) as CleanupBox
        }));
        let cleanup_slot: Rc<RefCell<Option<CleanupBox>>> = Rc::new(RefCell::new(None));
        self.inner.focus_effects.borrow_mut().push(FocusEffectEntry {
            id,
            alive: Rc::clone(&alive),
            runner: Rc::clone(&runner),
            cleanup: Rc::clone(&cleanup_slot),
        });

        if self.is_focused_untracked()
            && alive.get()
            && let Ok(mut f) = runner.try_borrow_mut()
        {
            let cleanup = (f)();
            drop(f);
            if alive.get() && self.is_focused_untracked() {
                *cleanup_slot.borrow_mut() = Some(cleanup);
            } else {
                cleanup();
            }
        }

        let inner = Rc::clone(&self.inner);
        on_cleanup(move || {
            alive.set(false);
            if let Some(cleanup) = cleanup_slot.borrow_mut().take() {
                cleanup();
            }
            inner.focus_effects.borrow_mut().retain(|e| e.id != id);
        });
    }

    fn register_transition_start(&self, cb: impl FnMut(TransitionEvent) + 'static) {
        let id = self.inner.next_id();
        let boxed: TransitionCb = Rc::new(RefCell::new(cb));
        self.inner.transition_starts.borrow_mut().push((id, boxed));
        let inner = Rc::clone(&self.inner);
        on_cleanup(move || {
            inner.transition_starts.borrow_mut().retain(|(other, _)| *other != id);
        });
    }

    fn register_transition_end(&self, cb: impl FnMut(TransitionEvent) + 'static) {
        let id = self.inner.next_id();
        let boxed: TransitionCb = Rc::new(RefCell::new(cb));
        self.inner.transition_ends.borrow_mut().push((id, boxed));
        let inner = Rc::clone(&self.inner);
        on_cleanup(move || {
            inner.transition_ends.borrow_mut().retain(|(other, _)| *other != id);
        });
    }
}

/// Returns a reactive [`ReadSignal<bool>`] that is `true` iff the enclosing screen is the active
/// frontmost screen in its navigator stack/tab and is not covered by a modal overlay.
///
/// Falls back safely to a static `false` signal if called outside a router scope; use
/// [`try_use_is_focused`] for a fallible lookup.
pub fn use_is_focused() -> ReadSignal<bool> {
    try_use_is_focused().unwrap_or_else(|| Signal::new(false).read_only())
}

/// Fallible variant of [`use_is_focused`].
pub fn try_use_is_focused() -> Option<ReadSignal<bool>> {
    try_use_context::<ScreenLifecycleHandle>().map(|h| h.read_focused())
}

/// Runs `effect` whenever the enclosing screen gains focus and invokes the returned cleanup
/// closure whenever the screen blurs (pushed over, tab switched away, covered by modal) or
/// unmounts.
///
/// Safe under `KeepStack` / `KeepTabs` scope suspension, rapid focus/blur toggles, and disposed
/// scopes. No-op when called outside a router scope.
pub fn use_focus_effect<C>(effect: impl FnMut() -> C + 'static)
where
    C: FnOnce() + 'static,
{
    if let Some(handle) = try_use_context::<ScreenLifecycleHandle>() {
        handle.register_focus_effect(effect);
    }
}

/// Registers a scoped callback invoked when an enter or exit route transition begins for the
/// enclosing screen (or router shell). Automatically cleaned up when the calling scope disposes.
pub fn on_transition_start(cb: impl FnMut(TransitionEvent) + 'static) {
    if let Some(handle) = try_use_context::<ScreenLifecycleHandle>() {
        handle.register_transition_start(cb);
    }
}

/// Registers a scoped callback invoked when an enter or exit route transition completes (including
/// reduced-motion immediate completion and mid-flight interruptions with `interrupted: true`).
/// Automatically cleaned up when the calling scope disposes.
pub fn on_transition_end(cb: impl FnMut(TransitionEvent) + 'static) {
    if let Some(handle) = try_use_context::<ScreenLifecycleHandle>() {
        handle.register_transition_end(cb);
    }
}
