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
color and 2D transform interpolation, the published [`Motion`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Motion) (`nv.motion`) table with its flat
[`Transitions`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Transitions) resource, and the zero-allocation [`DeclarativeMotionTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionTickHook) driver for
native hosts (`nativeview-motion-web` compiles transitions to CSS; `nativeview-motion-skia` and
native shells drive them via `SurfaceRuntime`).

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

## Key Types & Modules

- [`Motion`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Motion) (`nv.motion`), [`Transitions`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Transitions), [`TransitionSpec`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=TransitionSpec), & [`TransitionProperty`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=TransitionProperty) —
  declarative transitions published through `NodeStore` (7 `u32` words per spec).
- [`MotionClock`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionClock), [`MotionTrack`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionTrack), [`TimedTransition`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=TimedTransition), & [`MotionKey`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionKey) — zero-idle-CPU sorted
  animation slab with mid-flight velocity-preserving retargeting.
- [`SpringSpec`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SpringSpec), [`SpringState`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SpringState), [`EasingCurve`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=EasingCurve), & [`MotionPreference`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionPreference) — closed-form spring
  and cubic-bezier/step easing with `prefers-reduced-motion` support.
- [`DeclarativeMotionTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionTickHook), [`DeclarativeMotionHandle`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionHandle), [`MotionPose`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionPose), &
  [`MotionRuntimeTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionRuntimeTickHook) — `FrameTickHook` adapters for `SurfaceRuntime`.
- [`engine`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=engine) — the channel state machine shared by [`DeclarativeMotionTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionTickHook) and the Skia
  `MotionDriver`: [`engine::NodeChannels`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=engine::NodeChannels) (colors, radius, opacity, transform) and
  [`engine::RectChannels`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=engine::RectChannels) (anchored layout rect), keeping spring velocity across retargets.
- [`c_api`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=c_api) — C-ABI vtable entry points for native host shells.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
