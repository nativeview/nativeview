//! Integration between [`nativeview_style::MotionStyleSpec`] and [`crate::Motion`] (`nv.motion`)
//! word tables (`feature = "style"`).
//!
//! Pure-data [`MotionStyleSpec`] and [`TransitionTarget`] live in `nativeview-style` so `tw!` and
//! `TypedStyle` lower directly with zero duplicate types and zero module dependencies; this module
//! registers the zero-alloc `nv.motion` table writer hook (transitions, `animate-*` presets as
//! [`crate::Animations`], and `starting:*` as the [`crate::StartingPose`] mount entry) and
//! provides [`TypedStyleMotionExt`] (`starting_pose`), [`write_motion_specs`], and
//! [`preset_animation`].

use nativeview_store::{NodeId, NvTable, ResourceId, RowPatch, TempResources, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::transform::Transform2D;

pub use nativeview_style::{
    AnimationPreset, MotionStyleSpec, TransitionTarget, DEFAULT_TRANSITION_DURATION_MS,
    MAX_STYLE_TRANSITIONS,
};

use crate::{
    write_animations, write_starting_pose, write_transitions, AnimationSpec, Animations, Motion,
    MotionPose, TransitionProperty, TransitionSpec, Transitions,
};

/// Registers the `nv.motion` [`nativeview_style::MotionStyleSpec`] applier/clearer and
/// conditional [`RowPatch`] lowerer hooks on `nativeview-style`, and ensures `Motion` is
/// registered in the table registry.
///
/// Idempotent and fast after the first call. Invoked automatically by
/// [`crate::DeclarativeMotionTickHook::new`], `MotionWebSystem::new`, and `MotionDriver::new`.
#[inline]
pub fn register_motion_style_hook() {
    let _ = Motion::slot();
    nativeview_style::register_motion_style_hook(apply_motion_style, clear_motion_style);
    nativeview_style::register_motion_patch_hook(lower_motion_patch);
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
        Some(TransitionTarget::Shape) => {
            push_unique(TransitionProperty::BorderRadius);
            push_unique(TransitionProperty::CornerShape);
        }
        Some(TransitionTarget::Filter) => {
            push_unique(TransitionProperty::Filter);
            push_unique(TransitionProperty::BackdropFilter);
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

/// The `animate-*` preset as an [`AnimationSpec`] (`None` for `animate-none`).
pub fn preset_animation(preset: AnimationPreset) -> Option<AnimationSpec> {
    match preset {
        AnimationPreset::None => None,
        AnimationPreset::Spin => Some(AnimationSpec::spin()),
        AnimationPreset::Pulse => Some(AnimationSpec::pulse()),
        AnimationPreset::Bounce => Some(AnimationSpec::bounce()),
        AnimationPreset::Ping => Some(AnimationSpec::ping()),
    }
}

/// The `nv.motion` fields a [`MotionStyleSpec`] lowers to.
#[derive(PartialEq)]
struct Lowered {
    transitions: [TransitionSpec; MAX_STYLE_TRANSITIONS],
    transition_count: usize,
    animation: Option<AnimationPreset>,
    starting_pose: Option<MotionPose>,
}

impl Lowered {
    fn of(spec: Option<&MotionStyleSpec>) -> Self {
        let mut transitions = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
        let transition_count = spec.map_or(0, |s| write_motion_specs(s, &mut transitions));
        Self {
            transitions,
            transition_count,
            animation: spec.and_then(|s| s.animation).filter(|&p| p != AnimationPreset::None),
            starting_pose: spec.and_then(starting_pose_of),
        }
    }

    #[inline]
    fn transitions(&self) -> &[TransitionSpec] {
        &self.transitions[..self.transition_count]
    }
}

/// Writes every `nv.motion` field whose lowered value differs between `prev` and `next`, so a
/// style never clobbers fields it does not set (e.g. animations attached by `NodeMotionExt`).
/// `clear` forces the explicitly disabled fields (`transition-none`, `animate-none`) to be
/// written even when `prev` did not set them.
fn write_lowered(prev: &Lowered, next: &Lowered, clear: Disabled, tx: &mut Transaction<'_>, node: NodeId) {
    if clear.transitions || prev.transitions() != next.transitions() {
        write_transitions(tx, node, next.transitions());
    }
    if clear.animations || prev.animation != next.animation {
        let spec = next.animation.and_then(preset_animation);
        write_animations(tx, node, spec.as_slice());
    }
    if prev.starting_pose != next.starting_pose {
        write_starting_pose(tx, node, next.starting_pose);
    }
}

/// `nv.motion` fields a style explicitly disables (`transition-none`, `animate-none`) and that
/// the node currently carries.
#[derive(Clone, Copy, Default)]
struct Disabled {
    transitions: bool,
    animations: bool,
}

impl Disabled {
    fn of(spec: &MotionStyleSpec, tx: &Transaction<'_>, node: NodeId) -> Self {
        let Some(row) = tx.store().try_row::<Motion>(node) else {
            return Self::default();
        };
        Self {
            transitions: matches!(spec.target, Some(TransitionTarget::None)) && !row.transitions().is_none(),
            animations: matches!(spec.animation, Some(AnimationPreset::None)) && !row.animations().is_none(),
        }
    }
}

fn apply_motion_style(
    spec: &MotionStyleSpec,
    prev: Option<&MotionStyleSpec>,
    tx: &mut Transaction<'_>,
    node: NodeId,
) {
    if prev == Some(spec) {
        return;
    }
    let clear = Disabled::of(spec, tx, node);
    write_lowered(&Lowered::of(prev), &Lowered::of(Some(spec)), clear, tx, node);
}

fn clear_motion_style(spec: &MotionStyleSpec, tx: &mut Transaction<'_>, node: NodeId) {
    if tx.store().has::<Motion>(node) {
        write_lowered(&Lowered::of(Some(spec)), &Lowered::of(None), Disabled::default(), tx, node);
    }
}

fn lower_motion_patch(
    spec: &MotionStyleSpec,
    base: Option<&MotionStyleSpec>,
    patch: &mut RowPatch,
    scope: &mut TempResources<'_>,
) {
    if matches!(spec.target, Some(TransitionTarget::None)) {
        patch.set_res_id(Motion::TRANSITIONS, ResourceId::NONE);
    } else if spec.target.is_some()
        || spec.duration_ms.is_some()
        || spec.delay_ms.is_some()
        || spec.easing.is_some()
        || spec.reduced_motion_instant.is_some()
    {
        let mut merged = base.copied().unwrap_or_default();
        // Mount-only `@starting-style` channels never bleed into conditional patches.
        merged.starting_opacity = None;
        merged.starting_scale = None;
        merged.starting_translate_x = None;
        merged.starting_translate_y = None;
        if let Some(t) = spec.target { merged.target = Some(t); }
        if let Some(d) = spec.duration_ms { merged.duration_ms = Some(d); }
        if let Some(d) = spec.delay_ms { merged.delay_ms = Some(d); }
        if let Some(e) = spec.easing { merged.easing = Some(e); }
        if let Some(r) = spec.reduced_motion_instant { merged.reduced_motion_instant = Some(r); }
        let mut buf = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
        let len = write_motion_specs(&merged, &mut buf);
        if len > 0 {
            let rid = scope.intern(&Transitions::new(&buf[..len]));
            patch.set_res_id(Motion::TRANSITIONS, rid);
        }
    }
    if let Some(preset) = spec.animation {
        let rid = match preset_animation(preset) {
            Some(anim) => scope.intern(&Animations::new([anim])),
            None => ResourceId::NONE,
        };
        patch.set_res_id(Motion::ANIMATIONS, rid);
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
