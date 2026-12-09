//! Opt-in [`nativeview_style::TypedStyle`] extension for declarative [`crate::Motion`]
//! transitions and entry-pose starting values (`feature = "style"`).

use std::any::Any;
use std::sync::Arc;

use nativeview_physics::{EasingCurve, SpringSpec};
use nativeview_store::{NodeId, Transaction};
use nativeview_style::{StyleExtension, TypedStyle};
use nativeview_tables::transform::Transform2D;

use crate::{write_transitions, Motion, MotionPose, TransitionProperty, TransitionSpec};

/// Default transition duration in milliseconds when no explicit duration or spring is set.
pub const DEFAULT_TRANSITION_DURATION_MS: u32 = 150;

/// Maximum number of [`TransitionSpec`] entries emitted by a single [`MotionStyleSpec`]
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
}

/// Declarative motion specification stored as a [`StyleExtension`] on [`TypedStyle`].
///
/// Lowers zero-alloc onto `NodeStore`'s [`Motion`] (`nv.motion`) table via [`write_transitions`]
/// while keeping `packages/core/style` free of any `nativeview-motion` dependency.
///
/// # Examples
///
/// ```rust
/// use nativeview_motion::{MotionStyleSpec, TransitionTarget, TypedStyleMotionExt};
/// use nativeview_style::TypedStyle;
///
/// let style = TypedStyle::new()
///     .transition_colors()
///     .duration_ms(200)
///     .ease_in_out();
/// let spec = style.motion_style().expect("motion extension attached");
/// assert_eq!(spec.target, Some(TransitionTarget::Colors));
/// assert_eq!(spec.duration_ms, Some(200));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MotionStyleSpec {
    /// Target property group (`None` = unset on this style layer).
    pub target: Option<TransitionTarget>,
    /// Explicit transition duration in milliseconds (`None` = [`DEFAULT_TRANSITION_DURATION_MS`],
    /// or the spring's settle duration when a spring easing is active).
    pub duration_ms: Option<u32>,
    /// Explicit transition start delay in milliseconds (`None` = `0`).
    pub delay_ms: Option<u32>,
    /// Timing curve (`None` = [`EasingCurve::EaseOut`]).
    pub easing: Option<EasingCurve>,
    /// Whether `prefers-reduced-motion` snaps transitions instantly (`None` = `true`).
    pub reduced_motion_instant: Option<bool>,
    /// Optional entry/mount starting opacity (`starting:opacity-*`, clamped to `0.0..=1.0`).
    pub starting_opacity: Option<f32>,
    /// Optional entry/mount starting uniform scale (`starting:scale-*`).
    pub starting_scale: Option<f32>,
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
    }

    /// Returns `true` when this spec declares any starting entry-pose channel.
    #[inline]
    pub const fn has_starting_pose(&self) -> bool {
        self.starting_opacity.is_some() || self.starting_scale.is_some()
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
    ///
    /// Uses [`Self::duration_ms`] when explicitly set, the spring's physical settle duration when
    /// [`Self::easing`] is a spring, or [`DEFAULT_TRANSITION_DURATION_MS`] otherwise.
    #[inline]
    pub fn effective_duration_ms(&self) -> u32 {
        if let Some(ms) = self.duration_ms {
            return ms;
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
            Some(ms) => ms,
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

    /// Builds a [`MotionPose`] from [`Self::starting_opacity`] and [`Self::starting_scale`] for
    /// [`crate::DeclarativeMotionHandle::trigger_enter`], or `None` when neither is configured.
    #[inline]
    pub fn starting_pose(&self) -> Option<MotionPose> {
        if !self.has_starting_pose() {
            return None;
        }
        let mut pose = MotionPose::new();
        if let Some(op) = self.starting_opacity {
            pose.opacity = Some(op);
        }
        if let Some(sc) = self.starting_scale {
            pose.transform = Some(Transform2D::scale(sc));
        }
        Some(pose)
    }

    /// Lowers this specification into stack-allocated [`TransitionSpec`] entries in `out`,
    /// returning the number of entries written (0 when transitions are suppressed or unset).
    pub fn write_specs(&self, out: &mut [TransitionSpec; MAX_STYLE_TRANSITIONS]) -> usize {
        if matches!(self.target, Some(TransitionTarget::None)) {
            return 0;
        }
        let duration = self.effective_duration_ms();
        let delay = self.effective_delay_ms();
        let easing = self.effective_easing();
        let instant = self.effective_reduced_motion_instant();

        let make = |prop: TransitionProperty| {
            TransitionSpec::new(prop, duration)
                .delay_ms(delay)
                .easing(easing)
                .reduced_motion_instant(instant)
        };

        let mut len = 0usize;
        let mut push_unique = |prop: TransitionProperty| {
            if !out[..len].iter().any(|s| s.property.matches(prop)) && len < MAX_STYLE_TRANSITIONS {
                out[len] = make(prop);
                len += 1;
            }
        };

        match self.target {
            Some(TransitionTarget::None) | None => {}
            Some(TransitionTarget::Colors) => {
                push_unique(TransitionProperty::BackgroundColor);
                push_unique(TransitionProperty::Color);
                push_unique(TransitionProperty::BorderColor);
            }
            Some(TransitionTarget::Transform) => {
                push_unique(TransitionProperty::Transform);
            }
            Some(TransitionTarget::Opacity) => {
                push_unique(TransitionProperty::Opacity);
            }
            Some(TransitionTarget::Layout) => {
                push_unique(TransitionProperty::Inset);
                push_unique(TransitionProperty::Width);
                push_unique(TransitionProperty::Height);
                push_unique(TransitionProperty::Padding);
                push_unique(TransitionProperty::Gap);
            }
            Some(TransitionTarget::All) => {
                push_unique(TransitionProperty::All);
            }
        }

        if self.starting_opacity.is_some() {
            push_unique(TransitionProperty::Opacity);
        }
        if self.starting_scale.is_some() {
            push_unique(TransitionProperty::Transform);
        }

        len
    }

    /// Returns `true` when `self` and `other` lower to the exact same [`TransitionSpec`] slice.
    fn resolved_specs_eq(&self, other: &Self) -> bool {
        let mut a = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
        let mut b = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
        let la = self.write_specs(&mut a);
        let lb = other.write_specs(&mut b);
        a[..la] == b[..lb]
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
            if let Some(t) = src.target {
                self.target = Some(t);
            }
            if let Some(d) = src.duration_ms {
                self.duration_ms = Some(d);
            }
            if let Some(d) = src.delay_ms {
                self.delay_ms = Some(d);
            }
            if let Some(e) = src.easing {
                self.easing = Some(e);
            }
            if let Some(r) = src.reduced_motion_instant {
                self.reduced_motion_instant = Some(r);
            }
            if let Some(op) = src.starting_opacity {
                self.starting_opacity = Some(op);
            }
            if let Some(sc) = src.starting_scale {
                self.starting_scale = Some(sc);
            }
        }
        !self.is_empty()
    }

    fn clear_color_channels(&mut self, _channels: u8) -> bool {
        // Fixed color overrides do not invalidate declarative motion transitions.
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
        if let Some(prev_spec) = prev.and_then(|p| p.as_any().downcast_ref::<Self>())
            && (prev_spec == self || prev_spec.resolved_specs_eq(self))
        {
            return;
        }
        let mut specs = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
        let len = self.write_specs(&mut specs);
        if len == 0 {
            if tx.store().has::<Motion>(node) {
                write_transitions(tx, node, &[]);
            }
            return;
        }
        write_transitions(tx, node, &specs[..len]);
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId, _override_color_channels: u8) {
        if tx.store().has::<Motion>(node) {
            write_transitions(tx, node, &[]);
        }
    }
}

/// Extension trait adding declarative transitions, timing curves, spring presets, and
/// `@starting-style` entry pose helpers onto [`nativeview_style::TypedStyle`].
///
/// # Examples
///
/// ```rust
/// use nativeview_motion::TypedStyleMotionExt;
/// use nativeview_style::TypedStyle;
///
/// let style = TypedStyle::new()
///     .transition_transform()
///     .spring_snappy()
///     .starting_opacity(0.0)
///     .starting_scale(0.95);
/// assert!(style.motion_style().is_some());
/// assert!(style.starting_pose().is_some());
/// ```
pub trait TypedStyleMotionExt: Sized {
    /// Read-only view of the attached [`MotionStyleSpec`], if any.
    fn motion_style(&self) -> Option<&MotionStyleSpec>;

    /// Builds a [`MotionPose`] from any configured `starting_*` channels on this style.
    fn starting_pose(&self) -> Option<MotionPose>;

    /// Transitions background, text, and border color channels (`transition-colors`).
    fn transition_colors(self) -> Self;

    /// Transitions 2D affine transforms (`transition-transform`).
    fn transition_transform(self) -> Self;

    /// Transitions layer opacity (`transition-opacity`).
    fn transition_opacity(self) -> Self;

    /// Transitions layout geometry (`Inset`, `Width`, `Height`, `Padding`, `Gap`).
    fn transition_layout(self) -> Self;

    /// Transitions all animatable properties (`transition-all`).
    fn transition_all(self) -> Self;

    /// Explicitly disables transitions (`transition-none`), clearing merged or prior transitions.
    fn transition_none(self) -> Self;

    /// Sets the transition duration in milliseconds.
    fn duration_ms(self, ms: u32) -> Self;

    /// Sets the transition start delay in milliseconds.
    fn delay_ms(self, ms: u32) -> Self;

    /// Uses a linear timing curve (`ease-linear`).
    fn ease_linear(self) -> Self;

    /// Uses a CSS `ease-in` timing curve (`ease-in`).
    fn ease_in(self) -> Self;

    /// Uses a CSS `ease-out` timing curve (`ease-out`).
    fn ease_out(self) -> Self;

    /// Uses a CSS `ease-in-out` timing curve (`ease-in-out`).
    fn ease_in_out(self) -> Self;

    /// Uses [`SpringSpec::snappy`] spring physics (`spring-snappy`).
    fn spring_snappy(self) -> Self;

    /// Uses [`SpringSpec::gentle`] spring physics (`spring-gentle`).
    fn spring_gentle(self) -> Self;

    /// Uses [`SpringSpec::bouncy`] spring physics (`spring-bouncy`).
    fn spring_bouncy(self) -> Self;

    /// Configures whether `prefers-reduced-motion` snaps transitions immediately (`true` by default).
    fn reduced_motion_instant(self, instant: bool) -> Self;

    /// Sets the entry/mount starting opacity (`starting:opacity-*`, clamped to `0.0..=1.0`).
    fn starting_opacity(self, opacity: f32) -> Self;

    /// Sets the entry/mount starting uniform scale (`starting:scale-*`).
    fn starting_scale(self, scale: f32) -> Self;
}

#[inline]
fn normalize_f32_zero(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

impl TypedStyleMotionExt for TypedStyle {
    #[inline]
    fn motion_style(&self) -> Option<&MotionStyleSpec> {
        self.extension::<MotionStyleSpec>()
    }

    #[inline]
    fn starting_pose(&self) -> Option<MotionPose> {
        self.motion_style().and_then(MotionStyleSpec::starting_pose)
    }

    #[inline]
    fn transition_colors(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Colors);
        self
    }

    #[inline]
    fn transition_transform(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Transform);
        self
    }

    #[inline]
    fn transition_opacity(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Opacity);
        self
    }

    #[inline]
    fn transition_layout(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::Layout);
        self
    }

    #[inline]
    fn transition_all(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::All);
        self
    }

    #[inline]
    fn transition_none(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().target = Some(TransitionTarget::None);
        self
    }

    #[inline]
    fn duration_ms(mut self, ms: u32) -> Self {
        self.extension_mut::<MotionStyleSpec>().duration_ms = Some(ms);
        self
    }

    #[inline]
    fn delay_ms(mut self, ms: u32) -> Self {
        self.extension_mut::<MotionStyleSpec>().delay_ms = Some(ms);
        self
    }

    #[inline]
    fn ease_linear(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().easing = Some(EasingCurve::Linear);
        self
    }

    #[inline]
    fn ease_in(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().easing = Some(EasingCurve::EaseIn);
        self
    }

    #[inline]
    fn ease_out(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().easing = Some(EasingCurve::EaseOut);
        self
    }

    #[inline]
    fn ease_in_out(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().easing = Some(EasingCurve::EaseInOut);
        self
    }

    #[inline]
    fn spring_snappy(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().easing =
            Some(EasingCurve::Spring(SpringSpec::snappy()));
        self
    }

    #[inline]
    fn spring_gentle(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().easing =
            Some(EasingCurve::Spring(SpringSpec::gentle()));
        self
    }

    #[inline]
    fn spring_bouncy(mut self) -> Self {
        self.extension_mut::<MotionStyleSpec>().easing =
            Some(EasingCurve::Spring(SpringSpec::bouncy()));
        self
    }

    #[inline]
    fn reduced_motion_instant(mut self, instant: bool) -> Self {
        self.extension_mut::<MotionStyleSpec>().reduced_motion_instant = Some(instant);
        self
    }

    #[inline]
    fn starting_opacity(mut self, opacity: f32) -> Self {
        if opacity.is_finite() {
            self.extension_mut::<MotionStyleSpec>().starting_opacity =
                Some(normalize_f32_zero(opacity.clamp(0.0, 1.0)));
        }
        self
    }

    #[inline]
    fn starting_scale(mut self, scale: f32) -> Self {
        if scale.is_finite() {
            self.extension_mut::<MotionStyleSpec>().starting_scale = Some(normalize_f32_zero(scale));
        }
        self
    }
}
