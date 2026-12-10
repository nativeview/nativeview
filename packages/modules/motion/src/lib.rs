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
//! - [`choreography`] — [`stagger`] delays and [`Timeline`] schedules over motion values.
//! - [`c_api`] — C-ABI vtable entry points for native host shells.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod c_api;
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
pub mod value;
#[cfg(feature = "view")]
pub mod view_ext;

pub use c_api::{
    nv_motion_declarative_hook_create, nv_motion_declarative_hook_vtable,
    nv_motion_install_declarative_hook,
};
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
    encode_exit_settled, forget_exit, is_exit_pending, on_exit_settled, read_presence_motion,
    settle_exit, settle_exit_event, update_presence_motion, EXIT_SETTLED_EVENT, EXIT_SETTLED_SERVICE, write_presence_motion, EnterExitPreset, ExitToken, FadeIn, FadeOut,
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
#[cfg(feature = "view")]
pub use view_ext::{
    animate_modifier, motion_bind_modifier, scroll_animation_modifier, starting_pose_modifier,
    transition_modifier, MotionBindModifier, MotionFieldModifier, NodeMotionExt,
};
pub use value::{MotionValue, MotionValueTickHook, MotionValues};
