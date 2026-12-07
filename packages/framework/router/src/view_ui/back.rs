//! System Back bridge (Android Predictive Back `SceneFact::BackHandler`) and interactive
//! edge-swipe back outlet wrapper for [`super::RouterProvider`] and [`super::Tabs`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent, CLOSE_KEY_GO_BACK};
use nativeview_reactive::{batch, try_use_context, LocalSignal, Memo, ScopeId, Signal};
use nativeview_store::{NodeStore, NvTable};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Overflow, Overlay, OverlayFlags, OverlayLayer};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{AnyView, ChildTarget, Match, MountCx, Node, Show, View};

use crate::gesture::{EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipeVisual, InteractiveBackGesture};
use crate::route::Routable;

use super::{Navigator, RouteRenderer};

/// Default fallback viewport width (dp) used when an edge-swipe starts before the first
/// `LayoutEvent::Layout` notification has been delivered.
const FALLBACK_VIEWPORT_WIDTH_DP: f32 = 390.0;

/// Copyable reactive handle exposing live interactive back-gesture progress (`0.0..=1.0`) and
/// visual preview transforms to descendants of [`super::RouterProvider`] / [`super::Tabs`].
#[derive(Clone, Copy)]
pub struct BackGestureState {
    active: Signal<bool>,
    progress: Signal<f32>,
    visual: LocalSignal<EdgeSwipeVisual>,
    machine: LocalSignal<Rc<RefCell<InteractiveBackGesture>>>,
    viewport_bounds: LocalSignal<Rc<Cell<(f32, f32)>>>,
}

impl BackGestureState {
    pub(crate) fn new_in_scope(scope: ScopeId, config: EdgeSwipeConfig) -> Self {
        Self {
            active: Signal::new_in_scope(scope, false),
            progress: Signal::new_in_scope(scope, 0.0),
            visual: LocalSignal::new_in_scope(scope, EdgeSwipeVisual::default()),
            machine: LocalSignal::new_in_scope(
                scope,
                Rc::new(RefCell::new(InteractiveBackGesture::new(config))),
            ),
            viewport_bounds: LocalSignal::new_in_scope(
                scope,
                Rc::new(Cell::new((0.0, FALLBACK_VIEWPORT_WIDTH_DP))),
            ),
        }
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
            self.viewport_bounds.with_untracked(|b| {
                let (origin_x, _) = b.get();
                b.set((origin_x, width));
            });
        }
    }

    /// Updates the measured outlet horizontal bounds (`origin_x`, `width`) from layout events.
    #[inline]
    pub fn set_viewport_bounds(&self, origin_x: f32, width: f32) {
        if origin_x.is_finite() && width.is_finite() && width > 0.0 {
            self.viewport_bounds.with_untracked(|b| b.set((origin_x, width)));
        }
    }

    /// Updates the [`EdgeSwipeConfig`] (e.g. RTL or reduced-motion changes).
    #[inline]
    pub fn set_config(&self, config: EdgeSwipeConfig) {
        self.machine
            .with_untracked(|m| m.borrow_mut().set_config(config));
    }

    /// Applies an external predictive-back progress update (`0.0..=1.0`, e.g. from Android 14+
    /// `OnBackAnimationCallback.onBackProgressed`) and syncs reactive visual signals.
    pub fn apply_external_progress(&self, progress: f32, can_pop: bool) -> EdgeSwipeOutcome {
        let (_, width) = self.viewport_bounds.with_untracked(|b| b.get());
        let outcome = self.machine.with_untracked(|m| {
            m.borrow_mut()
                .set_external_progress(progress, width, can_pop)
        });
        self.sync_outcome(outcome);
        outcome
    }

    /// Cancels any active interactive or external back gesture, snapping visual state to idle.
    pub fn cancel(&self) {
        self.machine.with_untracked(|m| m.borrow_mut().reset());
        self.clear_visuals();
    }

    fn sync_outcome(&self, outcome: EdgeSwipeOutcome) {
        match outcome {
            EdgeSwipeOutcome::Updated(vis) => {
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
fn store_has_close_owning_overlay(store: &NodeStore) -> bool {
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
/// `nav.can_pop_sync()` is `true`.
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
            nav.can_pop_sync()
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
        Show::new(self.can_pop, move || {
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
                    {
                        return;
                    }
                    if store_has_close_owning_overlay(ev_cx.store()) {
                        return;
                    }
                    gesture.cancel();
                    if nav.pop_or_dismiss().is_ok() {
                        ev_cx.prevent_default();
                        ev_cx.stop_propagation();
                    }
                })
        })
        .mount(cx, target);
    }
}

/// Builds an edge-swipe-aware outlet view that renders the previous route as a parallax underlay
/// only while an edge-back gesture is actively dragging, and translates the active route in real
/// time using [`Transform2D::translate`].
pub(crate) fn render_edge_swipe_outlet<R: Routable>(
    scope: ScopeId,
    nav: Navigator<R>,
    renderer: RouteRenderer<R>,
    route_memo: Memo<R>,
    gesture: BackGestureState,
) -> AnyView {
    let show_underlay = Memo::new_in_scope(scope, move || {
        let _ = nav.rev.get();
        gesture.active.get() && nav.previous_route().is_some()
    });
    let prev_route_memo = Memo::new_in_scope(scope, move || {
        let _ = nav.rev.get();
        nav.previous_route()
    });
    let underlay_style = Memo::new_in_scope(scope, move || {
        let vis = gesture.visual.get();
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .pointer_events_none()
            .transform(Transform2D::translate(vis.underlay_translate_x, 0.0))
    });
    let scrim_style = Memo::new_in_scope(scope, move || {
        let alpha = (gesture.visual.get().scrim_alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .pointer_events_none()
            .background(ColorRgba::rgba(0, 0, 0, alpha))
    });
    let active_style = Memo::new_in_scope(scope, move || {
        let vis = gesture.visual.get();
        let mut s = TypedStyle::new()
            .position_relative()
            .width_pct(100.0)
            .height_pct(100.0);
        if vis.active_translate_x != 0.0 {
            s = s.transform(Transform2D::translate(vis.active_translate_x, 0.0));
        }
        s
    });

    let underlay_renderer = renderer.clone();
    let underlay = Show::new(show_underlay, move || {
        let r = underlay_renderer.clone();
        Node::new()
            .style(underlay_style)
            .child(Match::new(prev_route_memo, move |prev| match prev {
                Some(route) => r.render(route),
                None => AnyView::empty(),
            }))
            .child(Node::new().style(scrim_style))
    });

    let active_view = Node::new()
        .style(active_style)
        .child(Match::new(route_memo, move |route| renderer.render(route)));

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
            gesture.set_viewport_bounds(ev.x(), ev.width());
        })
        .on_pointer(InteractionEvent::PointerDown, move |ev_cx| {
            let ev = ev_cx.event();
            let (origin_x, width) = gesture.viewport_bounds.with_untracked(|b| b.get());
            let can_pop = !nav.has_modal() && nav.can_pop_sync();
            let outcome = gesture.machine.with_untracked(|m| {
                m.borrow_mut().pointer_down(
                    ev.pointer_id(),
                    ev.x() - origin_x,
                    ev.y(),
                    width,
                    ev.timestamp().0,
                    can_pop,
                )
            });
            gesture.sync_outcome(outcome);
        })
        .on_pointer(InteractionEvent::PointerMove, move |ev_cx| {
            let ev = ev_cx.event();
            let (origin_x, _) = gesture.viewport_bounds.with_untracked(|b| b.get());
            let (was_dragging, outcome) = gesture.machine.with_untracked(|m| {
                let mut g = m.borrow_mut();
                let before = g.is_dragging();
                let out = g.pointer_move(ev.pointer_id(), ev.x() - origin_x, ev.y(), ev.timestamp().0);
                (before, out)
            });
            if !was_dragging && matches!(outcome, EdgeSwipeOutcome::Updated(_)) {
                ev_cx.set_pointer_capture(ev_cx.current_target());
            }
            if matches!(outcome, EdgeSwipeOutcome::Updated(_)) {
                ev_cx.stop_propagation();
            }
            gesture.sync_outcome(outcome);
        })
        .on_pointer(InteractionEvent::PointerUp, move |ev_cx| {
            let ev = ev_cx.event();
            let (origin_x, _) = gesture.viewport_bounds.with_untracked(|b| b.get());
            let outcome = gesture.machine.with_untracked(|m| {
                m.borrow_mut()
                    .pointer_up(ev.pointer_id(), ev.x() - origin_x, ev.y(), ev.timestamp().0)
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
                let _ = nav.pop();
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |ev_cx| {
            let ev = ev_cx.event();
            let outcome = gesture
                .machine
                .with_untracked(|m| m.borrow_mut().pointer_cancel(ev.pointer_id()));
            if matches!(outcome, EdgeSwipeOutcome::Cancelled) {
                ev_cx.release_pointer_capture(ev_cx.current_target());
            }
            gesture.sync_outcome(outcome);
        })
        .child(underlay)
        .child(active_view);

    AnyView::new(container)
}
