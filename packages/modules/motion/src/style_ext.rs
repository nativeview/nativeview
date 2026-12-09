//! Integration between [`nativeview_style::MotionStyleSpec`] and [`crate::Motion`] (`nv.motion`)
//! word tables (`feature = "style"`).
//!
//! Pure-data [`MotionStyleSpec`] and [`TransitionTarget`] live in `nativeview-style` so `tw!` and
//! `TypedStyle` lower directly with zero duplicate types and zero module dependencies; this module
//! registers the zero-alloc `nv.motion` table writer hook and provides [`TypedStyleMotionExt`]
//! (`starting_pose`) + [`write_motion_specs`].

use nativeview_store::{NodeId, NvTable, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::transform::Transform2D;

pub use nativeview_style::{
    MotionStyleSpec, TransitionTarget, DEFAULT_TRANSITION_DURATION_MS, MAX_STYLE_TRANSITIONS,
};

use crate::{write_transitions, Motion, MotionPose, TransitionProperty, TransitionSpec};

/// Registers the `nv.motion` [`nativeview_style::MotionStyleSpec`] applier/clearer hook on
/// `nativeview-style` and ensures `Motion` is registered in the table registry.
///
/// Idempotent and fast after the first call. Invoked automatically by
/// [`crate::DeclarativeMotionTickHook::new`], `MotionWebSystem::new`, and `MotionDriver::new`.
#[inline]
pub fn register_motion_style_hook() {
    let _ = Motion::slot();
    nativeview_style::register_motion_style_hook(apply_motion_style, clear_motion_style);
}

/// Builds a [`MotionPose`] from `spec`'s `starting_*` channels (`opacity`, `scale`,
/// `translate_x`, `translate_y`) for [`crate::DeclarativeMotionHandle::trigger_enter`], or `None`
/// when no starting-pose channels are configured.
#[inline]
pub fn starting_pose_of(spec: &MotionStyleSpec) -> Option<MotionPose> {
    if !spec.has_starting_pose() {
        return None;
    }
    let mut pose = MotionPose::new();
    if let Some(op) = spec.starting_opacity {
        pose.opacity = Some(op);
    }
    if spec.has_starting_transform() {
        let sc = spec.starting_scale.unwrap_or(1.0);
        pose.transform = Some(Transform2D {
            translate_x: spec.starting_translate_x.unwrap_or(0.0),
            translate_y: spec.starting_translate_y.unwrap_or(0.0),
            scale_x: sc,
            scale_y: sc,
            ..Transform2D::IDENTITY
        });
    }
    Some(pose)
}

/// Lowers `spec` into stack-allocated [`TransitionSpec`] entries in `out`, returning the number of
/// entries written (0 when transitions are suppressed or unset).
pub fn write_motion_specs(
    spec: &MotionStyleSpec,
    out: &mut [TransitionSpec; MAX_STYLE_TRANSITIONS],
) -> usize {
    if matches!(spec.target, Some(TransitionTarget::None)) {
        return 0;
    }
    let duration = spec.effective_duration_ms();
    let delay = spec.effective_delay_ms();
    let easing = spec.effective_easing();
    let instant = spec.effective_reduced_motion_instant();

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

    match spec.target {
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

    if spec.starting_opacity.is_some() {
        push_unique(TransitionProperty::Opacity);
    }
    if spec.has_starting_transform() {
        push_unique(TransitionProperty::Transform);
    }

    len
}

fn resolved_specs_eq(a_spec: &MotionStyleSpec, b_spec: &MotionStyleSpec) -> bool {
    let mut a = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
    let mut b = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
    let la = write_motion_specs(a_spec, &mut a);
    let lb = write_motion_specs(b_spec, &mut b);
    a[..la] == b[..lb]
}

fn apply_motion_style(
    spec: &MotionStyleSpec,
    prev: Option<&MotionStyleSpec>,
    tx: &mut Transaction<'_>,
    node: NodeId,
) {
    if let Some(prev_spec) = prev
        && (prev_spec == spec || resolved_specs_eq(prev_spec, spec))
    {
        return;
    }
    let mut specs = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
    let len = write_motion_specs(spec, &mut specs);
    if len == 0 {
        if tx.store().has::<Motion>(node) {
            write_transitions(tx, node, &[]);
        }
        return;
    }
    write_transitions(tx, node, &specs[..len]);
}

fn clear_motion_style(_spec: &MotionStyleSpec, tx: &mut Transaction<'_>, node: NodeId) {
    if tx.store().has::<Motion>(node) {
        write_transitions(tx, node, &[]);
    }
}

/// Extension trait adding [`MotionPose`] extraction from [`nativeview_style::TypedStyle`]'s
/// [`MotionStyleSpec`].
///
/// Transition/easing/starting-pose builders (`transition_colors`, `duration_ms`, `delay_ms`,
/// `ease_*`, `spring_*`, `starting_opacity`, `starting_scale`, `starting_translate_x`,
/// `starting_translate_y`) are inherent methods on [`TypedStyle`].
pub trait TypedStyleMotionExt: Sized {
    /// Builds a [`MotionPose`] from any configured `starting_*` channels on this style.
    fn starting_pose(&self) -> Option<MotionPose>;
}

impl TypedStyleMotionExt for TypedStyle {
    #[inline]
    fn starting_pose(&self) -> Option<MotionPose> {
        self.motion_style().and_then(starting_pose_of)
    }
}
