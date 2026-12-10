<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-motion`

[![crates.io](https://img.shields.io/crates/v/nativeview-motion.svg)](https://crates.io/crates/nativeview-motion)
[![docs.rs](https://docs.rs/nativeview-motion/badge.svg)](https://docs.rs/nativeview-motion)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-motion) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/motion)

Physics-driven springs, eased transitions, and declarative animations (`nv.motion`) for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-motion` is a pure-spec capability module with zero backend or platform dependencies.
It provides closed-form spring physics ([`SpringSpec`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SpringSpec) / [`SpringState`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SpringState)), time-driven eased
transitions ([`TimedTransition`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=TimedTransition)), the zero-idle-CPU [`MotionClock`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionClock) track slab, premultiplied
color and 2D transform interpolation, and the published [`Motion`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Motion) (`nv.motion`) table with its
flat resources: [`Transitions`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Transitions) (CSS `transition`), [`Animations`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Animations) (CSS `@keyframes` +
`animation`), [`StartingPose`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=StartingPose) (CSS `@starting-style`), and [`ScrollAnimations`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=ScrollAnimations). The
zero-allocation [`DeclarativeMotionTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionTickHook) plays them on native hosts through
`SurfaceRuntime`, `nativeview-motion-skia` on Skia, and `nativeview-motion-web` compiles them
to CSS.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-motion-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-motion-light.svg">
  <img alt="nativeview-motion Declarative Spring and Compositor Tracks" src="https://nativeview.org/assets/docs/module-motion-light.svg">
</picture>

## Quick Start

Drive an interruptible spring track on [`MotionClock`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionClock) and author declarative [`Motion`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Motion)
transitions into a `NodeStore`:

```rust
use nativeview_motion::{
    write_transitions, MotionClock, MotionKey, SpringSpec, TransitionProperty, TransitionSpec,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

// 1. Run an interruptible closed-form spring on MotionClock.
let mut clock = MotionClock::new();
let key = MotionKey::named("card_scale");
clock.animate_spring(key, SpringSpec::snappy(), 0.9, 1.0);
assert!(clock.has_active_animations());

for _ in 0..120 {
    clock.tick(1.0 / 60.0);
}
assert!(!clock.has_active_animations());
assert!((clock.value(&key).unwrap() - 1.0).abs() < 1e-3);

// 2. Attach declarative transitions onto a NodeStore node (`nv.motion`).
let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);
write_transitions(
    &mut tx,
    node,
    &[TransitionSpec::new(TransitionProperty::Opacity, 180)],
);
tx.commit_into(&mut ChangeSet::default());
```

Play a keyframe animation and enter from a starting pose when the node is created:

```rust
use nativeview_motion::{
    write_animations, write_starting_pose, write_transitions, AnimationSpec, MotionPose,
    TransitionSpec,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let spinner = tx.create();
let card = tx.create();
tx.set_children(NodeId::ROOT, &[spinner, card]);
write_animations(&mut tx, spinner, &[AnimationSpec::spin()]);
write_transitions(&mut tx, card, &[TransitionSpec::all(200)]);
write_starting_pose(&mut tx, card, Some(MotionPose::new().opacity(0.0)));
tx.commit_into(&mut ChangeSet::default());
```

With `feature = "style"`, `tw!("animate-spin")` / `TypedStyle::animate_spin()` and
`starting:*` utilities lower to the same fields; with `feature = "view"`, `view_ext::NodeMotionExt`
adds `.transition(...)`, `.spring_transition(...)`, `.animate(...)`, `.starting_pose(...)`,
and `.scroll_animation(...)` to `nativeview_view::Node`.

## Key Types & Modules

- [`Motion`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Motion) (`nv.motion`), [`Transitions`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Transitions), [`TransitionSpec`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=TransitionSpec), & [`TransitionProperty`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=TransitionProperty) —
  declarative transitions published through `NodeStore` (7 `u32` words per spec).
- [`AnimationSpec`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=AnimationSpec), [`KeyframeStep`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=KeyframeStep), [`Animations`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Animations), [`AnimationTiming`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=AnimationTiming), &
  [`evaluate_animation`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=evaluate_animation) — `@keyframes` with delay, fractional or infinite iteration counts,
  direction, fill mode, play state, per-step easing, percent translations, and a
  [`ReducedMotionBehavior`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=ReducedMotionBehavior) (`InstantEnd`, `Pause`, `FadeOnly`, `Keep`). Built-in presets:
  [`AnimationSpec::spin`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=AnimationSpec%3A%3Aspin), [`AnimationSpec::pulse`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=AnimationSpec%3A%3Apulse), [`AnimationSpec::bounce`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=AnimationSpec%3A%3Abounce),
  [`AnimationSpec::ping`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=AnimationSpec%3A%3Aping). Replacing an animation restarts it only when its `id` changes.
- [`StartingPose`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=StartingPose) & [`MotionPose`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionPose) — a node created with a starting pose shows it on its first
  frame and transitions to its authored values under its [`Transitions`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Transitions).
- [`MotionClock`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionClock), [`MotionTrack`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionTrack), [`TimedTransition`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=TimedTransition), & [`MotionKey`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionKey) — zero-idle-CPU sorted
  animation slab with mid-flight velocity-preserving retargeting.
- [`SpringSpec`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SpringSpec), [`SpringState`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SpringState), [`EasingCurve`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=EasingCurve), & [`MotionPreference`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionPreference) — closed-form spring
  and cubic-bezier/step easing with `prefers-reduced-motion` support.
- [`DeclarativeMotionTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionTickHook), [`DeclarativeMotionHandle`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionHandle), & [`MotionRuntimeTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionRuntimeTickHook) —
  `FrameTickHook` adapters for `SurfaceRuntime`.
- [`engine`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=engine) — the channel state machine shared by [`DeclarativeMotionTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionTickHook) and the Skia
  `MotionDriver`: [`engine::NodeChannels`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=engine%3A%3ANodeChannels) (colors, radius, opacity, transform),
  [`engine::RectChannels`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=engine%3A%3ARectChannels) (anchored layout rect), and [`engine::KeyframePlayer`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=engine%3A%3AKeyframePlayer)
  (`@keyframes` clocks), keeping spring velocity across retargets and allocating nothing per
  frame.
- [`value`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=value) — zero-rerender [`MotionValue`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionValue)s: Reanimated-style composable animations
  (`with_spring`, `with_timing`, `with_decay`, `with_delay`, `with_sequence`, `with_repeat`,
  `with_clamp`), `interpolate` / `interpolate_color`, spring followers, velocities, and direct
  node-channel bindings published by [`MotionValueTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionValueTickHook).
- [`drag`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=drag) — gesture-driven physics: [`DragConfig`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DragConfig) / [`DragController`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DragController) move motion values
  with rubber-band bounds, momentum, and snap points; with feature `gestures`,
  `DragController::handle_pan` takes `nativeview-gestures` pan events and
  `EdgeSwipeScrubController` scrubs a shared-element flight from an edge swipe; with `view` +
  `gestures`, `.drag(..)` / `.edge_swipe_scrub(..)` attach them to a node.
- [`choreography`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=choreography) — [`stagger`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=stagger) delays and [`Timeline`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Timeline) schedules over motion values.
- [`c_api`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=c_api) — C-ABI vtable entry points for native host shells.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
