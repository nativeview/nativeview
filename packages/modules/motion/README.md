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

Enter / exit animations, layout animations, and shared elements (`feature = "view"`):
[`Presence`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Presence) keeps a removed child mounted while its `.exiting(...)` animation plays, `.layout()`
animates a node from its previous layout box (FLIP), and two nodes with the same `layout_id`
fly between each other when one replaces the other.

```rust
use nativeview_motion::projection::{LayoutGroup, SharedContentMode, SharedElementConfig, SharedLayer};
use nativeview_motion::{FadeOut, NodeMotionExt, Presence, PresenceMode, SlideInUp};
use nativeview_reactive::Signal;
use nativeview_view::{Node, ReactiveSurface};

let _store = ReactiveSurface::render_to_store(|| {
    // `layout_id`s below are scoped to this group.
    LayoutGroup::provide("gallery");
    let open = Signal::new(true);
    Node::new()
        // Mounted while `open`; hiding it plays `FadeOut` before it unmounts.
        .child(Presence::show(PresenceMode::Sync, open, || {
            Node::new().entering(SlideInUp::new()).exiting(FadeOut::new())
        }))
        // Animates its position and size whenever a layout pass moves it.
        .child(Node::new().layout())
        // A photo that flies (in the top layer, cropped, never stretched) to or from any other
        // node with the id "photo-1".
        .child(Node::new().layout_id_with(
            "photo-1",
            SharedElementConfig::new().content(SharedContentMode::ClipMorph),
        ))
        // A tab indicator that stays underneath the tab labels while it moves between tabs.
        .child(Node::new().layout_id_with(
            "tab-pill",
            SharedElementConfig::new().layer(SharedLayer::InPlace),
        ))
});
```

Motion values, drag, and choreography (`feature = "view"`, plus `gestures` for `.drag(..)`):
a [`MotionValue`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionValue) animates node channels without re-rendering, a drag moves motion values with
rubber banding, momentum, and snap points, and a [`Timeline`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Timeline) schedules animations of several
values.

```rust
use nativeview_abi::ColorRgba;
use nativeview_motion::value::{
    use_derived_color, use_motion_value, with_spring, with_timing, ColorMapping, Extrapolation,
};
use nativeview_motion::{
    DecaySpec, DragAxis, DragConfig, EasingCurve, NodeMotionExt, RubberBandSpec, SpringSpec,
    StaggerFrom, Timeline,
};
use nativeview_view::{Node, ReactiveSurface};

let _store = ReactiveSurface::render_to_store(|| {
    // A knob dragged along x in [0, 240] that settles on one of three detents.
    let (x, y) = (use_motion_value(0.0), use_motion_value(0.0));
    let knob = DragConfig::new()
        .axis(DragAxis::X)
        .bounds_x(0.0, 240.0)
        .elastic(Some(RubberBandSpec::apple()))
        .momentum(Some(DecaySpec::apple()))
        .snap_points_x([0.0, 120.0, 240.0]);
    let tint = use_derived_color(
        x,
        ColorMapping::interpolate(
            &[0.0, 240.0],
            &[ColorRgba::rgb(37, 99, 235), ColorRgba::rgb(16, 185, 129)],
            Extrapolation::Clamp,
        ),
    );

    // Four bars rising one after another, then settling from the last one.
    let bars: Vec<_> = (0..4).map(|_| use_motion_value(0.25)).collect();
    let timeline = Timeline::new()
        .stagger_to(&bars, 60, StaggerFrom::First, |_| with_spring(1.0, SpringSpec::bouncy()))
        .wait(150)
        .stagger_to(&bars, 40, StaggerFrom::Last, |_| with_timing(0.25, 300, EasingCurve::EaseInOut));
    assert!(timeline.total_duration_ms() > 150 + 3 * 40 + 300);
    // `timeline.play()` from an event handler; `timeline.stop()` freezes every bar.

    let mut row = Node::new().child(Node::new().motion_bg(tint).drag(knob, x, y));
    for &height in &bars {
        row = row.child(Node::new().motion_scale_y(height));
    }
    row
});
```

Hosts play all of it without per-host code: `DeclarativeMotionTickHook` and
[`MotionValueTickHook`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=MotionValueTickHook) on `SurfaceRuntime` (a native app registers both with
[`install_tick_hooks`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=install_tick_hooks)), `nativeview-motion-skia` (`MotionDriver`,
`MotionValueSkiaHook`) on Skia, and `nativeview-motion-web` (CSS, `@keyframes`, and Web
Animations, with no `requestAnimationFrame` loop) in the browser.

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
- [`presence`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=presence) — [`Presence`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Presence) (`Sync` / `Wait` / `PopLayout`), the `.entering(...)` /
  `.exiting(...)` presets ([`FadeIn`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=FadeIn), [`SlideInUp`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SlideInUp), [`ZoomIn`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=ZoomIn), [`ScaleIn`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=ScaleIn) and their exit
  counterparts, custom poses, keyframes), and settled-exit reporting.
- [`projection`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=projection) — layout animations (`.layout()`, `.layout_position()`,
  `.layout_preserve_aspect()`) and shared elements (`.layout_id(..)`, [`SharedElementConfig`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SharedElementConfig):
  [`SharedContentMode`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SharedContentMode), [`SharedTransitionMode`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SharedTransitionMode), [`SharedLayer`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=SharedLayer), reduced-motion mode,
  departed TTL) run by [`ProjectionEngine`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=ProjectionEngine), with `LayoutGroup` scoping and scrub / release
  commands for interactive transitions.
- [`choreography`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=choreography) — [`stagger`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=stagger) delays and [`Timeline`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=Timeline) schedules over motion values.
- [`install_tick_hooks`](https://docs.rs/nativeview-motion/latest/nativeview_motion/?search=install_tick_hooks) — registers the declarative and motion-value hooks from a native app's
  `NvApp::install_tick_hooks`, so native hosts play everything above.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
