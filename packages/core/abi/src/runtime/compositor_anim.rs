//! Host compositor animation offload ABI (`NvCompositorAnimCaps`, [`NvCompositorAnimation`],
//! [`NvAnimKeyframe`]).
//!
//! Single-sourced via `#[derive(NvAbi)]` and `abi_consts!` so Rust, C/C++, Swift, Kotlin, Dart,
//! and TypeScript share one flat zero-copy representation for offloading `@keyframes` and
//! `TransitionSpec` (timed + spring) tracks onto OS render servers (e.g. Core Animation).

use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::{abi_consts, NvAbi};

use crate::define_bitflags;
use crate::id::NodeId;

abi_consts! {
    pub(super) const COMPOSITOR_ANIM_CONSTS;

    /// Exact byte size of one `NvAnimKeyframe` record (32 bytes).
    pub const NV_ANIM_KEYFRAME_SIZE: usize = 32;
    /// Exact byte size of one `NvCompositorAnimation` record (96 bytes).
    pub const NV_COMPOSITOR_ANIMATION_SIZE: usize = 96;

    /// `NvCompositorAnimCaps`: host can offload `@keyframes` transform channels
    /// (`translate_x/y`, `scale_x/y`, `rotate_deg`).
    pub const NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM: u32 = 1 << 0;
    /// `NvCompositorAnimCaps`: host can offload `@keyframes` `opacity`.
    pub const NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY: u32 = 1 << 1;
    /// `NvCompositorAnimCaps`: host can offload `@keyframes` color channels
    /// (`background`, `border_color`).
    pub const NV_COMP_ANIM_CAP_KEYFRAMES_COLOR: u32 = 1 << 2;
    /// `NvCompositorAnimCaps`: host can offload `@keyframes` `border_radius`.
    pub const NV_COMP_ANIM_CAP_KEYFRAMES_BORDER_RADIUS: u32 = 1 << 3;
    /// `NvCompositorAnimCaps`: host can offload timed transitions (`CABasicAnimation` / Android / Windows).
    pub const NV_COMP_ANIM_CAP_TRANSITION_TIMED: u32 = 1 << 4;
    /// `NvCompositorAnimCaps`: host can offload spring transitions (`CASpringAnimation` / Android / Windows).
    pub const NV_COMP_ANIM_CAP_TRANSITION_SPRING: u32 = 1 << 5;
    /// `NvCompositorAnimCaps`: bitmask of all defined compositor animation capabilities.
    pub const NV_COMP_ANIM_CAP_ALL: u32 = 0x3F;

    /// `NvCompositorAnimation::kind`: declarative `@keyframes` track (`keyframe_offset`..`+keyframe_count`).
    pub const NV_COMP_ANIM_KIND_KEYFRAME: u8 = 0;
    /// `NvCompositorAnimation::kind`: timed transition (`from_*` -> `to_*` with easing).
    pub const NV_COMP_ANIM_KIND_TIMED: u8 = 1;
    /// `NvCompositorAnimation::kind`: spring transition (`from_*` -> `to_*` with spring parameters).
    pub const NV_COMP_ANIM_KIND_SPRING: u8 = 2;

    /// `NvCompositorAnimation::property`: horizontal translation in logical px (`transform.translation.x`).
    pub const NV_COMP_ANIM_PROP_TRANSLATE_X: u8 = 0;
    /// `NvCompositorAnimation::property`: vertical translation in logical px (`transform.translation.y`).
    pub const NV_COMP_ANIM_PROP_TRANSLATE_Y: u8 = 1;
    /// `NvCompositorAnimation::property`: horizontal scale factor (`transform.scale.x`).
    pub const NV_COMP_ANIM_PROP_SCALE_X: u8 = 2;
    /// `NvCompositorAnimation::property`: vertical scale factor (`transform.scale.y`).
    pub const NV_COMP_ANIM_PROP_SCALE_Y: u8 = 3;
    /// `NvCompositorAnimation::property`: clockwise rotation in degrees (`transform.rotation.z`).
    pub const NV_COMP_ANIM_PROP_ROTATE_DEG: u8 = 4;
    /// `NvCompositorAnimation::property`: group opacity `0.0..=1.0` (`opacity`).
    pub const NV_COMP_ANIM_PROP_OPACITY: u8 = 5;
    /// `NvCompositorAnimation::property`: packed RGBA8888 background color (`backgroundColor`).
    pub const NV_COMP_ANIM_PROP_BACKGROUND: u8 = 6;
    /// `NvCompositorAnimation::property`: packed RGBA8888 border color (`borderColor`).
    pub const NV_COMP_ANIM_PROP_BORDER_COLOR: u8 = 7;
    /// `NvCompositorAnimation::property`: border corner radius in logical px (`cornerRadius`).
    pub const NV_COMP_ANIM_PROP_BORDER_RADIUS: u8 = 8;

    /// `NvCompositorAnimation::direction`: play forwards on every iteration.
    pub const NV_COMP_ANIM_DIR_NORMAL: u8 = 0;
    /// `NvCompositorAnimation::direction`: play backwards on every iteration.
    pub const NV_COMP_ANIM_DIR_REVERSE: u8 = 1;
    /// `NvCompositorAnimation::direction`: alternate forwards/backwards starting forwards.
    pub const NV_COMP_ANIM_DIR_ALTERNATE: u8 = 2;
    /// `NvCompositorAnimation::direction`: alternate backwards/forwards starting backwards.
    pub const NV_COMP_ANIM_DIR_ALTERNATE_REVERSE: u8 = 3;

    /// `NvCompositorAnimation::fill_mode`: no fill before delay or after end.
    pub const NV_COMP_ANIM_FILL_NONE: u8 = 0;
    /// `NvCompositorAnimation::fill_mode`: retain final value after end.
    pub const NV_COMP_ANIM_FILL_FORWARDS: u8 = 1;
    /// `NvCompositorAnimation::fill_mode`: apply start value during delay.
    pub const NV_COMP_ANIM_FILL_BACKWARDS: u8 = 2;
    /// `NvCompositorAnimation::fill_mode`: apply start value during delay and retain final value after end.
    pub const NV_COMP_ANIM_FILL_BOTH: u8 = 3;

    /// `NvCompositorAnimation::play_state`: running.
    pub const NV_COMP_ANIM_PLAY_RUNNING: u8 = 0;
    /// `NvCompositorAnimation::play_state`: paused at `elapsed_ms`.
    pub const NV_COMP_ANIM_PLAY_PAUSED: u8 = 1;

    /// `NvCompositorAnimation::easing_kind` / `NvAnimKeyframe::easing_kind`: linear.
    pub const NV_COMP_ANIM_EASING_LINEAR: u8 = 0;
    /// `NvCompositorAnimation::easing_kind` / `NvAnimKeyframe::easing_kind`: cubic-bezier `(bezier_x1, bezier_y1, bezier_x2, bezier_y2)`.
    pub const NV_COMP_ANIM_EASING_CUBIC_BEZIER: u8 = 1;
    /// `NvCompositorAnimation::easing_kind` / `NvAnimKeyframe::easing_kind`: CSS `ease` `(0.25, 0.1, 0.25, 1.0)`.
    pub const NV_COMP_ANIM_EASING_EASE: u8 = 2;
    /// `NvCompositorAnimation::easing_kind` / `NvAnimKeyframe::easing_kind`: CSS `ease-in` `(0.42, 0.0, 1.0, 1.0)`.
    pub const NV_COMP_ANIM_EASING_EASE_IN: u8 = 3;
    /// `NvCompositorAnimation::easing_kind` / `NvAnimKeyframe::easing_kind`: CSS `ease-out` `(0.0, 0.0, 0.58, 1.0)`.
    pub const NV_COMP_ANIM_EASING_EASE_OUT: u8 = 4;
    /// `NvCompositorAnimation::easing_kind` / `NvAnimKeyframe::easing_kind`: CSS `ease-in-out` `(0.42, 0.0, 0.58, 1.0)`.
    pub const NV_COMP_ANIM_EASING_EASE_IN_OUT: u8 = 5;
}

define_bitflags! {
    /// Typed bitflags advertising which declarative animation channels a host compositor can
    /// execute natively on its OS render server (zero-alloc, `#[repr(transparent)]` over `u32`).
    #[derive(Default)]
    pub struct NvCompositorAnimCaps(u32) {
        /// Offload `@keyframes` transform channels (`translate_x/y`, `scale_x/y`, `rotate_deg`).
        const KEYFRAMES_TRANSFORM = NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM;
        /// Offload `@keyframes` `opacity`.
        const KEYFRAMES_OPACITY = NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY;
        /// Offload `@keyframes` color channels (`background`, `border_color`).
        const KEYFRAMES_COLOR = NV_COMP_ANIM_CAP_KEYFRAMES_COLOR;
        /// Offload `@keyframes` `border_radius`.
        const KEYFRAMES_BORDER_RADIUS = NV_COMP_ANIM_CAP_KEYFRAMES_BORDER_RADIUS;
        /// Offload timed `TransitionSpec` tracks.
        const TRANSITION_TIMED = NV_COMP_ANIM_CAP_TRANSITION_TIMED;
        /// Offload spring `TransitionSpec` tracks.
        const TRANSITION_SPRING = NV_COMP_ANIM_CAP_TRANSITION_SPRING;
    }
}

/// 32-byte flat keyframe stop record indexed by [`NvCompositorAnimation::keyframe_offset`] and
/// [`NvCompositorAnimation::keyframe_count`] in `NvSceneView::anim_keyframes`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 32)]
pub struct NvAnimKeyframe {
    /// Normalized keyframe stop position in `0.0..=1.0`.
    #[nativeview_abi(offset = 0)]
    pub offset: f32,
    /// Scalar stop value (logical px, scale factor, degrees, opacity, or border radius).
    #[nativeview_abi(offset = 4)]
    pub value_f32: f32,
    /// Packed RGBA8888 color stop value for color properties (`background`, `border_color`).
    #[nativeview_abi(offset = 8)]
    pub value_rgba: u32,
    /// Segment easing from this stop to the next (`NV_COMP_ANIM_EASING_*`).
    #[nativeview_abi(offset = 12)]
    pub easing_kind: u8,
    /// Reserved padding (`0`).
    #[nativeview_abi(offset = 13)]
    pub _pad0: u8,
    /// Reserved padding (`0`).
    #[nativeview_abi(offset = 14)]
    pub _pad1: u16,
    /// Cubic-bezier control point `x1` when `easing_kind == NV_COMP_ANIM_EASING_CUBIC_BEZIER`.
    #[nativeview_abi(offset = 16)]
    pub bezier_x1: f32,
    /// Cubic-bezier control point `y1`.
    #[nativeview_abi(offset = 20)]
    pub bezier_y1: f32,
    /// Cubic-bezier control point `x2`.
    #[nativeview_abi(offset = 24)]
    pub bezier_x2: f32,
    /// Cubic-bezier control point `y2`.
    #[nativeview_abi(offset = 28)]
    pub bezier_y2: f32,
}

/// 96-byte flat compositor-offloaded animation descriptor published in
/// `NvSceneView::compositor_animations`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 96)]
pub struct NvCompositorAnimation {
    /// Target live node ID.
    #[nativeview_abi(offset = 0)]
    pub node_id: NodeId,
    /// Stable per-node track ID (used by hosts to key active layer animations, e.g. `"nv.anim.<track_id>"`).
    #[nativeview_abi(offset = 4)]
    pub track_id: u32,
    /// Monotonic generation bumped on every retarget or restart so hosts replace the running track.
    #[nativeview_abi(offset = 8)]
    pub generation: u32,
    /// Target property (`NV_COMP_ANIM_PROP_*`).
    #[nativeview_abi(offset = 12)]
    pub property: u8,
    /// Track kind (`NV_COMP_ANIM_KIND_{KEYFRAME, TIMED, SPRING}`).
    #[nativeview_abi(offset = 13)]
    pub kind: u8,
    /// Playback direction (`NV_COMP_ANIM_DIR_*`).
    #[nativeview_abi(offset = 14)]
    pub direction: u8,
    /// Fill mode (`NV_COMP_ANIM_FILL_*`).
    #[nativeview_abi(offset = 15)]
    pub fill_mode: u8,
    /// Play state (`NV_COMP_ANIM_PLAY_{RUNNING, PAUSED}`).
    #[nativeview_abi(offset = 16)]
    pub play_state: u8,
    /// Default timing function (`NV_COMP_ANIM_EASING_*`).
    #[nativeview_abi(offset = 17)]
    pub easing_kind: u8,
    /// Reserved padding (`0`).
    #[nativeview_abi(offset = 18)]
    pub _pad0: u16,
    /// Single-iteration or transition duration in milliseconds.
    #[nativeview_abi(offset = 20)]
    pub duration_ms: f32,
    /// Start delay in milliseconds (may be negative).
    #[nativeview_abi(offset = 24)]
    pub delay_ms: f32,
    /// Elapsed time in milliseconds since track start.
    #[nativeview_abi(offset = 28)]
    pub elapsed_ms: f32,
    /// Iteration count (`0.0` = infinite, `> 0.0` = finite count).
    #[nativeview_abi(offset = 32)]
    pub iterations: f32,
    /// Cubic-bezier control point `x1`.
    #[nativeview_abi(offset = 36)]
    pub bezier_x1: f32,
    /// Cubic-bezier control point `y1`.
    #[nativeview_abi(offset = 40)]
    pub bezier_y1: f32,
    /// Cubic-bezier control point `x2`.
    #[nativeview_abi(offset = 44)]
    pub bezier_x2: f32,
    /// Cubic-bezier control point `y2`.
    #[nativeview_abi(offset = 48)]
    pub bezier_y2: f32,
    /// Spring mass (when `kind == NV_COMP_ANIM_KIND_SPRING`).
    #[nativeview_abi(offset = 52)]
    pub spring_mass: f32,
    /// Spring stiffness.
    #[nativeview_abi(offset = 56)]
    pub spring_stiffness: f32,
    /// Spring damping.
    #[nativeview_abi(offset = 60)]
    pub spring_damping: f32,
    /// Initial velocity normalized for the spring solver.
    #[nativeview_abi(offset = 64)]
    pub spring_initial_velocity: f32,
    /// Starting scalar value for timed/spring transitions.
    #[nativeview_abi(offset = 68)]
    pub from_f32: f32,
    /// Target scalar value for timed/spring transitions.
    #[nativeview_abi(offset = 72)]
    pub to_f32: f32,
    /// Starting packed RGBA8888 value for color transitions.
    #[nativeview_abi(offset = 76)]
    pub from_rgba: u32,
    /// Target packed RGBA8888 value for color transitions.
    #[nativeview_abi(offset = 80)]
    pub to_rgba: u32,
    /// Start index in `NvSceneView::anim_keyframes` (when `kind == NV_COMP_ANIM_KIND_KEYFRAME`).
    #[nativeview_abi(offset = 84)]
    pub keyframe_offset: u32,
    /// Number of [`NvAnimKeyframe`] entries in `NvSceneView::anim_keyframes`.
    #[nativeview_abi(offset = 88)]
    pub keyframe_count: u32,
    /// Reserved for future flags (`0`).
    #[nativeview_abi(offset = 92)]
    pub _reserved: u32,
}

const _: () = {
    assert!(size_of::<NvAnimKeyframe>() == NV_ANIM_KEYFRAME_SIZE);
    assert!(align_of::<NvAnimKeyframe>() == 4);
    assert!(offset_of!(NvAnimKeyframe, offset) == 0);
    assert!(offset_of!(NvAnimKeyframe, value_f32) == 4);
    assert!(offset_of!(NvAnimKeyframe, value_rgba) == 8);
    assert!(offset_of!(NvAnimKeyframe, easing_kind) == 12);
    assert!(offset_of!(NvAnimKeyframe, bezier_x1) == 16);
    assert!(offset_of!(NvAnimKeyframe, bezier_y2) == 28);

    assert!(size_of::<NvCompositorAnimation>() == NV_COMPOSITOR_ANIMATION_SIZE);
    assert!(align_of::<NvCompositorAnimation>() == 4);
    assert!(offset_of!(NvCompositorAnimation, node_id) == 0);
    assert!(offset_of!(NvCompositorAnimation, track_id) == 4);
    assert!(offset_of!(NvCompositorAnimation, generation) == 8);
    assert!(offset_of!(NvCompositorAnimation, property) == 12);
    assert!(offset_of!(NvCompositorAnimation, duration_ms) == 20);
    assert!(offset_of!(NvCompositorAnimation, iterations) == 32);
    assert!(offset_of!(NvCompositorAnimation, spring_mass) == 52);
    assert!(offset_of!(NvCompositorAnimation, from_f32) == 68);
    assert!(offset_of!(NvCompositorAnimation, keyframe_offset) == 84);
    assert!(offset_of!(NvCompositorAnimation, keyframe_count) == 88);
    assert!(offset_of!(NvCompositorAnimation, _reserved) == 92);
};
