//! `MotionStyleSpec` keyframe animation preset (`animate-*`) builders, merge/override semantics,
//! equality, color-channel clearing, and `register_motion_style_hook` apply/clear delivery.

use std::sync::Mutex;

use nativeview_store::{ChangeSet, NodeId, NodeStore, Transaction};
use nativeview_style::{
    AnimationPreset, MotionStyleSpec, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT,
    StyleExtension, TransitionTarget, TypedStyle, register_motion_style_hook,
};
use nativeview_tables::tables::register_core_tables;

type Builder = fn(TypedStyle) -> TypedStyle;

const BUILDERS: [(Builder, AnimationPreset); 5] = [
    (TypedStyle::animate_none, AnimationPreset::None),
    (TypedStyle::animate_spin, AnimationPreset::Spin),
    (TypedStyle::animate_pulse, AnimationPreset::Pulse),
    (TypedStyle::animate_bounce, AnimationPreset::Bounce),
    (TypedStyle::animate_ping, AnimationPreset::Ping),
];

fn animation_of(s: &TypedStyle) -> Option<AnimationPreset> {
    s.motion_style().and_then(|m| m.animation)
}

#[test]
fn every_preset_builder_sets_only_the_animation_field() {
    assert_eq!(BUILDERS.len(), AnimationPreset::ALL.len());
    for (&(build, preset), &expected) in BUILDERS.iter().zip(AnimationPreset::ALL) {
        assert_eq!(
            preset, expected,
            "builder table must follow discriminant order"
        );
        let s = build(TypedStyle::new());
        let spec = *s
            .motion_style()
            .expect("animate_* attaches a MotionStyleSpec");
        assert_eq!(
            spec,
            MotionStyleSpec {
                animation: Some(preset),
                ..MotionStyleSpec::new()
            }
        );
        assert!(
            !spec.is_empty(),
            "{preset:?} alone must keep the spec alive"
        );
        assert!(!spec.has_starting_pose());
        assert_eq!(
            spec.target, None,
            "{preset:?} must not imply a transition target"
        );
        // Generic `animate(preset)` is identical to the named builder.
        assert_eq!(TypedStyle::new().animate(preset), s);
    }
    assert_eq!(
        AnimationPreset::ALL
            .iter()
            .map(|p| *p as u8)
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );
}

#[test]
fn later_builder_call_replaces_preset_and_keeps_transition_fields() {
    let s = TypedStyle::new()
        .transition_opacity()
        .duration_ms(300)
        .animate_spin()
        .starting_opacity(0.0)
        .animate_ping();
    let m = s.motion_style().expect("spec");
    assert_eq!(m.animation, Some(AnimationPreset::Ping));
    assert_eq!(m.target, Some(TransitionTarget::Opacity));
    assert_eq!(m.duration_ms, Some(300));
    assert_eq!(m.starting_opacity, Some(0.0));
}

#[test]
fn merge_animate_none_overrides_and_unset_layer_preserves_preset() {
    let spin = TypedStyle::new()
        .animate_spin()
        .transition_colors()
        .delay_ms(40);

    // `animate-none` on a later layer overrides the merged preset, like `transition-none`.
    let cleared = spin.clone().merged(&TypedStyle::new().animate_none());
    let m = cleared
        .motion_style()
        .expect("animate-none keeps an explicit spec");
    assert_eq!(m.animation, Some(AnimationPreset::None));
    assert_eq!(
        m.target,
        Some(TransitionTarget::Colors),
        "unrelated fields survive the override"
    );
    assert_eq!(m.delay_ms, Some(40));

    // A later layer without an animation leaves the earlier preset in place.
    let kept = spin.clone().merged(&TypedStyle::new().duration_ms(500));
    assert_eq!(animation_of(&kept), Some(AnimationPreset::Spin));
    assert_eq!(kept.motion_style().and_then(|m| m.duration_ms), Some(500));

    // A later layer with a different preset wins; merging into an empty style copies it.
    let swapped = spin.clone().merged(&TypedStyle::new().animate_bounce());
    assert_eq!(animation_of(&swapped), Some(AnimationPreset::Bounce));
    let from_empty = TypedStyle::new().merged(&TypedStyle::new().animate_pulse());
    assert_eq!(animation_of(&from_empty), Some(AnimationPreset::Pulse));

    // `animate-none` followed by a real preset re-enables animation.
    let reenabled = TypedStyle::new()
        .animate_none()
        .merged(&TypedStyle::new().animate_spin());
    assert_eq!(animation_of(&reenabled), Some(AnimationPreset::Spin));

    // In-place `merge` matches `merged`.
    let mut in_place = spin.clone();
    in_place.merge(&TypedStyle::new().animate_none());
    assert_eq!(in_place, cleared);
}

#[test]
fn style_and_extension_equality_distinguish_presets() {
    let spin = TypedStyle::new().animate_spin();
    assert_eq!(spin, TypedStyle::new().animate_spin());
    assert_ne!(spin, TypedStyle::new().animate_pulse());
    assert_ne!(spin, TypedStyle::new().animate_none());
    assert_ne!(spin, TypedStyle::new());
    // Unset vs explicit `animate-none` are different specs.
    assert_ne!(
        TypedStyle::new().animate_none(),
        TypedStyle::new().transition_none()
    );

    let a = MotionStyleSpec {
        animation: Some(AnimationPreset::Spin),
        ..MotionStyleSpec::new()
    };
    let b = MotionStyleSpec {
        animation: Some(AnimationPreset::Ping),
        ..MotionStyleSpec::new()
    };
    assert!(a.eq_ext(&a));
    assert!(!a.eq_ext(&b));
    assert!(!a.eq_ext(&MotionStyleSpec::new()));
}

#[test]
fn color_channel_clear_keeps_animation_only_specs() {
    let mut spec = MotionStyleSpec {
        animation: Some(AnimationPreset::Pulse),
        ..MotionStyleSpec::new()
    };
    assert!(spec.clear_color_channels(STYLE_COLOR_BG | STYLE_COLOR_TEXT | STYLE_COLOR_BORDER));
    assert_eq!(spec.animation, Some(AnimationPreset::Pulse));

    // A fixed color setter after `animate_*` must not drop the motion extension.
    let s = TypedStyle::new()
        .animate_bounce()
        .bg(nativeview_abi::ColorRgba::rgb(1, 2, 3));
    assert_eq!(animation_of(&s), Some(AnimationPreset::Bounce));

    assert!(MotionStyleSpec::new().is_empty());
    assert!(
        !MotionStyleSpec {
            animation: Some(AnimationPreset::None),
            ..MotionStyleSpec::new()
        }
        .is_empty()
    );
}

/// One hook call: `(node, "apply" | "clear", spec animation, previous spec animation)`.
type HookEntry = (
    NodeId,
    &'static str,
    Option<AnimationPreset>,
    Option<Option<AnimationPreset>>,
);

static HOOK_LOG: Mutex<Vec<HookEntry>> = Mutex::new(Vec::new());

fn record_apply(
    spec: &MotionStyleSpec,
    prev: Option<&MotionStyleSpec>,
    _tx: &mut Transaction<'_>,
    node: NodeId,
) {
    HOOK_LOG
        .lock()
        .expect("log")
        .push((node, "apply", spec.animation, prev.map(|p| p.animation)));
}

fn record_clear(spec: &MotionStyleSpec, _tx: &mut Transaction<'_>, node: NodeId) {
    HOOK_LOG
        .lock()
        .expect("log")
        .push((node, "clear", spec.animation, None));
}

#[test]
fn motion_hook_receives_animation_preset_on_apply_and_clear() {
    register_core_tables();
    register_motion_style_hook(record_apply, record_clear);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let spin = TypedStyle::new().animate_spin();
    let none = TypedStyle::new().animate_none();
    {
        let mut tx = store.tx();
        spin.apply_to_tx_with_prev(None, &mut tx, node, None);
        none.apply_to_tx_with_prev(Some(&spin), &mut tx, node, None);
        none.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }

    let log: Vec<_> = HOOK_LOG
        .lock()
        .expect("log")
        .iter()
        .filter(|(n, ..)| *n == node)
        .map(|&(_, kind, anim, prev)| (kind, anim, prev))
        .collect();
    assert_eq!(
        log,
        [
            ("apply", Some(AnimationPreset::Spin), None),
            (
                "apply",
                Some(AnimationPreset::None),
                Some(Some(AnimationPreset::Spin))
            ),
            ("clear", Some(AnimationPreset::None), None),
        ]
    );
}
