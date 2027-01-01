//! A navigation boundary owns a gesture, its viewport, and its place in system Back order.
mod container;
mod overlay;
mod standalone;
mod system;

use nativeview_reactive::{
    LocalSignal, ScopeId, Signal, StoredValue, batch, create_effect_in_scope, current_scope_id, try_use_context,
};
use nativeview_view::ContactFollower;

use crate::gesture::{
    EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipeVisual, InteractiveBackGesture, PresentationDrag,
};
use crate::{NavDirection, RoutePresentation};
use system::Handlers;

pub(super) use container::container;
pub use standalone::EdgeSwipeBack;
pub(super) use overlay::Overlays;
pub(super) use system::{Preview, SystemBackBridge};

/// Default fallback viewport width (dp) used when an edge-swipe starts before the first
/// `LayoutEvent::Layout` notification has been delivered.
const FALLBACK_VIEWPORT_WIDTH_DP: f32 = 390.0;

/// Mutable contact state has one lifetime and no reactive readers. Only the
/// published visual and layout measurements need to wake up descendants.
struct Tracking {
    swipe: InteractiveBackGesture,
    presentation: PresentationDrag,
    bounds: (f32, f32, f32, f32),
    external: bool,
    viewport: nativeview_store::NodeId,
    back_blocked: bool,
    before_preview: Option<nativeview_reactive::Callback<()>>,
    inflight: f32,
    parent: Option<BackGestureState>,
}

/// Copyable reactive handle exposing live interactive back-gesture progress (`0.0..=1.0`) and
/// visual preview transforms to descendants of an edge swipe or a router.
#[derive(Clone, Copy)]
pub struct BackGestureState {
    scope: ScopeId,
    pub(in crate::view_ui) action: LocalSignal<crate::NavigationAction>,
    pub(in crate::view_ui) direction: LocalSignal<NavDirection>,
    pub(in crate::view_ui) config: LocalSignal<EdgeSwipeConfig>,
    pub(in crate::view_ui) release: LocalSignal<(f32, f32)>,
    pub(in crate::view_ui) measured: LocalSignal<f32>,
    pub(in crate::view_ui) measured_height: LocalSignal<f32>,
    pub(in crate::view_ui) presentation: LocalSignal<RoutePresentation>,
    pub(in crate::view_ui) edge_swipe_enabled: bool,
    active: Signal<bool>,
    progress: Signal<f32>,
    visual: LocalSignal<EdgeSwipeVisual>,
    tracking: StoredValue<Tracking>,
    handlers: Handlers,
}

impl BackGestureState {
    pub(crate) fn new_in_scope(
        scope: ScopeId,
        config: EdgeSwipeConfig,
        action: LocalSignal<crate::NavigationAction>,
        direction: LocalSignal<NavDirection>,
        edge_swipe_enabled: bool,
    ) -> Self {
        let parent = try_use_back_gesture();
        let gesture = Self {
            scope,
            action,
            direction,
            config: LocalSignal::new_in_scope(scope, config),
            release: LocalSignal::new_in_scope(scope, (0.0, 0.0)),
            measured: LocalSignal::new_in_scope(scope, 0.0),
            measured_height: LocalSignal::new_in_scope(scope, 0.0),
            presentation: LocalSignal::new_in_scope(scope, RoutePresentation::Push),
            edge_swipe_enabled,
            active: Signal::new_in_scope(scope, false),
            progress: Signal::new_in_scope(scope, 0.0),
            visual: LocalSignal::new_in_scope(scope, EdgeSwipeVisual::default()),
            tracking: StoredValue::new_in_scope(scope, Tracking {
                swipe: InteractiveBackGesture::new(config),
                presentation: PresentationDrag::default(),
                bounds: (0.0, 0.0, FALLBACK_VIEWPORT_WIDTH_DP, 0.0),
                external: false,
                viewport: nativeview_store::NodeId::NULL,
                back_blocked: false,
                before_preview: None,
                inflight: 0.0,
                parent,
            }),
            handlers: parent.map_or_else(|| Handlers::new(scope), |outer| outer.handlers),
        };
        nativeview_reactive::on_deactivate_in_scope(scope, move || gesture.reset());
        gesture
    }

    #[inline]
    pub(crate) fn set_inflight_progress(&self, progress: f32) {
        let clamped = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let _ = self.tracking.try_write(|t| t.inflight = clamped);
    }

    pub(super) fn standalone(scope: ScopeId, config: EdgeSwipeConfig, enabled: bool) -> Self {
        Self::new_in_scope(
            scope,
            config,
            LocalSignal::new_in_scope(scope, crate::NavigationAction::Pop),
            LocalSignal::new_in_scope(scope, NavDirection::Backward),
            enabled,
        )
    }

    pub(crate) fn follow_config(self, scope: ScopeId, config: EdgeSwipeConfig) {
        create_effect_in_scope(scope, move || self.set_config(config.resolved()));
    }

    // Retention pauses effects, but the host can still deliver a raw sample
    // or a late predictive callback while the old node is connected.
    fn accepts_input(self) -> bool {
        self.tracking.is_alive() && nativeview_reactive::is_scope_active(self.scope)
    }

    fn is_external(self) -> bool {
        self.tracking.try_with(|t| t.external).unwrap_or(false)
    }

    fn cancel_ancestors(self) {
        let mut node = self;
        while let Some(outer) = node.tracking.try_with(|t| t.parent).ok().flatten() {
            if outer.dragging().is_some() || outer.is_external() {
                outer.reset();
            }
            node = outer;
        }
    }

    /// Returns `true` while an edge-swipe or external predictive-back gesture is actively dragging.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active.try_read().unwrap_or(false)
    }

    /// Returns the clamped normalized back-gesture progress (`0.0..=1.0`).
    #[inline]
    pub fn progress(&self) -> f32 {
        self.progress.try_read().unwrap_or_default()
    }

    /// Returns the latest computed [`EdgeSwipeVisual`] transforms and scrim alpha.
    #[inline]
    pub fn visual(&self) -> EdgeSwipeVisual {
        self.visual.try_with(|&vis| vis).unwrap_or_default()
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
        self.set_viewport_bounds(self.viewport_rect().0, width);
    }

    /// Updates the measured horizontal origin and width from layout.
    pub fn set_viewport_bounds(&self, origin_x: f32, width: f32) {
        self.set_viewport_rect(origin_x, self.viewport_rect().1, width, 0.0);
    }

    /// Updates the viewport height for a vertical sheet transition.
    pub fn set_viewport_height(&self, height: f32) {
        if height.is_finite() && height > 0.0 {
            self.measured_height.set_if_changed(height);
            let _ = self.tracking.try_write(|t| t.bounds.3 = height);
        }
    }

    pub(crate) fn set_viewport_rect(&self, x: f32, y: f32, width: f32, height: f32) {
        if x.is_finite() && y.is_finite() && width.is_finite() && width > 0.0 {
            self.measured.set_if_changed(width);
            self.set_viewport_height(height);
            let _ = self.tracking.try_write(|t| t.bounds = (x, y, width, t.bounds.3));
        }
    }

    pub(crate) fn viewport_rect(&self) -> (f32, f32, f32, f32) {
        self.tracking.try_with(|t| t.bounds).unwrap_or_default()
    }

    #[inline]
    pub(crate) fn set_presentation(&self, pres: RoutePresentation) {
        self.presentation.set_if_changed(pres);
    }

    /// Updates the [`EdgeSwipeConfig`] (e.g. RTL or reduced-motion changes).
    #[inline]
    pub fn set_config(&self, config: EdgeSwipeConfig) {
        if self.config.try_with_untracked(|c| *c != config).unwrap_or(false) {
            self.reset();
            self.tracking.with_mut(|t| t.swipe.set_config(config));
            self.config.set(config);
        }
    }

    /// Applies an external predictive-back progress update (`0.0..=1.0`, e.g. from Android 14+
    /// `OnBackAnimationCallback.onBackProgressed`) and syncs reactive visual signals.
    pub fn apply_external_progress(&self, progress: f32, can_pop: bool) -> EdgeSwipeOutcome {
        if !self.accepts_input() {
            return EdgeSwipeOutcome::Ignored;
        }
        self.handlers.progress(progress, can_pop)
    }

    pub(in crate::view_ui) fn before_preview(self, action: impl Fn() + 'static) {
        let cb = nativeview_reactive::Callback::new_in_scope(self.scope, move |()| action());
        self.tracking.with_mut(|state| state.before_preview = Some(cb));
    }

    fn preview(self, progress: f32) -> EdgeSwipeOutcome {
        if !self.is_external() {
            self.cancel_ancestors();
            if self.dragging().is_some() {
                self.reset();
            }
        }
        let outcome = self.tracking.with_mut(|t| {
            t.external = true;
            t.swipe.set_external_progress(progress, t.bounds.2, true)
        });
        self.sync_outcome(outcome);
        outcome
    }

    /// Cancels a local drag or the predictive preview owned by this navigation tree.
    pub fn cancel(&self) {
        if self.active.is_alive() {
            self.handlers.cancel_preview();
            self.reset();
        }
    }

    fn reset(self) {
        let _ = self.tracking.try_write(|t| {
            t.external = false;
            t.swipe.reset();
            t.presentation.reset();
        });
        self.clear_visuals();
    }

    fn sync_outcome(&self, outcome: EdgeSwipeOutcome) {
        match outcome {
            EdgeSwipeOutcome::Updated(vis) => {
                let speed = self.tracking.with(|t| {
                    if t.presentation.dragging {
                        t.presentation.velocity_dp_s()
                    } else {
                        t.swipe.velocity_dp_s()
                    }
                });
                self.release.set((vis.progress, speed));
                batch(|| {
                    self.active.set_if_changed(true);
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
            self.active.set_if_changed(false);
            self.progress.set_if_changed(0.0);
            self.visual.set_if_changed(EdgeSwipeVisual::default());
        });
    }
}

impl ContactFollower for BackGestureState {
    fn dragging(&self) -> Option<bool> {
        self.tracking.try_with(|t| {
            if t.external {
                return None;
            }
            t.presentation.contact_drags().or_else(|| t.swipe.contact_drags())
        }).ok().flatten()
    }

    fn cancel_contact(&self) {
        self.reset();
    }
}

/// Returns the nearest swipe or router's live gesture, or an idle state outside either.
pub fn use_back_gesture() -> BackGestureState {
    try_use_back_gesture().unwrap_or_else(|| {
        BackGestureState::standalone(current_scope_id(), EdgeSwipeConfig::default(), false)
    })
}

/// Looks up the live gesture without creating an idle state outside a navigation container.
pub fn try_use_back_gesture() -> Option<BackGestureState> {
    try_use_context::<BackGestureState>()
}
