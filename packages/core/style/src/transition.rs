//! Pure-data declarative transition, `@starting-style` entry-pose, and keyframe animation preset
//! specification ([`MotionStyleSpec`]) stored as a [`StyleExtension`] on [`TypedStyle`].
//!
//! Keeps `packages/core/style` free of any dependency on `packages/modules/motion` while allowing
//! `tw!("transition-* duration-* delay-* ease-* starting:* animate-*")` and direct `TypedStyle`
//! builders to lower onto `NodeStore`'s `nv.motion` table via [`register_motion_style_hook`].

use crate::origins;
use std::any::Any;
use std::sync::{Arc, OnceLock};

use nativeview_abi::DurationMs;
use nativeview_physics::{EasingCurve, LinearCurve, LinearStop, SpringSpec};
use nativeview_store::{NodeId, RowPatch, TempResources, Transaction};

use crate::{PendingStylePatch, StyleExtension, TypedStyle};

/// Default transition duration in milliseconds when no explicit duration or spring is set.
pub const DEFAULT_TRANSITION_DURATION_MS: u32 = 150;

/// Maximum number of transition entries emitted by a single [`MotionStyleSpec`]
/// (5 layout properties + up to 2 starting-pose channels).
pub const MAX_STYLE_TRANSITIONS: usize = 7;

/// Property group targeted by declarative [`TypedStyle`] transitions.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransitionTarget {
    /// Explicitly disables transitions (`transition-none`), clearing inherited/merged transitions.
    None = 0,
    /// Background, foreground text, and border colors (`transition-colors`).
    Colors = 1,
    /// 2D affine transform (`transition-transform`).
    Transform = 2,
    /// Layer opacity (`transition-opacity`).
    Opacity = 3,
    /// Layout geometry (`Inset`, `Width`, `Height`, `Padding`, `Gap`) (`transition-layout`).
    Layout = 4,
    /// Every animatable property (`transition-all`).
    All = 5,
    /// Corner geometry: corner radii and corner shapes (`border_radius`, `corner_curve`, and the
    /// corners of a rect-like `border_shape`) (`transition-shape`).
    Shape = 6,
    /// `filter` and `backdrop-filter` lists (`transition-filter`).
    Filter = 7,
}

/// Built-in looping keyframe animation preset (Tailwind `animate-*`); keyframes are evaluated by
/// `nativeview-motion`.
pub use nativeview_tables::AnimationPreset;

/// Callback registered by `nativeview-motion` to apply a [`MotionStyleSpec`] onto `NodeStore`.
pub type MotionApplierFn =
    fn(&MotionStyleSpec, Option<&MotionStyleSpec>, &mut Transaction<'_>, NodeId);

/// Callback registered by `nativeview-motion` to clear a [`MotionStyleSpec`] from `NodeStore`.
pub type MotionClearerFn = fn(&MotionStyleSpec, &mut Transaction<'_>, NodeId);

/// Callback registered by `nativeview-motion` to lower a conditional [`MotionStyleSpec`] patch
/// (optionally merging against the base style's [`MotionStyleSpec`]) directly into `nv.motion`
/// [`RowPatch`] operations.
pub type MotionPatchLowerFn =
    fn(&MotionStyleSpec, Option<&MotionStyleSpec>, &mut RowPatch, &mut TempResources<'_>);

static MOTION_HOOK: OnceLock<(MotionApplierFn, MotionClearerFn)> = OnceLock::new();
static MOTION_PATCH_HOOK: OnceLock<MotionPatchLowerFn> = OnceLock::new();

/// Registers the runtime `nv.motion` table applier and clearer callbacks for [`MotionStyleSpec`].
///
/// Idempotent: subsequent calls after the first registration are no-ops. Invoked automatically
/// by `nativeview-motion` when initializing `DeclarativeMotionTickHook`, `MotionWebSystem`, or
/// `MotionDriver`.
#[inline]
pub fn register_motion_style_hook(apply: MotionApplierFn, clear: MotionClearerFn) {
    let _ = MOTION_HOOK.set((apply, clear));
}

/// Registers the runtime `nv.motion` conditional [`RowPatch`] lowerer for [`MotionStyleSpec`].
///
/// Idempotent: subsequent calls after the first registration are no-ops. Invoked automatically by
/// `nativeview_motion::register_motion_style_hook`.
#[inline]
pub fn register_motion_patch_hook(lower: MotionPatchLowerFn) {
    let _ = MOTION_PATCH_HOOK.set(lower);
}

/// Declarative motion specification stored as a [`StyleExtension`] on [`TypedStyle`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MotionStyleSpec {
    /// Target property group (`None` = unset on this style layer).
    pub target: Option<TransitionTarget>,
    /// Explicit transition duration in milliseconds (`None` = [`DEFAULT_TRANSITION_DURATION_MS`],
    /// or the spring's settle duration when a spring easing is active).
    pub duration_ms: Option<DurationMs>,
    /// Explicit transition start delay in milliseconds (`None` = `0`).
    pub delay_ms: Option<DurationMs>,
    /// Timing curve (`None` = [`EasingCurve::EaseOut`]).
    pub easing: Option<EasingCurve>,
    /// Whether `prefers-reduced-motion` snaps transitions instantly (`None` = `true`).
    pub reduced_motion_instant: Option<bool>,
    /// Optional entry/mount starting opacity (`starting:opacity-*`, clamped to `0.0..=1.0`).
    pub starting_opacity: Option<f32>,
    /// Optional entry/mount starting uniform scale (`starting:scale-*`).
    pub starting_scale: Option<f32>,
    /// Optional entry/mount starting horizontal translation in logical px (`starting:translate-x-*`).
    pub starting_translate_x: Option<f32>,
    /// Optional entry/mount starting vertical translation in logical px (`starting:translate-y-*`).
    pub starting_translate_y: Option<f32>,
    /// Built-in looping keyframe animation (`animate-*`). `Some(AnimationPreset::None)`
    /// (`animate-none`) overrides presets merged from earlier style layers; `None` = unset.
    pub animation: Option<AnimationPreset>,
}

impl MotionStyleSpec {
    /// Creates an empty [`MotionStyleSpec`] with all fields unset.
    #[inline]
    pub const fn new() -> Self {
        Self {
            target: None,
            duration_ms: None,
            delay_ms: None,
            easing: None,
            reduced_motion_instant: None,
            starting_opacity: None,
            starting_scale: None,
            starting_translate_x: None,
            starting_translate_y: None,
            animation: None,
        }
    }

    /// Returns `true` when every field is unset.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.target.is_none()
            && self.duration_ms.is_none()
            && self.delay_ms.is_none()
            && self.easing.is_none()
            && self.reduced_motion_instant.is_none()
            && self.starting_opacity.is_none()
            && self.starting_scale.is_none()
            && self.starting_translate_x.is_none()
            && self.starting_translate_y.is_none()
            && self.animation.is_none()
    }

    /// Returns `true` when this spec declares any starting entry-pose channel.
    #[inline]
    pub const fn has_starting_pose(&self) -> bool {
        self.starting_opacity.is_some()
            || self.starting_scale.is_some()
            || self.starting_translate_x.is_some()
            || self.starting_translate_y.is_some()
    }

    /// Returns `true` when this spec declares any starting transform channel (`scale`/`translate`).
    #[inline]
    pub const fn has_starting_transform(&self) -> bool {
        self.starting_scale.is_some()
            || self.starting_translate_x.is_some()
            || self.starting_translate_y.is_some()
    }

    /// Returns the effective [`EasingCurve`] (`EasingCurve::EaseOut` when unset).
    #[inline]
    pub const fn effective_easing(&self) -> EasingCurve {
        match self.easing {
            Some(e) => e,
            None => EasingCurve::EaseOut,
        }
    }

    /// Returns the effective transition duration in milliseconds.
    #[inline]
    pub fn effective_duration_ms(&self) -> u32 {
        if let Some(ms) = self.duration_ms {
            return ms.raw();
        }
        if let Some(EasingCurve::Spring(spring)) = self.easing {
            return (spring.settle_duration_s() * 1000.0).round() as u32;
        }
        DEFAULT_TRANSITION_DURATION_MS
    }

    /// Returns the effective delay in milliseconds (`0` when unset).
    #[inline]
    pub const fn effective_delay_ms(&self) -> u32 {
        match self.delay_ms {
            Some(ms) => ms.raw(),
            None => 0,
        }
    }

    /// Returns whether reduced motion snaps transitions instantly (`true` when unset).
    #[inline]
    pub const fn effective_reduced_motion_instant(&self) -> bool {
        match self.reduced_motion_instant {
            Some(v) => v,
            None => true,
        }
    }
}

impl StyleExtension for MotionStyleSpec {
    fn clone_arc(&self) -> Arc<dyn StyleExtension> {
        Arc::new(*self)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased TypedStyle extension equality check: runs only when both styles carry an extension"
    )]
    fn eq_ext(&self, other: &dyn StyleExtension) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| o == self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased TypedStyle extension merge: runs only when at least one side carries a motion spec"
    )]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, _overridden_channels: u8) -> bool {
        if let Some(src) = other.and_then(|o| o.as_any().downcast_ref::<Self>()) {
            if let Some(t) = src.target { self.target = Some(t); }
            if let Some(d) = src.duration_ms { self.duration_ms = Some(d); }
            if let Some(d) = src.delay_ms { self.delay_ms = Some(d); }
            if let Some(e) = src.easing { self.easing = Some(e); }
            if let Some(r) = src.reduced_motion_instant { self.reduced_motion_instant = Some(r); }
            if let Some(op) = src.starting_opacity { self.starting_opacity = Some(op); }
            if let Some(sc) = src.starting_scale { self.starting_scale = Some(sc); }
            if let Some(tx) = src.starting_translate_x { self.starting_translate_x = Some(tx); }
            if let Some(ty) = src.starting_translate_y { self.starting_translate_y = Some(ty); }
            if let Some(a) = src.animation { self.animation = Some(a); }
        }
        !self.is_empty()
    }

    fn clear_color_channels(&mut self, _channels: u8) -> bool {
        !self.is_empty()
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased TypedStyle diff against previous MotionStyleSpec on style commit"
    )]
    fn apply_to_tx(
        &self,
        prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        _override_color_channels: u8,
    ) {
        if let Some((apply, _)) = MOTION_HOOK.get() {
            let prev_spec = prev.and_then(|p| p.as_any().downcast_ref::<Self>());
            apply(self, prev_spec, tx, node);
        }
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId, _override_color_channels: u8) {
        if let Some((_, clear)) = MOTION_HOOK.get() {
            clear(self, tx, node);
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased conditional MotionStyleSpec patch lowering: runs only when a rule stages motion"
    )]
    fn lower_into_patch(
        &self,
        base: Option<&dyn StyleExtension>,
        patch: &mut RowPatch,
        scope: &mut TempResources<'_>,
    ) {
        if let Some(lower) = MOTION_PATCH_HOOK.get() {
            let base_spec = base.and_then(|b| b.as_any().downcast_ref::<Self>());
            lower(self, base_spec, patch, scope);
        } else if !self.is_empty() {
            #[cfg(debug_assertions)]
            {
                use std::sync::atomic::{AtomicBool, Ordering};
                static WARNED: AtomicBool = AtomicBool::new(false);
                if !WARNED.swap(true, Ordering::Relaxed) {
                    eprintln!(
                        "nativeview-style: conditional motion utility lowered without `nativeview-motion` hook registered; call `nativeview_motion::register_motion_style_hook()` or install `MotionDriver`/`MotionWebSystem`/`DeclarativeMotionTickHook`."
                    );
                }
            }
        }
    }
}

#[inline]
fn normalize_f32_zero(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

macro_rules! impl_motion_builders {
    ($ty:ident) => {
        #[origins(writes)]
        impl $ty {
            /// Read-only view of the attached [`MotionStyleSpec`], if any.
            #[inline]
            pub fn motion_style(&self) -> Option<&MotionStyleSpec> {
                self.extension::<MotionStyleSpec>()
            }

            /// Transitions background, text, and border color channels (`transition-colors`).
            #[inline]
            pub fn transition_colors(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Colors);
                self
            }

            /// Transitions 2D affine transforms (`transition-transform`).
            #[inline]
            pub fn transition_transform(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Transform);
                self
            }

            /// Transitions layer opacity (`transition-opacity`).
            #[inline]
            pub fn transition_opacity(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Opacity);
                self
            }

            /// Transitions layout geometry (`Inset`, `Width`, `Height`, `Padding`, `Gap`).
            #[inline]
            pub fn transition_layout(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Layout);
                self
            }

            /// Transitions corner radii and corner shapes (`transition-shape`).
            #[inline]
            pub fn transition_shape(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Shape);
                self
            }

            /// Transitions the `filter` and `backdrop-filter` lists (`transition-filter`).
            #[inline]
            pub fn transition_filter(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Filter);
                self
            }

            /// Transitions all animatable properties (`transition-all`).
            #[inline]
            pub fn transition_all(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::All);
                self
            }

            /// Explicitly disables transitions (`transition-none`).
            #[inline]
            pub fn transition_none(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::None);
                self
            }

            /// Sets the transition duration in milliseconds (`duration-*`).
            #[inline]
            pub fn duration_ms(mut self, ms: u32) -> Self {
                self.extension_mut::<MotionStyleSpec>().duration_ms = Some(DurationMs(ms));
                self
            }

            /// Sets the transition start delay in milliseconds (`delay-*`).
            #[inline]
            pub fn delay_ms(mut self, ms: u32) -> Self {
                self.extension_mut::<MotionStyleSpec>().delay_ms = Some(DurationMs(ms));
                self
            }

            /// Uses a linear timing curve (`ease-linear`).
            #[inline]
            pub fn ease_linear(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing = Some(EasingCurve::Linear);
                self
            }

            /// Uses a CSS `ease-in` timing curve (`ease-in`).
            #[inline]
            pub fn ease_in(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing = Some(EasingCurve::EaseIn);
                self
            }

            /// Uses a CSS `ease-out` timing curve (`ease-out`).
            #[inline]
            pub fn ease_out(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing = Some(EasingCurve::EaseOut);
                self
            }

            /// Uses a CSS `ease-in-out` timing curve (`ease-in-out`).
            #[inline]
            pub fn ease_in_out(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing = Some(EasingCurve::EaseInOut);
                self
            }

            /// Uses a custom cubic-bezier timing curve (`ease-[cubic-bezier(x1,y1,x2,y2)]`).
            #[inline]
            pub fn ease_cubic_bezier(mut self, x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing =
                    Some(EasingCurve::CubicBezier(x1, y1, x2, y2).sanitized());
                self
            }

            /// Uses a custom CSS `linear(...)` timing curve from dynamic control points.
            #[inline]
            pub fn ease_linear_stops(self, stops: impl AsRef<[LinearStop]>) -> Self {
                self.set_linear_curve(LinearCurve::intern(stops.as_ref()))
            }

            /// Uses a custom CSS `linear(...)` timing curve from a `'static` stop slice
            /// (zero heap allocations and zero locks when emitted by `tw!`).
            #[inline]
            pub fn ease_linear_stops_static(self, stops: &'static [LinearStop]) -> Self {
                self.set_linear_curve(LinearCurve::from_static(stops).sanitized())
            }

            #[inline]
            fn set_linear_curve(mut self, curve: LinearCurve) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing =
                    Some(EasingCurve::LinearStops(curve));
                self
            }

            /// Uses [`SpringSpec::snappy`] spring physics (`spring-snappy`).
            #[inline]
            pub fn spring_snappy(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing =
                    Some(EasingCurve::Spring(SpringSpec::snappy()));
                self
            }

            /// Uses [`SpringSpec::gentle`] spring physics (`spring-gentle`).
            #[inline]
            pub fn spring_gentle(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing =
                    Some(EasingCurve::Spring(SpringSpec::gentle()));
                self
            }

            /// Uses [`SpringSpec::bouncy`] spring physics (`spring-bouncy`).
            #[inline]
            pub fn spring_bouncy(mut self) -> Self {
                self.extension_mut::<MotionStyleSpec>().easing =
                    Some(EasingCurve::Spring(SpringSpec::bouncy()));
                self
            }

            /// Configures whether `prefers-reduced-motion` snaps transitions immediately.
            #[inline]
            pub fn reduced_motion_instant(mut self, instant: bool) -> Self {
                self.extension_mut::<MotionStyleSpec>().reduced_motion_instant = Some(instant);
                self
            }

            /// Sets the built-in keyframe animation preset (`animate-*`).
            #[inline]
            pub fn animate_preset(mut self, preset: AnimationPreset) -> Self {
                self.extension_mut::<MotionStyleSpec>().animation = Some(preset);
                self
            }

            /// Explicitly disables keyframe animation (`animate-none`).
            #[inline]
            pub fn animate_none(self) -> Self {
                self.animate_preset(AnimationPreset::None)
            }

            /// Rotates `360deg` per second, linear, infinite (`animate-spin`).
            #[inline]
            pub fn animate_spin(self) -> Self {
                self.animate_preset(AnimationPreset::Spin)
            }

            /// Pulses opacity `1 -> 0.5 -> 1` every 2 s, infinite (`animate-pulse`).
            #[inline]
            pub fn animate_pulse(self) -> Self {
                self.animate_preset(AnimationPreset::Pulse)
            }

            /// Bounces vertically by `-25%` of the node height every second (`animate-bounce`).
            #[inline]
            pub fn animate_bounce(self) -> Self {
                self.animate_preset(AnimationPreset::Bounce)
            }

            /// Scales to `2x` while fading out every second, infinite (`animate-ping`).
            #[inline]
            pub fn animate_ping(self) -> Self {
                self.animate_preset(AnimationPreset::Ping)
            }
        }
    };
}

impl_motion_builders!(TypedStyle);
impl_motion_builders!(PendingStylePatch);

#[origins(writes)]
impl TypedStyle {
    /// Sets the entry/mount starting opacity (`starting:opacity-*`, clamped to `0.0..=1.0`).
    #[inline]
    pub fn starting_opacity(mut self, opacity: f32) -> Self {
        if opacity.is_finite() {
            self.extension_mut::<MotionStyleSpec>().starting_opacity =
                Some(normalize_f32_zero(opacity.clamp(0.0, 1.0)));
        }
        self
    }

    /// Sets the entry/mount starting uniform scale (`starting:scale-*`).
    #[inline]
    pub fn starting_scale(mut self, scale: f32) -> Self {
        if scale.is_finite() {
            self.extension_mut::<MotionStyleSpec>().starting_scale = Some(normalize_f32_zero(scale));
        }
        self
    }

    /// Sets the entry/mount starting horizontal translation in logical px (`starting:translate-x-*`).
    #[inline]
    pub fn starting_translate_x(mut self, px: f32) -> Self {
        if px.is_finite() {
            self.extension_mut::<MotionStyleSpec>().starting_translate_x =
                Some(normalize_f32_zero(Self::sanitize(px)));
        }
        self
    }

    /// Sets the entry/mount starting vertical translation in logical px (`starting:translate-y-*`).
    #[inline]
    pub fn starting_translate_y(mut self, px: f32) -> Self {
        if px.is_finite() {
            self.extension_mut::<MotionStyleSpec>().starting_translate_y =
                Some(normalize_f32_zero(Self::sanitize(px)));
        }
        self
    }
}
