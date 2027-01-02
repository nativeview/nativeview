//! Physics-driven springs, declarative transitions, `@keyframes`, `Presence` enter/exit
//! orchestration, FLIP layout and shared-element projection, and zero-rerender `MotionValue`
//! animations (`nv.motion`) for [Native View Engine](https://docs.rs/nativeview).
//!
//! ![nativeview-motion Declarative Spring and Compositor Tracks](https://nativeview.org/assets/docs/module-motion.svg)
//!
//! ## Quick Start
//!
//! Step an interruptible closed-form spring on [`MotionClock`] and publish a declarative
//! [`TransitionSpec`] onto a `NodeStore` node:
//!
//! ```rust
//! use nativeview_motion::{
//!     write_transitions, MotionClock, MotionKey, SpringSpec, TransitionProperty, TransitionSpec,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! fn main() {
//!     let mut clock = MotionClock::new();
//!     let key = MotionKey::named("card_scale");
//!     clock.animate_spring(key, SpringSpec::snappy(), 0.9, 1.0);
//!     assert!(clock.has_active_animations());
//!
//!     for _ in 0..120 {
//!         clock.tick(1.0 / 60.0);
//!     }
//!     assert!(!clock.has_active_animations());
//!     let final_scale = clock.value(&key).expect("card_scale track exists");
//!     assert!((final_scale - 1.0).abs() < 1e-3);
//!
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!     write_transitions(
//!         &mut tx,
//!         node,
//!         &[TransitionSpec::spring(TransitionProperty::Transform, SpringSpec::snappy())],
//!     );
//!     tx.commit_into(&mut ChangeSet::default());
//! }
//! ```
//!
//! ## Platform Adapters
//!
//! - **Native hosts** (macOS, iOS, Android, Windows, Linux GTK/Qt, Flutter): register
//!   [`install_tick_hooks`] inside `NvApp::install_tick_hooks` to drive [`DeclarativeMotionTickHook`]
//!   and [`MotionValueTickHook`] on `SurfaceRuntime`.
//! - **Compositor renderers (Skia, TUI)**: enable `feature = "compositor"` and register
//!   `MotionDriver` and `MotionValueHook`.
//! - **Web (WASM & SSR)**: register `MotionWebSystem` and `install_motion_value_driver` from
//!   `nativeview-motion-web` (compiles to CSS `transition` / `linear()` / `@keyframes` /
//!   `@starting-style` and Web Animations with no per-frame JS loop).
//! - **Headless / Tests**: step [`MotionClock`], [`MotionValues`], and [`ProjectionEngine`]
//!   deterministically with `tick(dt_s)` and [`MotionPreference::Reduce`].
//!
//! ## Guides
//!
//! See the [Motion guides](https://nativeview.org/docs/modules/motion) (`docs/` in this crate)
//! for feature flags (`style`, `view`, `gestures`), keyframes, scroll-driven animations,
//! `Presence`, FLIP layout & shared-element transitions, content transitions (rolling digits with
//! `content::TransitionText`), `MotionValue` / `DragConfig` / `Timeline`, reduced-motion
//! policies, and headless testing.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod adaptive;
mod app_hooks;
pub mod choreography;
mod clock;
#[cfg(feature = "devtools")]
pub(crate) mod devtools;
#[cfg(feature = "compositor")]
pub mod compositor;
pub mod content;
mod declarative;
pub mod direct;
pub mod drag;
pub mod engine;
mod interpolate;
mod keyframes;
mod pose;
pub mod presence;
pub mod projection;
pub use direct::runtime_service;
mod scroll_anim;
mod spring;
#[cfg(feature = "style")]
pub mod style_ext;
mod table;
mod table_linear;
#[cfg(test)]
mod tests;
mod tick_hook;
mod waker;
pub mod value;
#[cfg(feature = "view")]
pub mod view_ext;

pub use adaptive::{
    adaptive_duration_ms, adaptive_visit_duration_ms, exit_duration_ms,
    rect_transition_duration_ms, visit_decay_duration_ms, visit_decay_scale, visit_decay_spring,
    visit_key, AdaptiveDurationSpec, MemoryVisitStore, OverlayDurations, VisitCounterStore, VisitDecay,
    VisitDecayPolicy, VisitDecaySpec, MAX_ADAPTIVE_DURATION_MS,
};
#[cfg(feature = "view")]
pub use adaptive::{provide_visit_decay, use_visit_decay, VisitDecayContext};
pub use app_hooks::install_tick_hooks;
pub use projection::SharedSurfaceMorph;
pub use value::{ClipUncover, ProximityField};
pub use clock::{MotionClock, MotionCompletion, MotionKey, MotionTrack, TimedTransition};

/// Minimum supported animation playback speed multiplier (`0.05x`).
pub const MIN_TIME_SCALE: f32 = 0.05;

/// Maximum supported animation playback speed multiplier (`8.0x`).
pub const MAX_TIME_SCALE: f32 = 8.0;

/// Sanitizes a playback speed multiplier to [`MIN_TIME_SCALE`]`..=`[`MAX_TIME_SCALE`], returning
/// `None` for non-finite or non-positive values.
#[inline]
pub(crate) fn clamp_time_scale(scale: f32) -> Option<f32> {
    (scale.is_finite() && scale > 0.0).then(|| scale.clamp(MIN_TIME_SCALE, MAX_TIME_SCALE))
}

/// Scales `dt_s` by `time_scale` with zero arithmetic overhead when `time_scale == 1.0`,
/// saturating finite positive overflows to `f32::MAX` instead of `INFINITY`.
#[inline]
pub(crate) fn scale_dt(dt_s: f32, time_scale: f32) -> f32 {
    if time_scale == 1.0 {
        dt_s
    } else if dt_s.is_finite() && dt_s > 0.0 {
        let scaled = dt_s * time_scale;
        if scaled.is_finite() { scaled } else { f32::MAX }
    } else {
        dt_s * time_scale
    }
}
#[cfg(feature = "compositor")]
pub use compositor::{MotionDriver, MotionValueHook};
pub use interpolate::{
    lerp_color_rgba, lerp_f32, lerp_style_property, lerp_style_props, lerp_transform_2d,
};
pub use choreography::{
    stagger, FlightLaunch, FlightPoint, FlightSlot, StaggerFrom, StaggerSpec, TargetFlightPool,
    TargetFlightSpec, Timeline, TimelineSegment, TimelineValue,
};
#[cfg(feature = "view")]
pub use choreography::{target_flight_overlay, use_target_flight};
pub use drag::{
    use_drag_controls, DragAxis, DragBounds, DragConfig, DragController, DragControls, DragState,
    PinchZoomCallback, PinchZoomConfig, PinchZoomController, PinchZoomState,
    DEFAULT_ELASTIC_LOG_RANGE, DEFAULT_ELASTIC_VIEWPORT, DEFAULT_MAX_SCALE, DEFAULT_MIN_SCALE,
};
#[cfg(feature = "gestures")]
pub use drag::{EdgeSwipeScrubConfig, EdgeSwipeScrubController};
pub use nativeview_physics::{
    evaluate_keyframes, parse_css_linear_easing, CubicBezier, DecaySpec, EasingCurve, KeyframeStop,
    LinearCurve, LinearEasingParseError, LinearStop, RubberBandSpec, ScrollTimeline, StepPosition,
    ViewTimeline, ViewTimelineRange, MAX_LINEAR_STOPS,
};
pub use scroll_anim::{
    compute_scroll_container_content_extent, evaluate_scroll_animation_channels,
    evaluate_scroll_animation_channels_for_axes, find_nearest_scroll_container,
    is_scroll_container_for_axis, write_scroll_animations, write_scroll_name, ScrollAnimationSpec,
    ScrollAnimationSpecView, ScrollAnimations, ScrollAnimationsIter, ScrollAnimationsView,
    ScrollContainerGeometry, ScrollDrivenProperty, ScrollDrivenValues, ScrollSubjectGeometry,
    ScrollTimelineSource,
};
pub use spring::{
    MotionPreference, SpringPreset, SpringSpec, SpringState, DEFAULT_REST_DISPLACEMENT,
    DEFAULT_REST_VELOCITY,
};
#[cfg(feature = "style")]
pub use style_ext::{
    preset_animation, register_motion_style_hook, starting_pose_of, write_motion_specs, AnimationPreset, MotionStyleSpec,
    TransitionTarget, TypedStyleMotionExt, DEFAULT_TRANSITION_DURATION_MS, MAX_STYLE_TRANSITIONS,
};
pub use keyframes::{
    evaluate_animation, AnimationDirection, AnimationFillMode, AnimationPlayState, AnimationSpec,
    AnimationSpecView, AnimationTiming, Animations, AnimationsIter, AnimationsView, IterationCount,
    MotionChannel, KeyframeStep, ReducedMotionBehavior, TranslateUnit, TRANSFORM_CHANNEL_BITS,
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
pub use presence::{entering_modifier, exiting_modifier, exiting_with_modifier, Presence, PresenceMode};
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
    animate_modifier, motion_bind_modifier, motion_param_color_modifier, motion_param_i32_modifier,
    motion_param_modifier, motion_param_vec2_modifier, motion_param_vec3_modifier,
    motion_param_vec4_modifier, motion_path_length_modifier, scroll_animation_modifier, scroll_name_modifier,
    starting_pose_modifier, transition_modifier, MotionBindModifier, MotionFieldModifier,
    MotionParamModifier, MotionPathLengthModifier, NodeMotionExt,
};
pub use value::{
    stroke_dashoffset_for_progress, with_path_draw, with_path_draw_keyframes,
    with_path_draw_spring, MotionValue, MotionValueTickHook, MotionValues, ParamBinding,
    STROKE_DASHARRAY_PARAM, STROKE_DASHARRAY_PARAM_KEY, STROKE_DASHOFFSET_PARAM,
    STROKE_DASHOFFSET_PARAM_KEY,
};

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;

    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;

    #[doc = include_str!("../docs/layout-and-presence.mdx")]
    pub struct LayoutAndPresenceMdx;

    #[doc = include_str!("../docs/content-transitions.mdx")]
    pub struct ContentTransitionsMdx;

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    pub struct TestingAndPlatformsMdx;
}
