//! Declarative Hybrid FFI specification for `nativeview-motion`.
//!
//! Pure deterministic physics, clock, keyframe, stagger, timeline, and drag solver shared across
//! Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript via a single Rust implementation.
//! Scene-graph transitions, FLIP layout projection, and `view!` signal hooks stay Rust-internal.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "motion")]
pub mod ffi {
    /// System or user reduced-motion preference driving snapping across springs and transitions.
    #[nv_hybrid_enum]
    pub enum MotionPreference {
        /// Full motion animations enabled.
        Full = 0,
        /// Reduced motion active; instant-capable transitions snap directly to their targets.
        Reduce = 1,
    }

    /// Jump behavior for discrete stepped easing curves.
    #[nv_hybrid_enum]
    pub enum StepPosition {
        /// Jumps immediately at `t = 0.0`.
        JumpStart = 0,
        /// Holds the initial value until the first interval ends.
        JumpEnd = 1,
        /// Neither jumps at `t = 0.0` nor at `t = 1.0` (requires `count >= 2`).
        JumpNone = 2,
        /// Jumps at both `t = 0.0` and `t = 1.0`.
        JumpBoth = 3,
    }

    /// Which axes a drag solver tracks.
    #[nv_hybrid_enum]
    pub enum DragAxis {
        /// Horizontal axis only.
        X = 0,
        /// Vertical axis only.
        Y = 1,
        /// Both horizontal and vertical axes.
        Both = 2,
    }

    /// Closed-form damped harmonic oscillator spring parameters.
    #[nv_hybrid_struct]
    pub struct SpringSpec {
        /// Spring stiffness constant (`k > 0`).
        pub stiffness: f32,
        /// Spring damping constant (`c >= 0`).
        pub damping: f32,
        /// Simulated mass (`m > 0`).
        pub mass: f32,
        /// Displacement threshold below which the spring snaps to rest.
        pub rest_displacement: f32,
        /// Velocity threshold below which the spring snaps to rest.
        pub rest_velocity: f32,
    }

    /// Exponential deceleration physics parameters for momentum coasts.
    #[nv_hybrid_struct]
    pub struct DecaySpec {
        /// Per-millisecond velocity retention factor (e.g. `0.998` for Apple UIScrollView normal).
        pub deceleration_per_ms: f32,
        /// Velocity threshold (units/s) below which momentum settles.
        pub stop_velocity_eps: f32,
        /// Maximum clamped initial velocity (units/s).
        pub max_velocity: f32,
    }

    /// Asymptotic rubber-band overscroll resistance parameters.
    #[nv_hybrid_struct]
    pub struct RubberBandSpec {
        /// Elasticity coefficient (`0.55` on Apple platforms).
        pub c: f32,
        /// Minimum viewport dimension floor in logical pixels.
        pub min_viewport: f32,
    }

    /// Timing curve mapping normalized progress in `[0.0, 1.0]` to eased progress.
    #[nv_hybrid_tagged_enum]
    pub enum EasingCurve {
        /// Constant-rate linear interpolation.
        Linear,
        /// Standard CSS `ease` cubic bezier `(0.25, 0.1, 0.25, 1.0)`.
        Ease,
        /// Standard CSS `ease-in` cubic bezier `(0.42, 0.0, 1.0, 1.0)`.
        EaseIn,
        /// Standard CSS `ease-out` cubic bezier `(0.0, 0.0, 0.58, 1.0)`.
        EaseOut,
        /// Standard CSS `ease-in-out` cubic bezier `(0.42, 0.0, 0.58, 1.0)`.
        EaseInOut,
        /// Custom cubic bezier curve with control points `(x1, y1)` and `(x2, y2)`.
        CubicBezier {
            x1: f32,
            y1: f32,
            x2: f32,
            y2: f32,
        },
        /// Discrete stepped curve with `count` intervals and jump placement `position`.
        Step {
            count: u32,
            position: StepPosition,
        },
        /// Damped spring step response time-scaled to its settle duration.
        Spring(SpringSpec),
    }

    /// Origin item for staggered delay cascades.
    #[nv_hybrid_tagged_enum]
    pub enum StaggerFrom {
        /// First item starts first.
        First,
        /// Last item starts first.
        Last,
        /// Middle item starts first.
        Center,
        /// Specific zero-based item index starts first (clamped to group size).
        Index(u32),
    }

    /// Instantaneous position and velocity sample from a physics curve.
    #[nv_hybrid_struct]
    pub struct MotionEvalSample {
        /// Evaluated scalar position.
        pub value: f32,
        /// Evaluated instantaneous velocity (units/s).
        pub velocity: f32,
    }

    /// Evaluated state of one named track inside a motion clock or timeline.
    #[nv_hybrid_struct]
    pub struct MotionTrackSample {
        /// Track key name.
        pub key: String,
        /// Current scalar value.
        pub value: f32,
        /// Current scalar velocity (units/s).
        pub velocity: f32,
        /// True once the track has settled at its target.
        pub settled: bool,
    }

    /// Summary returned by advancing the motion clock by `dt_s`.
    #[nv_hybrid_struct]
    pub struct TickResult {
        /// True while at least one track remains active after this tick.
        pub active: bool,
        /// Current samples for all tracked keys stepped during this tick.
        pub samples: Vec<MotionTrackSample>,
        /// Keys that transitioned to settled on this tick.
        pub completed: Vec<String>,
    }

    /// One scalar stop along a normalized `[0.0, 1.0]` keyframe curve.
    #[nv_hybrid_struct]
    pub struct KeyframeStop {
        /// Normalized stop offset in `[0.0, 1.0]`.
        pub offset: f32,
        /// Output scalar value at `offset`.
        pub value: f32,
        /// Easing curve applied to the segment starting at this stop.
        pub easing: EasingCurve,
    }

    /// One scheduled timed segment in a pure multi-track timeline evaluation.
    #[nv_hybrid_struct]
    pub struct TimelineStepInput {
        /// Named track targeted by this segment.
        pub track: String,
        /// Segment start time in milliseconds.
        pub start_ms: u32,
        /// Segment duration in milliseconds.
        pub duration_ms: u32,
        /// Starting scalar value at `start_ms`.
        pub from: f32,
        /// Ending scalar value at `start_ms + duration_ms`.
        pub to: f32,
        /// Easing curve applied across the segment.
        pub easing: EasingCurve,
    }

    /// Two-dimensional clamping bounds for drag physics.
    #[nv_hybrid_struct]
    pub struct DragBounds {
        /// Minimum horizontal coordinate (use negative infinity for unbounded).
        pub min_x: f32,
        /// Maximum horizontal coordinate (use positive infinity for unbounded).
        pub max_x: f32,
        /// Minimum vertical coordinate (use negative infinity for unbounded).
        pub min_y: f32,
        /// Maximum vertical coordinate (use positive infinity for unbounded).
        pub max_y: f32,
    }

    /// Configuration for the stateful rubber-band, momentum, and snap-point drag physics solver.
    #[nv_hybrid_struct]
    pub struct DragConfig {
        /// Active drag axes (`X`, `Y`, or `Both`).
        pub axis: DragAxis,
        /// Clamping rectangle for resting positions.
        pub bounds: DragBounds,
        /// Optional rubber-band resistance beyond bounds (empty = hard clamp).
        pub elastic: Option<RubberBandSpec>,
        /// Viewport span in logical pixels used by rubber-band resistance.
        pub elastic_viewport: f32,
        /// Optional momentum decay parameters applied on release.
        pub momentum: Option<DecaySpec>,
        /// Spring used to settle from overscroll or toward snap points.
        pub spring: SpringSpec,
        /// Optional horizontal snap detents.
        pub snap_points_x: Vec<f32>,
        /// Optional vertical snap detents.
        pub snap_points_y: Vec<f32>,
    }

    /// Snapshot of the stateful drag physics solver.
    #[nv_hybrid_struct]
    pub struct DragState {
        /// Current horizontal position.
        pub x: f32,
        /// Current vertical position.
        pub y: f32,
        /// Current horizontal velocity (units/s).
        pub velocity_x: f32,
        /// Current vertical velocity (units/s).
        pub velocity_y: f32,
        /// Projected or active resting horizontal target.
        pub target_x: f32,
        /// Projected or active resting vertical target.
        pub target_y: f32,
        /// True while a contact is actively dragging.
        pub dragging: bool,
        /// True while release momentum or spring settling is still running.
        pub settling: bool,
    }

    /// Pure physics, motion-clock, stagger, timeline, and drag solver service.
    #[nv_hybrid_module(
        name = "Motion",
        binding = "direct",
        impl = "rust"
    )]
    pub trait MotionSpec {
        /// Sets the active reduced-motion preference for clock tracks.
        fn set_preference(&mut self, preference: MotionPreference);

        /// Returns the active reduced-motion preference.
        fn preference(&self) -> MotionPreference;

        /// Pauses or resumes time progression in `tick`.
        fn set_paused(&mut self, paused: bool);

        /// Sets the time-dilation scale applied to `dt_s` in `tick` (negative values clamp to `0.0`).
        fn set_time_scale(&mut self, scale: f32);

        /// Starts or retargets a named damped-spring track from `from` to `to` with `initial_velocity`.
        fn animate_spring(
            &mut self,
            key: String,
            spec: SpringSpec,
            from: f32,
            to: f32,
            initial_velocity: f32,
        );

        /// Starts or replaces a named timed eased transition track.
        fn animate_timed(
            &mut self,
            key: String,
            duration_s: f32,
            delay_s: f32,
            easing: EasingCurve,
            from: f32,
            to: f32,
        );

        /// Sets a named track immediately to `value` as settled.
        fn set_immediate(&mut self, key: String, value: f32);

        /// Removes a named track from the clock. Returns true when it existed.
        fn remove_track(&mut self, key: String) -> bool;

        /// Clears all tracks and resets drag state.
        fn clear(&mut self);

        /// Advances all active tracks by `dt_s` seconds, returning updated samples and newly completed keys.
        fn tick(&mut self, dt_s: f32) -> TickResult;

        /// Returns the current scalar value of track `key`, or empty if absent.
        fn value(&self, key: String) -> Option<f32>;

        /// Returns the current velocity of track `key`, or empty if absent.
        fn velocity(&self, key: String) -> Option<f32>;

        /// Returns true when at least one track is currently active.
        fn has_active(&self) -> bool;

        /// Constructs a `SpringSpec` from perceptual `duration_s` and `bounce` in `[-1.0, 1.0]`.
        fn spring_from_duration_bounce(&self, duration_s: f32, bounce: f32) -> SpringSpec;

        /// Computes the settle duration in seconds for a unit step under `spec`.
        fn spring_settle_duration_s(&self, spec: SpringSpec) -> f32;

        /// Evaluates a damped spring at elapsed time `t_s` without mutating clock state.
        fn eval_spring(
            &self,
            spec: SpringSpec,
            from: f32,
            to: f32,
            initial_velocity: f32,
            t_s: f32,
        ) -> MotionEvalSample;

        /// Evaluates an `EasingCurve` at normalized progress `t` in `[0.0, 1.0]`.
        fn eval_easing(&self, easing: EasingCurve, t: f32) -> f32;

        /// Evaluates exponential momentum decay at elapsed time `t_s`.
        fn eval_decay(
            &self,
            spec: DecaySpec,
            start_pos: f32,
            initial_velocity: f32,
            t_s: f32,
        ) -> MotionEvalSample;

        /// Returns the total resting travel distance of a decay coast starting at `velocity`.
        fn decay_projected_distance(&self, spec: DecaySpec, velocity: f32) -> f32;

        /// Maps raw overscroll pull distance to resisted visual displacement.
        fn eval_rubber_band(&self, spec: RubberBandSpec, raw: f32, viewport: f32) -> f32;

        /// Inverse rubber-band mapping from resisted visual displacement back to raw pull distance.
        fn eval_rubber_band_inverse(&self, spec: RubberBandSpec, visual: f32, viewport: f32) -> f32;

        /// Evaluates sorted keyframe stops at normalized `progress` in `[0.0, 1.0]`.
        fn eval_keyframes(&self, stops: Vec<KeyframeStop>, progress: f32) -> f32;

        /// Computes per-item stagger delays in milliseconds for `count` items.
        fn compute_stagger(
            &self,
            count: u32,
            delay_ms: u32,
            start_delay_ms: u32,
            from: StaggerFrom,
        ) -> Vec<u32>;

        /// Evaluates a pure multi-track timed schedule at `time_ms` and returns one sample per track.
        fn evaluate_timeline(
            &self,
            steps: Vec<TimelineStepInput>,
            time_ms: f32,
        ) -> Vec<MotionTrackSample>;

        /// Configures the stateful drag physics solver at `(initial_x, initial_y)`.
        fn drag_configure(&mut self, config: DragConfig, initial_x: f32, initial_y: f32);

        /// Starts a drag contact, catching any active release settle at its current position.
        fn drag_begin(&mut self) -> DragState;

        /// Updates the active drag by `(translation_x, translation_y)` since `drag_begin`.
        fn drag_update(&mut self, translation_x: f32, translation_y: f32) -> DragState;

        /// Releases the active drag with `(velocity_x, velocity_y)` (units/s) and begins momentum/spring settling.
        fn drag_release(&mut self, velocity_x: f32, velocity_y: f32) -> DragState;

        /// Advances any active post-release drag settle animation by `dt_s` seconds.
        fn drag_step(&mut self, dt_s: f32) -> DragState;
    }
}

pub use ffi::*;
