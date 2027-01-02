//! Universal reactive overlay motion hook ([`use_overlay_motion_with`]), convenience wrappers
//! ([`use_overlay_motion`], [`use_overlay_motion_with_morph`]), and shared
//! [`OverlayPlacementContext`] built over [`super::OverlayMotionState`].

use std::borrow::Cow;

use nativeview_interop::traits::{HostToolkit, ReducedMotion, use_trait};
use nativeview_reactive::{
    CopyProp, LocalSignal, Signal, StoredValue, Task, create_effect, on_cleanup, provide_context,
    try_use_context, untrack,
};
use nativeview_style::TypedStyle;
use nativeview_view::{Modifier, Prop, table_effect};

use super::adaptive::{
    MotionPreference, OverlayGeometry, VisitDecayContext, resolve_cached_geometry,
    use_overlay_motion_adaptive, use_visit_decay,
};
use super::{OverlayMotionConfig, OverlayMotionFrame, OverlayMotionPhase, OverlayMotionState};
use crate::positioning::Placement;

#[derive(Clone, Copy, Default)]
struct MeasuredGeometryCache {
    live: Option<OverlayGeometry>,
    last: Option<OverlayGeometry>,
}

/// Configuration and live geometry / visit-decay inputs for [`use_overlay_motion_with`].
pub struct OverlayMotionOptions<
    I = fn() -> bool,
    M = fn() -> Option<(f32, f32)>,
    G = fn() -> Option<OverlayGeometry>,
    H = fn() -> Option<OverlayGeometry>,
> {
    /// Motion configuration (static or reactive via [`CopyProp`]).
    pub config: CopyProp<OverlayMotionConfig>,
    /// Whether `AdaptiveDurationMode::Inherit` reads [`super::provide_overlay_motion_adaptive`]
    /// (default `true`). Set `false` to disable ambient inheritance for this hook instance.
    pub inherit_ambient_adaptive: bool,
    /// Supplier returning `true` when the current open is a warm-group handoff.
    pub instant: I,
    /// Optional warm-group FLIP morph delta `(dx, dy)` in logical pixels.
    pub morph_delta: M,
    /// Optional live **measured** geometry supplier (real layout `content_rect` + anchor gap);
    /// updates the cached last non-zero measured size.
    pub geometry: G,
    /// Optional non-measured size hint supplier (e.g. explicit `overlay_size` prop or dynamic
    /// item-count estimate). Used when no live or cached real measurement exists; never
    /// overwrites real measured geometry.
    pub size_hint: H,
    /// Fallback surface geometry used on frame-1 cold opens before layout measurement or a size
    /// hint is available.
    pub fallback_geometry: Option<OverlayGeometry>,
    /// Optional stable surface identifier for [`VisitDecayContext`] motion decay.
    pub visit_surface: Option<Cow<'static, str>>,
}

impl OverlayMotionOptions {
    /// Creates options with a static `config` and default no-op suppliers.
    #[inline]
    pub fn new(config: OverlayMotionConfig) -> Self {
        Self::reactive(CopyProp::from_static(config))
    }

    /// Creates options with a reactive `config` prop and default no-op suppliers.
    #[inline]
    pub fn reactive(config: CopyProp<OverlayMotionConfig>) -> Self {
        Self {
            config,
            inherit_ambient_adaptive: true,
            instant: || false,
            morph_delta: || None,
            geometry: || None,
            size_hint: || None,
            fallback_geometry: None,
            visit_surface: None,
        }
    }
}

impl Default for OverlayMotionOptions {
    #[inline]
    fn default() -> Self {
        Self::new(OverlayMotionConfig::STANDARD)
    }
}

impl<I, M, G, H> OverlayMotionOptions<I, M, G, H> {
    /// Sets the warm-group instant handoff supplier.
    #[inline]
    pub fn instant<I2>(self, instant: I2) -> OverlayMotionOptions<I2, M, G, H>
    where
        I2: Fn() -> bool + Copy + 'static,
    {
        OverlayMotionOptions {
            config: self.config,
            inherit_ambient_adaptive: self.inherit_ambient_adaptive,
            instant,
            morph_delta: self.morph_delta,
            geometry: self.geometry,
            size_hint: self.size_hint,
            fallback_geometry: self.fallback_geometry,
            visit_surface: self.visit_surface,
        }
    }

    /// Sets the warm-group shared-geometry FLIP morph delta supplier.
    #[inline]
    pub fn morph_delta<M2>(self, morph_delta: M2) -> OverlayMotionOptions<I, M2, G, H>
    where
        M2: Fn() -> Option<(f32, f32)> + Copy + 'static,
    {
        OverlayMotionOptions {
            config: self.config,
            inherit_ambient_adaptive: self.inherit_ambient_adaptive,
            instant: self.instant,
            morph_delta,
            geometry: self.geometry,
            size_hint: self.size_hint,
            fallback_geometry: self.fallback_geometry,
            visit_surface: self.visit_surface,
        }
    }

    /// Sets the live measured overlay geometry supplier sampled untracked on open/close edges.
    #[inline]
    pub fn geometry<G2>(self, geometry: G2) -> OverlayMotionOptions<I, M, G2, H>
    where
        G2: Fn() -> Option<OverlayGeometry> + Copy + 'static,
    {
        OverlayMotionOptions {
            config: self.config,
            inherit_ambient_adaptive: self.inherit_ambient_adaptive,
            instant: self.instant,
            morph_delta: self.morph_delta,
            geometry,
            size_hint: self.size_hint,
            fallback_geometry: self.fallback_geometry,
            visit_surface: self.visit_surface,
        }
    }

    /// Sets a non-measured size hint supplier (explicit `overlay_size` prop or dynamic estimate)
    /// that never clobbers real measured geometry.
    #[inline]
    pub fn size_hint<H2>(self, size_hint: H2) -> OverlayMotionOptions<I, M, G, H2>
    where
        H2: Fn() -> Option<OverlayGeometry> + Copy + 'static,
    {
        OverlayMotionOptions {
            config: self.config,
            inherit_ambient_adaptive: self.inherit_ambient_adaptive,
            instant: self.instant,
            morph_delta: self.morph_delta,
            geometry: self.geometry,
            size_hint,
            fallback_geometry: self.fallback_geometry,
            visit_surface: self.visit_surface,
        }
    }

    /// Sets fallback surface dimensions used before first layout measurement or size hint.
    #[inline]
    pub const fn fallback_geometry(mut self, fallback: OverlayGeometry) -> Self {
        self.fallback_geometry = Some(fallback);
        self
    }

    /// Sets the stable surface identifier for [`VisitDecayContext`] motion decay (empty or
    /// whitespace-only strings are ignored so anonymous overlays never pollute persistent stores).
    #[inline]
    pub fn visit_surface(mut self, surface: impl Into<Cow<'static, str>>) -> Self {
        let s = surface.into();
        self.visit_surface = (!s.trim().is_empty()).then_some(s);
        self
    }

    /// Controls whether `AdaptiveDurationMode::Inherit` reads ambient adaptive durations.
    #[inline]
    pub const fn inherit_ambient_adaptive(mut self, inherit: bool) -> Self {
        self.inherit_ambient_adaptive = inherit;
        self
    }
}

/// Reactive handle returned by [`use_overlay_motion_with`] (and [`use_overlay_motion`]).
///
/// Tracks `mounted` in a dedicated `Signal<bool>` decoupled from per-frame `state` ticks so
/// `Show` and overlay-metadata modifiers never rebuild on every 60 Hz animation sample.
#[derive(Clone, Copy)]
pub struct OverlayMotionHandle {
    state: LocalSignal<OverlayMotionState>,
    mounted: Signal<bool>,
    measured: StoredValue<MeasuredGeometryCache>,
}

impl OverlayMotionHandle {
    /// Returns `true` while the overlay should remain mounted (subscribes ONLY to mount flips,
    /// not per-frame progress updates).
    #[inline]
    pub fn is_mounted(self) -> bool {
        self.mounted.get()
    }

    /// Returns the current [`OverlayMotionPhase`] reactively.
    #[inline]
    pub fn phase(self) -> OverlayMotionPhase {
        self.state.with(|s| s.phase())
    }

    /// Returns the active transition duration in milliseconds (after burst scaling; `0.0` when
    /// settled or snapped).
    #[inline]
    pub fn duration_ms(self) -> f32 {
        self.state.with(|s| s.duration_ms())
    }

    /// Returns the most recently resolved pre-burst `(enter_ms, exit_ms)` pair in milliseconds.
    #[inline]
    pub fn resolved_durations(self) -> (f32, f32) {
        self.state.with(|s| s.resolved_durations())
    }

    /// Records the live measured overlay geometry (`Some` while mounted and laid out, `None` when
    /// unmounted). Non-reactive and zero-allocation: never jitters an in-flight enter animation,
    /// while preserving the last non-zero measured size for exit and subsequent opens.
    #[inline]
    pub fn record_geometry(self, geometry: Option<OverlayGeometry>) {
        let valid = geometry.filter(|g| g.has_size());
        let _ = self.measured.try_write(|cache| {
            cache.live = valid;
            if let Some(g) = valid {
                cache.last = Some(g);
            }
        });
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

    /// [`Self::modifier`] for content that does not always float: without a placement it fades where it stands.
    pub fn modifier_or_fade(
        self,
        placement: impl Fn() -> Option<Placement> + 'static,
        rtl: impl Fn() -> bool + 'static,
    ) -> impl Modifier {
        let prop = Prop::Derived(Box::new(move || match placement() {
            Some(placement) => self.frame(placement, rtl()),
            None => self.frame(Placement::Top, false).only_fade(),
        }));
        table_effect(prop, OverlayMotionState::write_frame_tables)
    }

    /// Applies the current animated transform-origin, scale, offset, and opacity to `style`.
    #[inline]
    pub fn apply_style(self, style: TypedStyle, placement: Placement, rtl: bool) -> TypedStyle {
        self.state.with(|s| s.apply_to_style(style, placement, rtl))
    }
}

/// Returns `true` when `toolkit` hosts a live animation frame loop capable of advancing async
/// enter/exit motion steps. `Headless` and native (`!wasm32`) `WebDom` SSR/integration test
/// harnesses have no browser frame pump, so transitions settle synchronously with zero timers.
#[inline]
fn is_live_motion_host(toolkit: HostToolkit) -> bool {
    toolkit != HostToolkit::Headless
        && (toolkit != HostToolkit::WebDom || cfg!(target_arch = "wasm32"))
}

/// Drives origin-aware, interruptible, frequency-gated enter/exit motion for a floating overlay.
///
/// Delegates to [`use_overlay_motion_with`]. On `HostToolkit::Headless`, transitions settle
/// synchronously with zero timers so headless tests observe deterministic mount/unmount
/// immediately.
pub fn use_overlay_motion(
    open: CopyProp<bool>,
    instant: impl Fn() -> bool + Copy + 'static,
    config: OverlayMotionConfig,
) -> OverlayMotionHandle {
    use_overlay_motion_with(open, OverlayMotionOptions::new(config).instant(instant))
}

/// Like [`use_overlay_motion`], accepting an optional `morph_delta` supplier for warm-group
/// shared-geometry FLIP glides between sibling triggers (e.g. `TooltipGroup`).
pub fn use_overlay_motion_with_morph(
    open: CopyProp<bool>,
    instant: impl Fn() -> bool + Copy + 'static,
    morph_delta: impl Fn() -> Option<(f32, f32)> + Copy + 'static,
    config: OverlayMotionConfig,
) -> OverlayMotionHandle {
    use_overlay_motion_with(
        open,
        OverlayMotionOptions::new(config)
            .instant(instant)
            .morph_delta(morph_delta),
    )
}

/// Single universal reactive overlay motion hook supporting live geometry measurement, ambient and
/// per-overlay adaptive durations, warm-group FLIP morph glides, and [`VisitDecayContext`].
pub fn use_overlay_motion_with<I, M, G, H>(
    open: CopyProp<bool>,
    opts: OverlayMotionOptions<I, M, G, H>,
) -> OverlayMotionHandle
where
    I: Fn() -> bool + Copy + 'static,
    M: Fn() -> Option<(f32, f32)> + Copy + 'static,
    G: Fn() -> Option<OverlayGeometry> + Copy + 'static,
    H: Fn() -> Option<OverlayGeometry> + Copy + 'static,
{
    let OverlayMotionOptions {
        config,
        inherit_ambient_adaptive,
        instant,
        morph_delta,
        geometry,
        size_hint,
        fallback_geometry,
        visit_surface,
    } = opts;
    let init_open = untrack(|| open.get());
    let init_cfg = untrack(|| config.get());
    let state = LocalSignal::new(untrack(|| {
        let mut s = OverlayMotionState::new(init_open, init_cfg);
        s.set_reduced_motion(use_trait::<ReducedMotion>());
        s
    }));
    let mounted = Signal::new(init_open);
    let measured = StoredValue::new(MeasuredGeometryCache::default());
    let anim_task = StoredValue::new(Option::<(u64, Task)>::None);
    let task_gen = StoredValue::new(0u64);
    let visit_armed = StoredValue::new(false);

    on_cleanup(move || {
        if let Some((_, t)) = anim_task.try_write(Option::take).ok().flatten() {
            t.cancel();
        }
    });

    // Release the active visit edge strictly when the overlay finishes unmounting (`Closed`),
    // keeping mid-flight `Exiting -> Entering` reversals on the same visit (matching `Presence`).
    if let Some(surface_unmount) = visit_surface.clone() {
        create_effect(move || {
            if !mounted.get()
                && visit_armed.try_with(|a| *a).unwrap_or(false)
                && try_use_context::<VisitDecayContext>().is_some()
            {
                let pref = MotionPreference::from_reduced_motion(untrack(use_trait::<ReducedMotion>));
                let _ = use_visit_decay(&surface_unmount, false, pref);
                let _ = visit_armed.try_write(|a| *a = false);
            }
        });
    }

    create_effect(move || {
        let is_open = open.get();
        let cfg = config.get();
        let reduced = use_trait::<ReducedMotion>();
        let is_live = is_live_motion_host(use_trait::<HostToolkit>());
        let ambient_adaptive = inherit_ambient_adaptive
            .then(use_overlay_motion_adaptive)
            .flatten();
        let pref = MotionPreference::from_reduced_motion(reduced);
        let was_mounted = state.with_untracked(OverlayMotionState::is_mounted);
        let has_visit_ctx = visit_surface.is_some() && try_use_context::<VisitDecayContext>().is_some();
        let visit = if has_visit_ctx
            && let Some(surface) = visit_surface.as_deref()
        {
            if !was_mounted && visit_armed.try_with(|a| *a).unwrap_or(false) {
                // Async exit settled to `Closed` before the unmount effect flushed (e.g.
                // `FlushMode::Manual`): close the previous visit before sampling the new edge.
                let _ = use_visit_decay(surface, false, pref);
                let _ = visit_armed.try_write(|a| *a = false);
            }
            let active = is_open || was_mounted;
            let v = use_visit_decay(surface, active, pref);
            if active {
                let _ = visit_armed.try_write(|a| *a = true);
            }
            Some(v)
        } else {
            None
        };
        let skip_instant = untrack(instant);
        let delta = untrack(morph_delta);
        let geom = untrack(|| {
            let measured_sample = (geometry)();
            let hint_sample = (size_hint)();
            let cache = measured.try_with(|c| *c).unwrap_or_default();
            if let Some(g) = measured_sample.filter(|g| g.has_size()) {
                let _ = measured.try_write(|c| c.last = Some(g));
            }
            resolve_cached_geometry(
                cache.live,
                measured_sample,
                cache.last,
                hint_sample,
                fallback_geometry,
            )
        });
        let now = nativeview_timer::now_ms();
        let (needs_loop, now_mounted) = state.with_mut(|s| {
            s.set_config(cfg);
            s.set_reduced_motion(reduced);
            let nl = s.set_open_with_timing(
                is_open,
                skip_instant,
                delta,
                geom,
                visit,
                ambient_adaptive,
                is_live,
                now,
            );
            (nl, s.is_mounted())
        });
        if !now_mounted
            && has_visit_ctx
            && visit_armed.try_with(|a| *a).unwrap_or(false)
            && let Some(surface) = visit_surface.as_deref()
        {
            // Synchronous close settled immediately to `Closed` -> release the visit edge now.
            let _ = use_visit_decay(surface, false, pref);
            let _ = visit_armed.try_write(|a| *a = false);
        }
        if mounted.peek() != now_mounted {
            let _ = mounted.try_set(now_mounted);
        }
        if !needs_loop {
            if let Some((_, t)) = anim_task.try_write(Option::take).ok().flatten() {
                t.cancel();
            }
        } else if !anim_task.try_with(|t| t.is_some()).unwrap_or(false) {
            let my_gen = task_gen
                .try_write(|g| {
                    *g = g.wrapping_add(1);
                    *g
                })
                .unwrap_or(0);
            let task = nativeview_reactive::spawn(async move {
                let mut last_ms = nativeview_timer::now_ms();
                loop {
                    nativeview_timer::sleep_ms(16).await;
                    let now = nativeview_timer::now_ms();
                    let dt = (now - last_ms).clamp(1.0, 100.0) as f32;
                    last_ms = now;
                    let mut more = false;
                    let mut disposed = false;
                    // Batch `state` + `mounted` + generation-checked handle release so `FlushMode::Auto`
                    // observers reacting to settlement (`phase()` / `is_mounted()`) see `anim_task == None`
                    // and can synchronously reopen without deadlocking or losing their new task handle.
                    nativeview_reactive::batch(|| {
                        let mut still_mounted = true;
                        if state
                            .try_write(|s| {
                                more = s.step(dt);
                                still_mounted = s.is_mounted();
                            })
                            .is_err()
                        {
                            disposed = true;
                            return;
                        }
                        if !still_mounted && mounted.try_peek() == Ok(true) {
                            let _ = mounted.try_set(false);
                        }
                        if !more {
                            let _ = anim_task.try_write(|slot| {
                                if slot.as_ref().is_some_and(|(g, _)| *g == my_gen) {
                                    slot.take();
                                }
                            });
                        }
                    });
                    let still_owner = anim_task
                        .try_with(|slot| slot.as_ref().is_some_and(|(g, _)| *g == my_gen))
                        .unwrap_or(false);
                    if disposed || !more || !still_owner {
                        break;
                    }
                }
                let _ = anim_task.try_write(|slot| {
                    if slot.as_ref().is_some_and(|(g, _)| *g == my_gen) {
                        slot.take();
                    }
                });
            });
            if let Some(t) = task {
                let _ = anim_task.try_write(|slot| *slot = Some((my_gen, t)));
            }
        }
    });

    OverlayMotionHandle {
        state,
        mounted,
        measured,
    }
}

/// Reactive placement context provided by anchored overlays (`Popover`, `Tooltip`, `HoverCard`)
/// so child arrows (`PopoverArrow`, `TooltipArrow`) align automatically without prop drilling.
#[derive(Clone, Copy)]
pub struct OverlayPlacementContext {
    /// Current resolved placement of the enclosing overlay, `None` while its content does not float. Arrows are not shown then.
    pub placement: CopyProp<Option<Placement>>,
    /// Optional resolved arrow offset `(arrow_x, arrow_y)` in overlay-local pixels.
    pub arrow_offset: CopyProp<Option<(Option<f32>, Option<f32>)>>,
}

/// Installs [`OverlayPlacementContext`] for descendants of an anchored overlay.
#[inline]
pub fn provide_overlay_placement(
    placement: CopyProp<Option<Placement>>,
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
