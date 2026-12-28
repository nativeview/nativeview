//! Reactive hooks ([`use_overlay_motion`], [`use_overlay_motion_with_morph`]) and shared
//! [`OverlayPlacementContext`] built over [`super::OverlayMotionState`].

use nativeview_interop::traits::{HostToolkit, ReducedMotion, use_trait};
use nativeview_reactive::{
    CopyProp, LocalSignal, Signal, StoredValue, Task, create_effect, on_cleanup, provide_context,
    try_use_context, untrack,
};
use nativeview_style::TypedStyle;
use nativeview_view::{Modifier, Prop, table_effect};

use super::{OverlayMotionConfig, OverlayMotionFrame, OverlayMotionState};
use crate::positioning::Placement;

/// Reactive handle returned by [`use_overlay_motion`].
///
/// Tracks `mounted` in a dedicated `Signal<bool>` decoupled from per-frame `state` ticks so
/// `Show` and overlay-metadata modifiers never rebuild on every 60 Hz animation sample.
#[derive(Clone, Copy)]
pub struct OverlayMotionHandle {
    state: LocalSignal<OverlayMotionState>,
    mounted: Signal<bool>,
}

impl OverlayMotionHandle {
    /// Returns `true` while the overlay should remain mounted (subscribes ONLY to mount flips,
    /// not per-frame progress updates).
    #[inline]
    pub fn is_mounted(self) -> bool {
        self.mounted.get()
    }

    /// Evaluates the current [`OverlayMotionFrame`] reactively.
    #[inline]
    pub fn frame(self, placement: Placement, rtl: bool) -> OverlayMotionFrame {
        self.state.with(|s| s.frame(placement, rtl))
    }

    /// Zero-allocation modifier writing origin-aware transform, opacity, and exit pointer-events
    /// directly into the `Transform`, `Visual`, and `Interaction` typed word tables.
    pub fn modifier(
        self,
        placement: impl Fn() -> Placement + 'static,
        rtl: impl Fn() -> bool + 'static,
    ) -> impl Modifier {
        let prop = Prop::Derived(Box::new(move || self.frame(placement(), rtl())));
        table_effect(prop, OverlayMotionState::write_frame_tables)
    }

    /// Applies the current animated transform-origin, scale, offset, and opacity to `style`.
    #[inline]
    pub fn apply_style(self, style: TypedStyle, placement: Placement, rtl: bool) -> TypedStyle {
        self.state.with(|s| s.apply_to_style(style, placement, rtl))
    }
}

/// Drives origin-aware, interruptible, frequency-gated enter/exit motion for a floating overlay.
///
/// On `HostToolkit::Headless`, transitions settle synchronously with zero timers so headless
/// tests observe deterministic mount/unmount immediately.
pub fn use_overlay_motion(
    open: CopyProp<bool>,
    instant: impl Fn() -> bool + Copy + 'static,
    config: OverlayMotionConfig,
) -> OverlayMotionHandle {
    use_overlay_motion_with_morph(open, instant, || None, config)
}

/// Returns `true` when `toolkit` hosts a live animation frame loop capable of advancing async
/// enter/exit motion steps. `Headless` and native (`!wasm32`) `WebDom` SSR/integration test
/// harnesses have no browser frame pump, so transitions settle synchronously with zero timers.
#[inline]
fn is_live_motion_host(toolkit: HostToolkit) -> bool {
    match toolkit {
        HostToolkit::Headless => false,
        HostToolkit::WebDom => cfg!(target_arch = "wasm32"),
        _ => true,
    }
}

/// Like [`use_overlay_motion`], accepting an optional `morph_delta` supplier for warm-group
/// shared-geometry FLIP glides between sibling triggers (e.g. `TooltipGroup`).
pub fn use_overlay_motion_with_morph(
    open: CopyProp<bool>,
    instant: impl Fn() -> bool + Copy + 'static,
    morph_delta: impl Fn() -> Option<(f32, f32)> + Copy + 'static,
    config: OverlayMotionConfig,
) -> OverlayMotionHandle {
    let init_open = untrack(|| open.get());
    let state = LocalSignal::new(untrack(|| {
        let mut s = OverlayMotionState::new(init_open, config);
        s.set_reduced_motion(use_trait::<ReducedMotion>());
        s
    }));
    let mounted = Signal::new(init_open);
    let anim_task = StoredValue::new(Option::<Task>::None);

    on_cleanup(move || {
        if let Some(t) = anim_task.try_write(Option::take).ok().flatten() {
            t.cancel();
        }
    });

    create_effect(move || {
        let is_open = open.get();
        let reduced = use_trait::<ReducedMotion>();
        let is_live = is_live_motion_host(use_trait::<HostToolkit>());
        let skip_instant = untrack(instant);
        let delta = untrack(morph_delta);
        let now = nativeview_timer::now_ms();
        let (needs_loop, now_mounted) = state.with_mut(|s| {
            s.set_reduced_motion(reduced);
            let nl = s.set_open_with_morph(is_open, skip_instant, delta, is_live, now);
            (nl, s.is_mounted())
        });
        if mounted.peek() != now_mounted {
            let _ = mounted.try_set(now_mounted);
        }
        if needs_loop && !anim_task.try_with(|t| t.is_some()).unwrap_or(false) {
            let task = nativeview_reactive::spawn(async move {
                let mut last_ms = nativeview_timer::now_ms();
                loop {
                    nativeview_timer::sleep_ms(16).await;
                    let now = nativeview_timer::now_ms();
                    let dt = (now - last_ms).clamp(1.0, 100.0) as f32;
                    last_ms = now;
                    let (mut more, mut still_mounted) = (false, true);
                    if state
                        .try_write(|s| {
                            more = s.step(dt);
                            still_mounted = s.is_mounted();
                        })
                        .is_err()
                    {
                        break;
                    }
                    if !still_mounted && mounted.try_peek() == Ok(true) {
                        let _ = mounted.try_set(false);
                    }
                    if !more {
                        break;
                    }
                }
                let _ = anim_task.try_write(|slot| slot.take());
            });
            let _ = anim_task.try_write(|slot| *slot = task);
        }
    });

    OverlayMotionHandle { state, mounted }
}

/// Reactive placement context provided by anchored overlays (`Popover`, `Tooltip`, `HoverCard`)
/// so child arrows (`PopoverArrow`, `TooltipArrow`) align automatically without prop drilling.
#[derive(Clone, Copy)]
pub struct OverlayPlacementContext {
    /// Current resolved placement of the enclosing overlay.
    pub placement: CopyProp<Placement>,
    /// Optional resolved arrow offset `(arrow_x, arrow_y)` in overlay-local pixels.
    pub arrow_offset: CopyProp<Option<(Option<f32>, Option<f32>)>>,
}

/// Installs [`OverlayPlacementContext`] for descendants of an anchored overlay.
#[inline]
pub fn provide_overlay_placement(
    placement: CopyProp<Placement>,
    arrow_offset: CopyProp<Option<(Option<f32>, Option<f32>)>>,
) {
    provide_context(OverlayPlacementContext {
        placement,
        arrow_offset,
    });
}

/// Reads the nearest enclosing [`OverlayPlacementContext`], if any.
#[inline]
pub fn use_overlay_placement() -> Option<OverlayPlacementContext> {
    try_use_context::<OverlayPlacementContext>()
}
