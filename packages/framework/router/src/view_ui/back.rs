//! System Back bridge (Android Predictive Back `SceneFact::BackHandler`) and interactive
//! edge-swipe back outlet wrapper for [`super::RouterProvider`] and [`super::Tabs`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, CLOSE_KEY_GO_BACK};
use nativeview_app::use_direct_host;
use nativeview_reactive::{batch, try_use_context, LocalSignal, Memo, ScopeId, Signal};
use nativeview_store::{NodeStore, NvTable};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Overflow, Overlay, OverlayFlags, OverlayLayer};
use nativeview_view::{AnyView, ChildTarget, MountCx, Node, Show, View};

use crate::gesture::{
    DragAxis, EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipeVisual, InteractiveBackGesture,
    PresentationDrag,
};
use crate::route::{Routable, RoutePresentation};
use crate::stack::{NavDirection, NavigationError};

use super::closing::quit;
use super::contact::{Contact, Recognizer};
use super::retention::SPLIT_BREAKPOINT_PX;
use super::Navigator;

/// Default fallback viewport width (dp) used when an edge-swipe starts before the first
/// `LayoutEvent::Layout` notification has been delivered.
const FALLBACK_VIEWPORT_WIDTH_DP: f32 = 390.0;

type ViewportBounds = Rc<Cell<(f32, f32, f32, f32)>>;

/// Copyable reactive handle exposing live interactive back-gesture progress (`0.0..=1.0`) and
/// visual preview transforms to descendants of [`super::RouterProvider`] / [`super::Tabs`].
#[derive(Clone, Copy)]
pub struct BackGestureState {
    pub(super) action: LocalSignal<crate::NavigationAction>,
    pub(super) direction: LocalSignal<NavDirection>,
    pub(super) config: LocalSignal<EdgeSwipeConfig>,
    pub(super) release: LocalSignal<(f32, f32)>,
    pub(super) measured: LocalSignal<f32>,
    pub(super) measured_height: LocalSignal<f32>,
    pub(super) presentation: LocalSignal<RoutePresentation>,
    pub(super) edge_swipe_enabled: bool,
    inflight_progress: LocalSignal<Rc<Cell<f32>>>,
    active: Signal<bool>,
    progress: Signal<f32>,
    visual: LocalSignal<EdgeSwipeVisual>,
    machine: LocalSignal<Rc<RefCell<InteractiveBackGesture>>>,
    pres_drag: LocalSignal<Rc<RefCell<PresentationDrag>>>,
    viewport_bounds: LocalSignal<ViewportBounds>,
    external: LocalSignal<Rc<Cell<bool>>>,
    parent_external: Option<LocalSignal<BackGestureState>>,
}

impl BackGestureState {
    pub(crate) fn new_in_scope(
        scope: ScopeId,
        config: EdgeSwipeConfig,
        action: LocalSignal<crate::NavigationAction>,
        direction: LocalSignal<NavDirection>,
        edge_swipe_enabled: bool,
    ) -> Self {
        Self {
            action,
            direction,
            config: LocalSignal::new_in_scope(scope, config),
            release: LocalSignal::new_in_scope(scope, (0.0, 0.0)),
            measured: LocalSignal::new_in_scope(scope, 0.0),
            measured_height: LocalSignal::new_in_scope(scope, 0.0),
            presentation: LocalSignal::new_in_scope(scope, RoutePresentation::Push),
            edge_swipe_enabled,
            inflight_progress: LocalSignal::new_in_scope(scope, Rc::new(Cell::new(0.0))),
            active: Signal::new_in_scope(scope, false),
            progress: Signal::new_in_scope(scope, 0.0),
            visual: LocalSignal::new_in_scope(scope, EdgeSwipeVisual::default()),
            machine: LocalSignal::new_in_scope(
                scope,
                Rc::new(RefCell::new(InteractiveBackGesture::new(config))),
            ),
            pres_drag: LocalSignal::new_in_scope(
                scope,
                Rc::new(RefCell::new(PresentationDrag::default())),
            ),
            viewport_bounds: LocalSignal::new_in_scope(
                scope,
                Rc::new(Cell::new((0.0, 0.0, FALLBACK_VIEWPORT_WIDTH_DP, 0.0))),
            ),
            external: LocalSignal::new_in_scope(scope, Rc::new(Cell::new(false))),
            parent_external: None,
        }
    }

    #[inline]
    pub(crate) fn set_inflight_progress(&self, progress: f32) {
        let clamped = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let _ = self.inflight_progress.try_with_untracked(|c| c.set(clamped));
    }

    #[inline]
    pub(crate) fn inflight_progress(&self) -> f32 {
        self.inflight_progress
            .try_with_untracked(|c| c.get())
            .unwrap_or(0.0)
    }

    pub(crate) fn with_parent_external(mut self, scope: ScopeId, parent: BackGestureState) -> Self {
        self.parent_external = Some(LocalSignal::new_in_scope(scope, parent));
        self
    }

    #[inline]
    pub(crate) fn is_external(&self) -> bool {
        self.external.with_untracked(|e| e.get())
    }

    #[inline]
    pub(crate) fn is_pointer_dragging(&self) -> bool {
        self.active.peek() && !self.is_external()
    }

    /// Returns `true` while an edge-swipe or external predictive-back gesture is actively dragging.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    /// Returns the clamped normalized back-gesture progress (`0.0..=1.0`).
    #[inline]
    pub fn progress(&self) -> f32 {
        self.progress.get()
    }

    /// Returns the latest computed [`EdgeSwipeVisual`] transforms and scrim alpha.
    #[inline]
    pub fn visual(&self) -> EdgeSwipeVisual {
        self.visual.get()
    }

    /// Flat reactive active flag signal.
    #[inline]
    pub fn active_signal(&self) -> Signal<bool> {
        self.active
    }

    /// Flat reactive progress signal (`0.0..=1.0`).
    #[inline]
    pub fn progress_signal(&self) -> Signal<f32> {
        self.progress
    }

    /// Updates the measured outlet width used to normalize horizontal swipe progress.
    #[inline]
    pub fn set_viewport_width(&self, width: f32) {
        if width.is_finite() && width > 0.0 {
            self.measured.set_if_changed(width);
            self.viewport_bounds.with_untracked(|b| {
                let (ox, oy, _, h) = b.get();
                b.set((ox, oy, width, h));
            });
        }
    }

    /// Updates the measured outlet horizontal bounds (`origin_x`, `width`) from layout events.
    #[inline]
    pub fn set_viewport_bounds(&self, origin_x: f32, width: f32) {
        if origin_x.is_finite() && width.is_finite() && width > 0.0 {
            self.measured.set_if_changed(width);
            self.viewport_bounds.with_untracked(|b| {
                let (_, oy, _, h) = b.get();
                b.set((origin_x, oy, width, h));
            });
        }
    }

    /// Updates the measured outlet height used for vertical [`crate::RoutePresentation::Sheet`]
    /// transitions.
    #[inline]
    pub fn set_viewport_height(&self, height: f32) {
        if height.is_finite() && height > 0.0 {
            self.measured_height.set_if_changed(height);
            self.viewport_bounds.with_untracked(|b| {
                let (ox, oy, w, _) = b.get();
                b.set((ox, oy, w, height));
            });
        }
    }

    #[inline]
    pub(crate) fn set_viewport_rect(&self, x: f32, y: f32, width: f32, height: f32) {
        if x.is_finite() && y.is_finite() && width.is_finite() && width > 0.0 {
            self.measured.set_if_changed(width);
            let h = if height.is_finite() && height > 0.0 {
                self.measured_height.set_if_changed(height);
                height
            } else {
                self.viewport_bounds.with_untracked(|b| b.get().3)
            };
            self.viewport_bounds.with_untracked(|b| b.set((x, y, width, h)));
        }
    }

    #[inline]
    pub(crate) fn viewport_rect(&self) -> (f32, f32, f32, f32) {
        self.viewport_bounds.with_untracked(|b| b.get())
    }

    #[inline]
    pub(crate) fn set_presentation(&self, pres: RoutePresentation) {
        self.presentation.set_if_changed(pres);
    }

    /// Updates the [`EdgeSwipeConfig`] (e.g. RTL or reduced-motion changes).
    #[inline]
    pub fn set_config(&self, config: EdgeSwipeConfig) {
        if self.config.peek() != config {
            self.cancel();
            self.machine.with_untracked(|m| m.borrow_mut().set_config(config));
            self.config.set(config);
        }
    }

    /// Applies an external predictive-back progress update (`0.0..=1.0`, e.g. from Android 14+
    /// `OnBackAnimationCallback.onBackProgressed`) and syncs reactive visual signals.
    pub fn apply_external_progress(&self, progress: f32, can_pop: bool) -> EdgeSwipeOutcome {
        let (_, _, width, _) = self.viewport_rect();
        let outcome = self.machine.with_untracked(|m| {
            m.borrow_mut()
                .set_external_progress(progress, width, can_pop)
        });
        let is_ext = matches!(outcome, EdgeSwipeOutcome::Updated(_));
        self.external.with_untracked(|e| e.set(is_ext));
        self.sync_outcome(outcome);
        outcome
    }

    /// Cancels any active interactive or external back gesture, snapping visual state to idle.
    pub fn cancel(&self) {
        let was_ext = self.external.with_untracked(|e| e.replace(false));
        self.machine.with_untracked(|m| m.borrow_mut().reset());
        self.pres_drag.with_untracked(|d| d.borrow_mut().reset());
        self.clear_visuals();
        if was_ext
            && let Some(parent_sig) = self.parent_external
            && let Ok(parent) = parent_sig.try_with_untracked(|&p| p)
            && parent.is_external()
        {
            parent.cancel();
        }
    }

    fn sync_outcome(&self, outcome: EdgeSwipeOutcome) {
        match outcome {
            EdgeSwipeOutcome::Updated(vis) => {
                let speed = self.pres_drag.with_untracked(|d| {
                    let g = d.borrow();
                    if g.dragging {
                        g.velocity_dp_s
                    } else {
                        self.machine.with_untracked(|m| m.borrow().velocity_dp_s())
                    }
                });
                self.release.set((vis.progress, speed));
                batch(|| {
                    self.active.set(true);
                    self.progress.set(vis.progress);
                    self.visual.set(vis);
                });
            }
            EdgeSwipeOutcome::Committed | EdgeSwipeOutcome::Cancelled => {
                self.clear_visuals();
            }
            EdgeSwipeOutcome::Ignored | EdgeSwipeOutcome::Pending => {}
        }
    }

    fn clear_visuals(&self) {
        batch(|| {
            self.active.set(false);
            self.progress.set(0.0);
            self.visual.set(EdgeSwipeVisual::default());
        });
    }
}

impl Recognizer for BackGestureState {
    fn dragging(&self) -> Option<bool> {
        // The host's predictive back follows no contact of ours.
        if self.is_external() {
            return None;
        }
        self.pres_drag
            .with_untracked(|d| d.borrow().contact_drags())
            .or_else(|| self.machine.with_untracked(|m| m.borrow().contact_drags()))
    }

    fn cancel_contact(&self) {
        self.cancel();
    }
}

/// Returns the [`BackGestureState`] provided by the enclosing [`super::RouterProvider`] or
/// [`super::Tabs`].
pub fn use_back_gesture_state() -> BackGestureState {
    try_use_back_gesture_state()
        .expect("use_back_gesture_state called outside a RouterProvider or Tabs scope")
}

/// Fallible variant of [`use_back_gesture_state`].
pub fn try_use_back_gesture_state() -> Option<BackGestureState> {
    try_use_context::<BackGestureState>()
}

/// Returns `true` when any live, connected top-layer [`Overlay`] currently owns close requests
/// (`Escape` / `GoBack`), so the router yields Back to static `#0 CloseRequestAction` first.
pub(super) fn store_has_close_owning_overlay(store: &NodeStore) -> bool {
    let Some(storage) = store.table_storage(Overlay::slot()) else {
        return false;
    };
    storage.owners.iter().any(|&id| {
        if !store.is_live(id) || !store.is_connected(id) {
            return false;
        }
        store.try_row::<Overlay>(id).is_some_and(|ov| {
            let flags = ov.options();
            flags.contains(OverlayFlags::OPEN)
                && (flags.contains(OverlayFlags::CLOSE_ON_ESCAPE)
                    || ov.layer() == OverlayLayer::Modal)
        })
    })
}

/// Conditionally mounts a zero-layout `global_key_target` `KeyDown` listener ONLY while
/// `nav.can_pop_sync()` is `true` or unsaved work on screen has to be asked about.
///
/// When mounted, `SurfaceRuntime` publishes `SceneFact::BackHandler = 1`, registering Android
/// `OnBackInvokedCallback` / Compose `BackHandler`. As soon as the router returns to stack root
/// (or a synchronous guard blocks popping), [`Show`] unmounts this node so `SceneFact::BackHandler`
/// drops to `0` on the same commit and Android 13+/14+ Predictive Back-to-Home animates natively.
pub(crate) struct SystemBackBridge<R: Routable> {
    nav: Navigator<R>,
    gesture: BackGestureState,
    can_pop: Memo<bool>,
}

impl<R: Routable> SystemBackBridge<R> {
    pub(crate) fn new(scope: ScopeId, nav: Navigator<R>, gesture: BackGestureState) -> Self {
        let can_pop = Memo::new_in_scope(scope, move || {
            let _ = nav.rev.get();
            let unsaved = nav.has_unsaved();
            nav.can_pop_sync() || unsaved
        });
        Self {
            nav,
            gesture,
            can_pop,
        }
    }
}

impl<R: Routable> View for SystemBackBridge<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let nav = self.nav;
        let gesture = self.gesture;
        let host = use_direct_host();
        let layers = super::navigation::BackLayers::for_surface(cx);
        Show::new(self.can_pop, move || {
            let layers = layers.clone();
            let host = host.clone();
            Node::new()
                .style(TypedStyle::new().display(Display::None))
                .global_key_target(true)
                .on_key(InteractionEvent::KeyDown, move |ev_cx| {
                    let ev = ev_cx.event();
                    if ev.key() != CLOSE_KEY_GO_BACK
                        || ev.repeat()
                        || ev.is_composing()
                        || ev.meta()
                        || ev.ctrl()
                        || ev.alt()
                        || ev.shift()
                    {
                        return;
                    }
                    if !nav.rev.is_alive() || store_has_close_owning_overlay(ev_cx.store())
                        || layers.precedes_stack(nav.rev)
                    {
                        return;
                    }
                    gesture.cancel();
                    let handled = match nav.pop_or_dismiss() {
                        // The question is the answer to the key: a host that hears "not handled"
                        // ends the app.
                        Ok(_) | Err(NavigationError::Held) => true,
                        Err(NavigationError::CannotPopRoot) if nav.has_unsaved() => {
                            let host = host.clone();
                            nav.end_app(move || quit(&host));
                            true
                        }
                        Err(_) => false,
                    };
                    if handled {
                        ev_cx.prevent_default();
                        ev_cx.stop_propagation();
                    }
                })
        })
        .mount(cx, target);
    }
}

/// Wraps the retained outlet slots in an edge-swipe-aware container that tracks viewport layout
/// bounds and pointer gestures, allowing [`super::retention::RetainedOutlet`] to reveal the
/// already-mounted `Suspended` previous screen underneath without double-mounting (or rehydrate
/// from the `StateSlab` snapshot LRU if evicted).
pub(crate) fn wrap_edge_swipe_container<R: Routable>(
    nav: Navigator<R>,
    gesture: BackGestureState,
    slots: AnyView,
) -> AnyView {
    wrap_edge_swipe_container_with(
        move || !nav.has_modal() && nav.can_pop_sync(),
        move || {
            let _ = nav.pop();
        },
        None,
        gesture,
        slots,
    )
}

/// Shared edge-swipe container backing both outermost [`super::Outlet`] and [`super::NestedOutlet`].
///
/// When `outer_gesture` is present and this nested container claims a drag (`Updated`), it cancels
/// any pending state on `outer_gesture` and stops propagation so the outer frame stays stationary.
/// When `can_pop()` returns `false` (e.g. at the root of a nested outlet), events are ignored and
/// bubble cleanly to the enclosing router's edge-swipe container.
pub(crate) fn wrap_edge_swipe_container_with(
    can_pop: impl Fn() -> bool + 'static,
    on_commit: impl Fn() + 'static,
    outer_gesture: Option<BackGestureState>,
    gesture: BackGestureState,
    slots: AnyView,
) -> AnyView {
    let contact = Contact::new(gesture);
    let (press, moved, lifted) = (contact.clone(), contact.clone(), contact.clone());
    let container = Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .overflow(Overflow::Hidden)
                .width_pct(100.0)
                .height_pct(100.0),
        )
        .on_layout(move |ev_cx| {
            let ev = ev_cx.event();
            gesture.set_viewport_rect(ev.x(), ev.y(), ev.width(), ev.height());
        })
        .on_pointer(InteractionEvent::PointerDown, move |ev_cx| {
            if !press.accepts(ev_cx) {
                return;
            }
            let ev = *ev_cx.event();
            let (origin_x, origin_y, width, height) = gesture.viewport_rect();
            let pres = gesture.presentation.peek();
            if pres == RoutePresentation::Split && width >= SPLIT_BREAKPOINT_PX {
                return;
            }
            let allowed = can_pop();
            let outcome = match pres {
                RoutePresentation::Sheet => {
                    let span = if height > 0.0 { height } else { width };
                    gesture.pres_drag.with_untracked(|d| {
                        d.borrow_mut().down(
                            DragAxis::SheetDown,
                            ev.pointer_id(),
                            ev.x() - origin_x,
                            ev.y() - origin_y,
                            span,
                            ev.timestamp().0,
                            allowed,
                        )
                    })
                }
                RoutePresentation::Drawer => {
                    let rtl = gesture.config.peek().rtl;
                    gesture.pres_drag.with_untracked(|d| {
                        d.borrow_mut().down(
                            DragAxis::DrawerLeading { rtl },
                            ev.pointer_id(),
                            ev.x() - origin_x,
                            ev.y() - origin_y,
                            width,
                            ev.timestamp().0,
                            allowed,
                        )
                    })
                }
                RoutePresentation::Push | RoutePresentation::Split => {
                    gesture.pres_drag.with_untracked(|d| d.borrow_mut().reset());
                    let inflight = gesture.inflight_progress();
                    gesture.machine.with_untracked(|m| {
                        m.borrow_mut().pointer_down_at_progress(
                            ev.pointer_id(),
                            ev.x() - origin_x,
                            ev.y() - origin_y,
                            width,
                            ev.timestamp().0,
                            allowed,
                            inflight,
                        )
                    })
                }
            };
            if !matches!(outcome, EdgeSwipeOutcome::Ignored) {
                press.follow(ev_cx);
                // Yield unclaimed sequences to a surrounding tab pager or drawer.
                ev_cx.stop_propagation();
                gesture.external.with_untracked(|e| e.set(false));
            }
            gesture.sync_outcome(outcome);
        })
        .on_pointer(InteractionEvent::PointerMove, move |ev_cx| {
            if !moved.owns(ev_cx) {
                return;
            }
            if moved.is_lost(ev_cx) {
                moved.give_up(ev_cx);
                return;
            }
            let ev = *ev_cx.event();
            let (origin_x, origin_y, _, _) = gesture.viewport_rect();
            let (was_dragging, outcome) = gesture.pres_drag.with_untracked(|d| {
                let mut pd = d.borrow_mut();
                if pd.is_armed() {
                    let before = pd.dragging;
                    let cfg = gesture.config.peek();
                    let out = pd.move_ptr(cfg, ev.pointer_id(), ev.x() - origin_x, ev.y() - origin_y, ev.timestamp().0);
                    (before, out)
                } else {
                    drop(pd);
                    gesture.machine.with_untracked(|m| {
                        let mut g = m.borrow_mut();
                        let before = g.is_dragging();
                        let out = g.pointer_move(ev.pointer_id(), ev.x() - origin_x, ev.y() - origin_y, ev.timestamp().0);
                        (before, out)
                    })
                }
            });
            if !was_dragging && matches!(outcome, EdgeSwipeOutcome::Updated(_)) {
                ev_cx.set_pointer_capture(ev_cx.current_target());
                if let Some(outer) = outer_gesture {
                    outer.cancel();
                }
            }
            if matches!(outcome, EdgeSwipeOutcome::Updated(_)) {
                ev_cx.stop_propagation();
            }
            gesture.sync_outcome(outcome);
        })
        .on_pointer(InteractionEvent::PointerUp, move |ev_cx| {
            let ev = *ev_cx.event();
            if ev.pointer_button() != 0 || !lifted.owns(ev_cx) {
                return;
            }
            if lifted.is_lost(ev_cx) {
                lifted.give_up(ev_cx);
                return;
            }
            let (origin_x, origin_y, _, _) = gesture.viewport_rect();
            let outcome = gesture.pres_drag.with_untracked(|d| {
                let mut pd = d.borrow_mut();
                if pd.is_armed() {
                    let cfg = gesture.config.peek();
                    let out = pd.up(cfg, ev.pointer_id(), ev.x() - origin_x, ev.y() - origin_y, ev.timestamp().0);
                    if matches!(out, EdgeSwipeOutcome::Committed | EdgeSwipeOutcome::Cancelled) {
                        gesture.release.set(pd.release);
                    }
                    out
                } else {
                    drop(pd);
                    gesture.machine.with_untracked(|m| {
                        let mut machine = m.borrow_mut();
                        let out = machine.pointer_up(ev.pointer_id(), ev.x() - origin_x, ev.y() - origin_y, ev.timestamp().0);
                        if matches!(out, EdgeSwipeOutcome::Committed | EdgeSwipeOutcome::Cancelled) {
                            gesture.release.set(machine.release);
                        }
                        out
                    })
                }
            });
            if matches!(
                outcome,
                EdgeSwipeOutcome::Committed | EdgeSwipeOutcome::Cancelled
            ) {
                ev_cx.release_pointer_capture(ev_cx.current_target());
                ev_cx.stop_propagation();
            }
            gesture.sync_outcome(outcome);
            if matches!(outcome, EdgeSwipeOutcome::Committed) {
                on_commit();
            }
        })
        .child(slots);

    AnyView::new(contact.watch(container))
}
