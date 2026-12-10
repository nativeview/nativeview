//! Physics-driven springs, eased transitions, and declarative animations (`nv.motion`) for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-motion` is a pure-spec capability module with zero backend or platform dependencies.
//! It provides closed-form spring physics ([`SpringSpec`] / [`SpringState`]), time-driven eased
//! transitions ([`TimedTransition`]), the zero-idle-CPU [`MotionClock`] track slab, premultiplied
//! color and 2D transform interpolation, and the published [`Motion`] (`nv.motion`) table with its
//! flat resources: [`Transitions`] (CSS `transition`), [`Animations`] (CSS `@keyframes` +
//! `animation`), [`StartingPose`] (CSS `@starting-style`), and [`ScrollAnimations`]. The
//! zero-allocation [`DeclarativeMotionTickHook`] plays them on native hosts through
//! `SurfaceRuntime`, `nativeview-motion-skia` on Skia, and `nativeview-motion-web` compiles them
//! to CSS.
//!
//! ![nativeview-motion Declarative Spring and Compositor Tracks](https://nativeview.org/assets/docs/module-motion.svg)
//!
//! ## Quick Start
//!
//! Drive an interruptible spring track on [`MotionClock`] and author declarative [`Motion`]
//! transitions into a `NodeStore`:
//!
//! ```rust
//! use nativeview_motion::{
//!     write_transitions, MotionClock, MotionKey, SpringSpec, TransitionProperty, TransitionSpec,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! // 1. Run an interruptible closed-form spring on MotionClock.
//! let mut clock = MotionClock::new();
//! let key = MotionKey::named("card_scale");
//! clock.animate_spring(key, SpringSpec::snappy(), 0.9, 1.0);
//! assert!(clock.has_active_animations());
//!
//! for _ in 0..120 {
//!     clock.tick(1.0 / 60.0);
//! }
//! assert!(!clock.has_active_animations());
//! assert!((clock.value(&key).unwrap() - 1.0).abs() < 1e-3);
//!
//! // 2. Attach declarative transitions onto a NodeStore node (`nv.motion`).
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let node = tx.create();
//! tx.set_children(NodeId::ROOT, &[node]);
//! write_transitions(
//!     &mut tx,
//!     node,
//!     &[TransitionSpec::new(TransitionProperty::Opacity, 180)],
//! );
//! tx.commit_into(&mut ChangeSet::default());
//! ```
//!
//! Play a keyframe animation and enter from a starting pose when the node is created:
//!
//! ```rust
//! use nativeview_motion::{
//!     write_animations, write_starting_pose, write_transitions, AnimationSpec, MotionPose,
//!     TransitionSpec,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let spinner = tx.create();
//! let card = tx.create();
//! tx.set_children(NodeId::ROOT, &[spinner, card]);
//! write_animations(&mut tx, spinner, &[AnimationSpec::spin()]);
//! write_transitions(&mut tx, card, &[TransitionSpec::all(200)]);
//! write_starting_pose(&mut tx, card, Some(MotionPose::new().opacity(0.0)));
//! tx.commit_into(&mut ChangeSet::default());
//! ```
//!
//! With `feature = "style"`, `tw!("animate-spin")` / `TypedStyle::animate_spin()` and
//! `starting:*` utilities lower to the same fields; with `feature = "view"`, `view_ext::NodeMotionExt`
//! adds `.transition(...)`, `.spring_transition(...)`, `.animate(...)`, `.starting_pose(...)`,
//! and `.scroll_animation(...)` to `nativeview_view::Node`.
//!
//! Enter / exit animations, layout animations, and shared elements (`feature = "view"`):
//! [`Presence`] keeps a removed child mounted while its `.exiting(...)` animation plays, `.layout()`
//! animates a node from its previous layout box (FLIP), and two nodes with the same `layout_id`
//! fly between each other when one replaces the other.
//!
//! ```rust
//! # #[cfg(feature = "view")]
//! # fn main() {
//! use nativeview_motion::projection::{LayoutGroup, SharedContentMode, SharedElementConfig, SharedLayer};
//! use nativeview_motion::{FadeOut, NodeMotionExt, Presence, PresenceMode, SlideInUp};
//! use nativeview_reactive::Signal;
//! use nativeview_view::{Node, ReactiveSurface};
//!
//! let _store = ReactiveSurface::render_to_store(|| {
//!     // `layout_id`s below are scoped to this group.
//!     LayoutGroup::provide("gallery");
//!     let open = Signal::new(true);
//!     Node::new()
//!         // Mounted while `open`; hiding it plays `FadeOut` before it unmounts.
//!         .child(Presence::show(PresenceMode::Sync, open, || {
//!             Node::new().entering(SlideInUp::new()).exiting(FadeOut::new())
//!         }))
//!         // Animates its position and size whenever a layout pass moves it.
//!         .child(Node::new().layout())
//!         // A photo that flies (in the top layer, cropped, never stretched) to or from any other
//!         // node with the id "photo-1".
//!         .child(Node::new().layout_id_with(
//!             "photo-1",
//!             SharedElementConfig::new().content(SharedContentMode::ClipMorph),
//!         ))
//!         // A tab indicator that stays underneath the tab labels while it moves between tabs.
//!         .child(Node::new().layout_id_with(
//!             "tab-pill",
//!             SharedElementConfig::new().layer(SharedLayer::InPlace),
//!         ))
//! });
//! # }
//! # #[cfg(not(feature = "view"))]
//! # fn main() {}
//! ```
//!
//! Motion values, drag, and choreography (`feature = "view"`, plus `gestures` for `.drag(..)`):
//! a [`MotionValue`] animates node channels without re-rendering, a drag moves motion values with
//! rubber banding, momentum, and snap points, and a [`Timeline`] schedules animations of several
//! values.
//!
//! ```rust
//! # #[cfg(all(feature = "view", feature = "gestures"))]
//! # fn main() {
//! use nativeview_abi::ColorRgba;
//! use nativeview_motion::value::{
//!     use_derived_color, use_motion_value, with_spring, with_timing, ColorMapping, Extrapolation,
//! };
//! use nativeview_motion::{
//!     DecaySpec, DragAxis, DragConfig, EasingCurve, NodeMotionExt, RubberBandSpec, SpringSpec,
//!     StaggerFrom, Timeline,
//! };
//! use nativeview_view::{Node, ReactiveSurface};
//!
//! let _store = ReactiveSurface::render_to_store(|| {
//!     // A knob dragged along x in [0, 240] that settles on one of three detents.
//!     let (x, y) = (use_motion_value(0.0), use_motion_value(0.0));
//!     let knob = DragConfig::new()
//!         .axis(DragAxis::X)
//!         .bounds_x(0.0, 240.0)
//!         .elastic(Some(RubberBandSpec::apple()))
//!         .momentum(Some(DecaySpec::apple()))
//!         .snap_points_x([0.0, 120.0, 240.0]);
//!     let tint = use_derived_color(
//!         x,
//!         ColorMapping::interpolate(
//!             &[0.0, 240.0],
//!             &[ColorRgba::rgb(37, 99, 235), ColorRgba::rgb(16, 185, 129)],
//!             Extrapolation::Clamp,
//!         ),
//!     );
//!
//!     // Four bars rising one after another, then settling from the last one.
//!     let bars: Vec<_> = (0..4).map(|_| use_motion_value(0.25)).collect();
//!     let timeline = Timeline::new()
//!         .stagger_to(&bars, 60, StaggerFrom::First, |_| with_spring(1.0, SpringSpec::bouncy()))
//!         .wait(150)
//!         .stagger_to(&bars, 40, StaggerFrom::Last, |_| with_timing(0.25, 300, EasingCurve::EaseInOut));
//!     assert!(timeline.total_duration_ms() > 150 + 3 * 40 + 300);
//!     // `timeline.play()` from an event handler; `timeline.stop()` freezes every bar.
//!
//!     let mut row = Node::new().child(Node::new().motion_bg(tint).drag(knob, x, y));
//!     for &height in &bars {
//!         row = row.child(Node::new().motion_scale_y(height));
//!     }
//!     row
//! });
//! # }
//! # #[cfg(not(all(feature = "view", feature = "gestures")))]
//! # fn main() {}
//! ```
//!
//! Hosts play all of it without per-host code: `DeclarativeMotionTickHook` and
//! [`MotionValueTickHook`] on `SurfaceRuntime` (a native app registers both with
//! [`install_tick_hooks`]), `nativeview-motion-skia` (`MotionDriver`,
//! `MotionValueSkiaHook`) on Skia, and `nativeview-motion-web` (CSS, `@keyframes`, and Web
//! Animations, with no `requestAnimationFrame` loop) in the browser.
//!
//! ## Key Types & Modules
//!
//! - [`Motion`] (`nv.motion`), [`Transitions`], [`TransitionSpec`], & [`TransitionProperty`] —
//!   declarative transitions published through `NodeStore` (7 `u32` words per spec).
//! - [`AnimationSpec`], [`KeyframeStep`], [`Animations`], [`AnimationTiming`], &
//!   [`evaluate_animation`] — `@keyframes` with delay, fractional or infinite iteration counts,
//!   direction, fill mode, play state, per-step easing, percent translations, and a
//!   [`ReducedMotionBehavior`] (`InstantEnd`, `Pause`, `FadeOnly`, `Keep`). Built-in presets:
//!   [`AnimationSpec::spin`], [`AnimationSpec::pulse`], [`AnimationSpec::bounce`],
//!   [`AnimationSpec::ping`]. Replacing an animation restarts it only when its `id` changes.
//! - [`StartingPose`] & [`MotionPose`] — a node created with a starting pose shows it on its first
//!   frame and transitions to its authored values under its [`Transitions`].
//! - [`MotionClock`], [`MotionTrack`], [`TimedTransition`], & [`MotionKey`] — zero-idle-CPU sorted
//!   animation slab with mid-flight velocity-preserving retargeting.
//! - [`SpringSpec`], [`SpringState`], [`EasingCurve`], & [`MotionPreference`] — closed-form spring
//!   and cubic-bezier/step easing with `prefers-reduced-motion` support.
//! - [`DeclarativeMotionTickHook`], [`DeclarativeMotionHandle`], & [`MotionRuntimeTickHook`] —
//!   `FrameTickHook` adapters for `SurfaceRuntime`.
//! - [`engine`] — the channel state machine shared by [`DeclarativeMotionTickHook`] and the Skia
//!   `MotionDriver`: [`engine::NodeChannels`] (colors, radius, opacity, transform),
//!   [`engine::RectChannels`] (anchored layout rect), and [`engine::KeyframePlayer`]
//!   (`@keyframes` clocks), keeping spring velocity across retargets and allocating nothing per
//!   frame.
//! - [`value`] — zero-rerender [`MotionValue`]s: Reanimated-style composable animations
//!   (`with_spring`, `with_timing`, `with_decay`, `with_delay`, `with_sequence`, `with_repeat`,
//!   `with_clamp`), `interpolate` / `interpolate_color`, spring followers, velocities, and direct
//!   node-channel bindings published by [`MotionValueTickHook`].
//! - [`drag`] — gesture-driven physics: [`DragConfig`] / [`DragController`] move motion values
//!   with rubber-band bounds, momentum, and snap points; with feature `gestures`,
//!   `DragController::handle_pan` takes `nativeview-gestures` pan events and
//!   `EdgeSwipeScrubController` scrubs a shared-element flight from an edge swipe; with `view` +
//!   `gestures`, `.drag(..)` / `.edge_swipe_scrub(..)` attach them to a node.
//! - [`presence`] — [`Presence`] (`Sync` / `Wait` / `PopLayout`), the `.entering(...)` /
//!   `.exiting(...)` presets ([`FadeIn`], [`SlideInUp`], [`ZoomIn`], [`ScaleIn`] and their exit
//!   counterparts, custom poses, keyframes), and settled-exit reporting.
//! - [`projection`] — layout animations (`.layout()`, `.layout_position()`,
//!   `.layout_preserve_aspect()`) and shared elements (`.layout_id(..)`, [`SharedElementConfig`]:
//!   [`SharedContentMode`], [`SharedTransitionMode`], [`SharedLayer`], reduced-motion mode,
//!   departed TTL) run by [`ProjectionEngine`], with `LayoutGroup` scoping and scrub / release
//!   commands for interactive transitions.
//! - [`choreography`] — [`stagger`] delays and [`Timeline`] schedules over motion values.
//! - [`install_tick_hooks`] — registers the declarative and motion-value hooks from a native app's
//!   `NvApp::install_tick_hooks`, so native hosts play everything above.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod app_hooks;
pub mod choreography;
mod clock;
mod declarative;
pub mod drag;
pub mod engine;
mod interpolate;
mod keyframes;
mod pose;
pub mod presence;
pub mod projection;
mod scroll_anim;
mod spring;
#[cfg(feature = "style")]
pub mod style_ext;
mod table;
#[cfg(test)]
mod tests;
mod tick_hook;
mod waker;
pub mod value;
#[cfg(feature = "view")]
pub mod view_ext;

pub use app_hooks::install_tick_hooks;
pub use clock::{MotionClock, MotionCompletion, MotionKey, MotionTrack, TimedTransition};
pub use interpolate::{
    lerp_color_rgba, lerp_f32, lerp_style_property, lerp_style_props, lerp_transform_2d,
};
pub use choreography::{stagger, StaggerFrom, StaggerSpec, Timeline, TimelineSegment};
pub use drag::{DragAxis, DragBounds, DragConfig, DragController, DragState, DEFAULT_ELASTIC_VIEWPORT};
#[cfg(feature = "gestures")]
pub use drag::{EdgeSwipeScrubConfig, EdgeSwipeScrubController};
pub use nativeview_physics::{
    evaluate_keyframes, CubicBezier, DecaySpec, EasingCurve, KeyframeStop, RubberBandSpec,
    ScrollTimeline, StepPosition, ViewTimeline, ViewTimelineRange,
};
pub use scroll_anim::{
    compute_scroll_container_content_extent, evaluate_scroll_animation_channels,
    evaluate_scroll_animation_channels_for_axes, find_nearest_scroll_container,
    is_scroll_container_for_axis, write_scroll_animations, ScrollAnimationSpec,
    ScrollAnimationSpecView, ScrollAnimations, ScrollAnimationsIter, ScrollAnimationsView,
    ScrollContainerGeometry, ScrollDrivenProperty, ScrollDrivenValues, ScrollSubjectGeometry,
    ScrollTimelineSource,
};
pub use spring::{
    MotionPreference, SpringSpec, SpringState, DEFAULT_REST_DISPLACEMENT, DEFAULT_REST_VELOCITY,
};
#[cfg(feature = "style")]
pub use style_ext::{
    preset_animation, register_motion_style_hook, starting_pose_of, write_motion_specs, AnimationPreset, MotionStyleSpec,
    TransitionTarget, TypedStyleMotionExt, DEFAULT_TRANSITION_DURATION_MS, MAX_STYLE_TRANSITIONS,
};
pub use keyframes::{
    evaluate_animation, AnimationDirection, AnimationFillMode, AnimationPlayState, AnimationSpec,
    AnimationSpecView, AnimationTiming, Animations, AnimationsIter, AnimationsView, IterationCount,
    KeyframeChannel, KeyframeStep, ReducedMotionBehavior, TranslateUnit, TRANSFORM_CHANNEL_BITS,
};
pub use pose::{MotionPose, StartingPose, StartingPoseView};
pub use presence::{
    forget_exit, is_exit_pending, on_exit_settled, read_presence_motion, settle_exit,
    update_presence_motion, write_presence_motion, EnterExitPreset, ExitToken, FadeIn, FadeOut,
    PresenceMotion, PresenceMotionView, PresetMotion, ScaleIn, ScaleOut, SlideInDown, SlideInLeft,
    SlideInRight, SlideInUp, SlideOutDown, SlideOutLeft, SlideOutRight, SlideOutUp, ZoomIn,
    ZoomOut,
};
#[cfg(feature = "view")]
pub use presence::{entering_modifier, exiting_modifier, Presence, PresenceMode};
pub use projection::{
    write_layout_projection, LayoutAnimMode, LayoutProjection, ProjectionEngine,
    ReducedMotionSharedMode, SharedContentMode, SharedElementConfig, SharedLayer, SharedTransitionMode,
};
pub use nativeview_abi::Key64;
pub use table::{
    resolve_transition_for, resolve_transition_from_bytes, write_animations, write_starting_pose,
    write_transitions, Motion, MotionMut, MotionRef, TransitionProperty, TransitionSpec,
    Transitions, TransitionsView,
};
pub use declarative::{DeclarativeMotionHandle, DeclarativeMotionTickHook};
pub use tick_hook::MotionRuntimeTickHook;
pub use waker::DriverWaker;
#[cfg(feature = "view")]
pub use view_ext::{
    animate_modifier, motion_bind_modifier, scroll_animation_modifier, starting_pose_modifier,
    transition_modifier, MotionBindModifier, MotionFieldModifier, NodeMotionExt,
};
pub use value::{MotionValue, MotionValueTickHook, MotionValues};
