<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-motion`

[![crates.io](https://img.shields.io/crates/v/nativeview-motion.svg)](https://crates.io/crates/nativeview-motion)
[![docs.rs](https://docs.rs/nativeview-motion/badge.svg)](https://docs.rs/nativeview-motion)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/motion) · [API Reference](https://docs.rs/nativeview-motion) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/motion)

Physics-driven springs, declarative transitions, `@keyframes`, `Presence` enter/exit
orchestration, FLIP layout and shared-element projection, and zero-rerender `MotionValue`
animations (`nv.motion`) for [Native View Engine](https://docs.rs/nativeview).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-motion-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-motion-light.svg">
  <img alt="nativeview-motion Declarative Spring and Compositor Tracks" src="https://nativeview.org/assets/docs/module-motion-light.svg">
</picture>

## Quick Start

Step an interruptible closed-form spring on [`MotionClock`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionClock) and publish a declarative
[`TransitionSpec`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=TransitionSpec) onto a `NodeStore` node:

```rust
use nativeview_motion::{
    write_transitions, MotionClock, MotionKey, SpringSpec, TransitionProperty, TransitionSpec,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn main() {
    let mut clock = MotionClock::new();
    let key = MotionKey::named("card_scale");
    clock.animate_spring(key, SpringSpec::snappy(), 0.9, 1.0);
    assert!(clock.has_active_animations());

    for _ in 0..120 {
        clock.tick(1.0 / 60.0);
    }
    assert!(!clock.has_active_animations());
    let final_scale = clock.value(&key).expect("card_scale track exists");
    assert!((final_scale - 1.0).abs() < 1e-3);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    write_transitions(
        &mut tx,
        node,
        &[TransitionSpec::spring(TransitionProperty::Transform, SpringSpec::snappy())],
    );
    tx.commit_into(&mut ChangeSet::default());
}
```

## Platform Adapters

- **Native hosts** (macOS, iOS, Android, Windows, Linux GTK/Qt, Flutter): register
  [`install_tick_hooks`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=install_tick_hooks) inside `NvApp::install_tick_hooks` to drive [`DeclarativeMotionTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=DeclarativeMotionTickHook)
  and [`MotionValueTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionValueTickHook) on `SurfaceRuntime`.
- **Compositor renderers (Skia, TUI)**: enable `feature = "compositor"` and register
  `MotionDriver` and `MotionValueHook`.
- **Web (WASM & SSR)**: register `MotionWebSystem` and `install_motion_value_driver` from
  `nativeview-motion-web` (compiles to CSS `transition` / `linear()` / `@keyframes` /
  `@starting-style` and Web Animations with no per-frame JS loop).
- **Headless / Tests**: step [`MotionClock`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionClock), [`MotionValues`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionValues), and [`ProjectionEngine`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=ProjectionEngine)
  deterministically with `tick(dt_s)` and [`MotionPreference::Reduce`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionPreference%3A%3AReduce).

## Guides

See the [Motion guides](https://nativeview.org/docs/modules/motion) (`docs/` in this crate)
for feature flags (`style`, `view`, `gestures`), keyframes, scroll-driven animations,
`Presence`, FLIP layout & shared-element transitions, content transitions (rolling digits with
`content::TransitionText`), `MotionValue` / `DragConfig` / `Timeline`, reduced-motion
policies, and headless testing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
