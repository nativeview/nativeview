//! Pure-WAAPI playback of motion values: compiles an
//! [`ActiveAnimation`](nativeview_motion::value::ActiveAnimation) (plus the derived mapping chain
//! of the bound value) into Web Animations keyframe plans, so the browser plays every
//! `with_spring` / `with_timing` / `with_decay` / `with_delay` / `with_sequence` / `with_repeat` /
//! `with_clamp` trajectory with no WASM frame loop.
//!
//! - Springs and decays are sampled with `nativeview_physics::{sample_spring_waapi_stops,
//!   sample_decay_waapi_stops}` (error-equidistributed stop times), and every stop value comes
//!   from the same closed-form `eval_node` native hosts step, so WAAPI linear playback follows
//!   the native trajectory.
//! - A top-level `with_repeat` becomes its own track with WAAPI `iterations` (`Infinity` allowed)
//!   and `direction: "alternate"` for `reverse`; what precedes it is a separate track that holds
//!   its last value (`fill: "forwards"`) until the repeat track starts at its `delay`.
//! - [`interrupt_at`] recovers the exact `(value, velocity)` from a running animation's
//!   `currentTime`, which the `wasm32` driver uses to seed the replacement animation.

#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(test)]
mod tests;

#[cfg(target_arch = "wasm32")]
pub use dom::install_motion_value_driver;

use nativeview_abi::ColorRgba;
use nativeview_motion::value::{
    clamp_state,
    ActiveAnimation, AnimationNode, ColorMapping, MotionChannel, MotionValueArena, MotionValueId,
    ScalarMapping, ValueKind, MAX_INTERPOLATE_STOPS,
};
use nativeview_physics::{
    sample_decay_waapi_stops, sample_spring_waapi_stops, DecayState, SpringState, WaapiStop,
};

/// Largest derived-mapping depth between a bound value and its animated root.
pub const MAX_CHAIN_DEPTH: usize = 8;
/// Stops sampled per eased (non-linear) timing segment.
const TIMING_STOPS: usize = 24;
/// Stops sampled per spring segment at most.
const SPRING_STOPS: usize = 64;
/// Stops sampled per decay segment at most.
const DECAY_STOPS: usize = 32;
/// Largest number of samples an unrolled repeat nested in a repeat body may produce.
const UNROLL_BUDGET: usize = 2048;
/// Uniform samples of a nested repeat whose unrolled body would exceed [`UNROLL_BUDGET`] (an
/// approximation: fast iterations lose detail).
const FALLBACK_STOPS: usize = 512;

/// A keyframe value: a scalar (px, unitless, degrees) or a color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WaapiValue {
    /// Scalar channel value.
    Scalar(f32),
    /// Color channel value.
    Color(ColorRgba),
}

/// One mapping step between an animated root and a bound value.
#[derive(Debug, Clone, Copy)]
pub enum ChainOp {
    /// Scalar mapping (`use_derived_scalar`).
    Scalar(ScalarMapping),
    /// Color mapping (`use_derived_color`, always last).
    Color(ColorMapping),
    /// Takes the velocity (`use_velocity`).
    Velocity,
}

/// Mapping chain from an animated root (a source or spring follower) to a bound value.
#[derive(Debug, Clone, Copy, Default)]
pub struct ValueChain {
    ops: [Option<ChainOp>; MAX_CHAIN_DEPTH],
    len: u8,
}

impl ValueChain {
    /// Appends `op` (ignored past [`MAX_CHAIN_DEPTH`]).
    #[inline]
    pub fn then(mut self, op: ChainOp) -> Self {
        if usize::from(self.len) < MAX_CHAIN_DEPTH {
            self.ops[usize::from(self.len)] = Some(op);
            self.len += 1;
        }
        self
    }

    /// Resolves bound value `id` to its animated root and the chain mapping the root onto it.
    pub fn resolve(arena: &MotionValueArena, id: MotionValueId) -> Option<(MotionValueId, Self)> {
        let mut reversed = [None; MAX_CHAIN_DEPTH];
        let mut depth = 0;
        let mut cur = id;
        loop {
            let op = match arena.kind(cur)? {
                ValueKind::Source | ValueKind::Spring { .. } | ValueKind::FrozenColor => break,
                ValueKind::Scalar { source, map } => (source, ChainOp::Scalar(map)),
                ValueKind::Color { source, map } => (source, ChainOp::Color(map)),
                ValueKind::Velocity { source } => (source, ChainOp::Velocity),
            };
            if depth == MAX_CHAIN_DEPTH {
                return None;
            }
            reversed[depth] = Some(op.1);
            depth += 1;
            cur = MotionValueId(op.0);
        }
        let chain = reversed[..depth].iter().rev().flatten().fold(Self::default(), |c, &op| c.then(op));
        Some((cur, chain))
    }

    /// Maps the root's `(value, velocity)` to the bound value.
    pub fn eval(&self, value: f32, velocity: f32) -> WaapiValue {
        let (mut v, mut vel) = (value, velocity);
        for op in self.ops[..usize::from(self.len)].iter().flatten() {
            match op {
                ChainOp::Scalar(map) => (v, vel) = (map.eval(v), map.velocity(v, vel)),
                ChainOp::Velocity => (v, vel) = (vel, 0.0),
                ChainOp::Color(map) => return WaapiValue::Color(map.eval(v)),
            }
        }
        WaapiValue::Scalar(v)
    }

    /// Whether the chain presents a velocity (`use_velocity`), whose sign flips when a repeat
    /// plays backwards.
    #[inline]
    pub fn uses_velocity(&self) -> bool {
        self.ops[..usize::from(self.len)].iter().flatten().any(|op| matches!(op, ChainOp::Velocity))
    }

    /// Root values at which the chain's output bends (lookup-table breakpoints mapped back
    /// through preceding affine steps), written into `out`; `None` when the chain is not
    /// piecewise linear in the root value (a `Map` function or two stacked tables). A linear
    /// root trajectory played through the chain is exact with keyframes at these crossings.
    pub fn linear_knots(&self, out: &mut [f32; MAX_INTERPOLATE_STOPS]) -> Option<usize> {
        // `current = scale * root + offset` until the first table.
        let (mut scale, mut offset) = (1.0_f32, 0.0_f32);
        let mut n = 0;
        let mut table = false;
        for op in self.ops[..usize::from(self.len)].iter().flatten() {
            let input = match op {
                ChainOp::Scalar(ScalarMapping::Affine { scale: s, offset: o }) => {
                    (scale, offset) = (scale * s, offset * s + o);
                    continue;
                }
                // The velocity of a linear trajectory is constant: nothing after it bends.
                ChainOp::Velocity => break,
                ChainOp::Scalar(ScalarMapping::Interpolate(lut)) => lut.input(),
                ChainOp::Color(ColorMapping::Interpolate(lut)) => lut.input(),
                ChainOp::Scalar(ScalarMapping::Map(_)) | ChainOp::Color(ColorMapping::Map(_)) => return None,
            };
            if std::mem::replace(&mut table, true) {
                return None;
            }
            if scale != 0.0 {
                for &x in input {
                    out[n] = (x - offset) / scale;
                    n += 1;
                }
            }
        }
        Some(n)
    }
}

/// WAAPI `direction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaapiDirection {
    /// `"normal"`.
    Normal,
    /// `"alternate"` (odd iterations play backwards).
    Alternate,
}

/// WAAPI `fill`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaapiFill {
    /// `"none"`.
    None,
    /// `"forwards"`: the last keyframe holds after the track ends.
    Forwards,
}

/// One keyframe: `{ offset, <property>: value }` (linear easing between keyframes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaapiKeyframe {
    /// Normalized offset in `[0, 1]`, non-decreasing.
    pub offset: f64,
    /// Property value.
    pub value: WaapiValue,
}

/// One `element.animate(keyframes, options)` call.
#[derive(Debug, Clone, PartialEq)]
pub struct WaapiKeyframePlan {
    /// Start offset from the plan's launch (WAAPI `delay`), in ms.
    pub delay_ms: f64,
    /// One iteration's duration in ms.
    pub duration_ms: f64,
    /// Iteration count (`f64::INFINITY` for an infinite repeat).
    pub iterations: f64,
    /// Playback direction.
    pub direction: WaapiDirection,
    /// Fill mode.
    pub fill: WaapiFill,
    /// Keyframes of one iteration.
    pub keyframes: Vec<WaapiKeyframe>,
}

/// Every track of one compiled animation, launched together (later tracks take over at their
/// `delay`), plus the value the animation rests at.
#[derive(Debug, Clone, PartialEq)]
pub struct WaapiAnimationPlan {
    /// Tracks in launch order.
    pub tracks: Vec<WaapiKeyframePlan>,
    /// Resting value (`None` for an infinite repeat).
    pub end: Option<WaapiValue>,
    /// Total duration in ms (`f64::INFINITY` for an infinite repeat).
    pub total_ms: f64,
}

/// Exact `(value, velocity)` of `active` at `elapsed_s` seconds after its start — the state a
/// replacement animation starts from when a WAAPI animation is interrupted at
/// `currentTime / 1000`.
#[inline]
pub fn interrupt_at(active: &ActiveAnimation, elapsed_s: f32) -> (f32, f32) {
    active.eval_at(elapsed_s)
}

/// Wall-clock `setTimeout` delay (ms) until an unbound finite animation finishes (`None` when
/// `total_ms` is non-finite or negative; `Some(0)` once `elapsed_ms >= total_ms`).
pub fn unbound_timeout_delay_ms(total_ms: f64, elapsed_ms: f64, time_scale: f32) -> Option<i32> {
    if !total_ms.is_finite() || total_ms < 0.0 {
        return None;
    }
    let elapsed = if elapsed_ms.is_finite() { elapsed_ms.max(0.0) } else { 0.0 };
    let remaining = (total_ms - elapsed).max(0.0);
    let scale = if time_scale.is_finite() { f64::from(time_scale).max(1e-4) } else { 1.0 };
    let delay = (remaining / scale).ceil();
    Some(delay.clamp(0.0, f64::from(i32::MAX)) as i32)
}

/// CSS property and value formatting of a bound channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelCss {
    /// CSS property name.
    pub property: &'static str,
    /// Property key of WAAPI keyframe objects (camelCase; custom properties unchanged).
    pub keyframe_key: &'static str,
    /// Unit appended to scalar values (`""` for unitless and colors).
    pub unit: &'static str,
}

/// How `channel` is written on the Web. Transform channels animate registered custom properties
/// composed by `translate` / `scale` / `rotate` (see [`TRANSFORM_STYLE`]) so each channel plays
/// independently; the rest animate their CSS property directly.
pub const fn channel_css(channel: MotionChannel) -> ChannelCss {
    let (property, keyframe_key, unit) = match channel {
        MotionChannel::TranslateX => ("--nv-mv-tx", "--nv-mv-tx", "px"),
        MotionChannel::TranslateY => ("--nv-mv-ty", "--nv-mv-ty", "px"),
        MotionChannel::ScaleX => ("--nv-mv-sx", "--nv-mv-sx", ""),
        MotionChannel::ScaleY => ("--nv-mv-sy", "--nv-mv-sy", ""),
        MotionChannel::RotateDeg => ("--nv-mv-r", "--nv-mv-r", "deg"),
        MotionChannel::RotateX => ("--nv-mv-rx", "--nv-mv-rx", "deg"),
        MotionChannel::RotateY => ("--nv-mv-ry", "--nv-mv-ry", "deg"),
        MotionChannel::TranslateZ => ("--nv-mv-tz", "--nv-mv-tz", "px"),
        MotionChannel::Perspective => ("--nv-mv-p", "--nv-mv-p", "px"),
        MotionChannel::Opacity => ("opacity", "opacity", ""),
        MotionChannel::BorderRadius => ("border-radius", "borderRadius", "px"),
        MotionChannel::Background => ("background-color", "backgroundColor", ""),
        MotionChannel::BorderColor => ("border-color", "borderColor", ""),
        MotionChannel::TextColor => ("color", "color", ""),
    };
    ChannelCss { property, keyframe_key, unit }
}

/// `@property` registrations of the transform custom properties (typed, so WAAPI interpolates
/// them numerically).
pub const TRANSFORM_PROPERTIES_CSS: &str = "@property --nv-mv-tx{syntax:'<length>';inherits:false;initial-value:0px}\
@property --nv-mv-ty{syntax:'<length>';inherits:false;initial-value:0px}\
@property --nv-mv-tz{syntax:'<length>';inherits:false;initial-value:0px}\
@property --nv-mv-sx{syntax:'<number>';inherits:false;initial-value:1}\
@property --nv-mv-sy{syntax:'<number>';inherits:false;initial-value:1}\
@property --nv-mv-r{syntax:'<angle>';inherits:false;initial-value:0deg}\
@property --nv-mv-rx{syntax:'<angle>';inherits:false;initial-value:0deg}\
@property --nv-mv-ry{syntax:'<angle>';inherits:false;initial-value:0deg}\
@property --nv-mv-p{syntax:'<length>';inherits:false;initial-value:0px}";

/// Declarations composing the transform custom properties on a bound element, one per
/// [`transform_group`] (each held by a zero-duration animation while a channel of its group is
/// bound, never written inline). They compose on top of the backend's `transform` declaration;
/// an unbound group keeps its stylesheet value.
pub const TRANSFORM_STYLE: [(&str, &str); 5] = [
    ("translate", "var(--nv-mv-tx) var(--nv-mv-ty) var(--nv-mv-tz)"),
    ("scale", "var(--nv-mv-sx) var(--nv-mv-sy)"),
    ("rotate", "var(--nv-mv-r)"),
    ("transform", "rotateX(var(--nv-mv-rx)) rotateY(var(--nv-mv-ry))"),
    ("perspective", "var(--nv-mv-p)"),
];

/// Index into [`TRANSFORM_STYLE`] of a transform channel's CSS property (`None` otherwise).
#[inline]
pub const fn transform_group(channel: MotionChannel) -> Option<usize> {
    const GROUPS: [Option<usize>; MotionChannel::ALL.len()] = {
        let mut t = [None; MotionChannel::ALL.len()];
        t[MotionChannel::TranslateX as usize] = Some(0);
        t[MotionChannel::TranslateY as usize] = Some(0);
        t[MotionChannel::TranslateZ as usize] = Some(0);
        t[MotionChannel::ScaleX as usize] = Some(1);
        t[MotionChannel::ScaleY as usize] = Some(1);
        t[MotionChannel::RotateDeg as usize] = Some(2);
        t[MotionChannel::RotateX as usize] = Some(3);
        t[MotionChannel::RotateY as usize] = Some(3);
        t[MotionChannel::Perspective as usize] = Some(4);
        t
    };
    GROUPS[channel as usize]
}

/// Formats `value` for `channel` as a CSS value (`"12.5px"`, `"0.4"`, `"rgba(255,0,0,0.5)"`).
pub fn format_channel_value(channel: MotionChannel, value: WaapiValue, out: &mut String) {
    match value {
        WaapiValue::Scalar(v) => {
            let v = match channel {
                MotionChannel::Opacity => v.clamp(0.0, 1.0),
                MotionChannel::BorderRadius => v.max(0.0),
                _ => v,
            };
            let v = if v.is_finite() { v } else { 0.0 };
            match channel {
                MotionChannel::ScaleX | MotionChannel::ScaleY => {
                    nativeview_abi::num::write_f32_fixed(out, v, 5);
                }
                _ => nativeview_abi::num::write_f32(out, v),
            }
            out.push_str(channel_css(channel).unit);
        }
        WaapiValue::Color(c) => {
            out.push_str("rgba(");
            nativeview_abi::num::write_u64(out, u64::from(c.r));
            out.push(',');
            nativeview_abi::num::write_u64(out, u64::from(c.g));
            out.push(',');
            nativeview_abi::num::write_u64(out, u64::from(c.b));
            out.push(',');
            nativeview_abi::num::write_f32(out, f32::from(c.a) / 255.0);
            out.push(')');
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    t: f32,
    v: f32,
    vel: f32,
}

/// Appends `s`, keeping times non-decreasing (segment seams computed by different float paths
/// may differ by an ulp; WAAPI rejects decreasing offsets) and dropping exact repeats. A
/// same-time sample with another velocity stays: it is the jump where a reversed iteration
/// starts.
#[inline]
fn push(out: &mut Vec<Sample>, mut s: Sample) {
    if let Some(last) = out.last() {
        s.t = s.t.max(last.t);
        if last.t == s.t && last.v.to_bits() == s.v.to_bits() && last.vel.to_bits() == s.vel.to_bits() {
            return;
        }
    }
    out.push(s);
}

/// `s` (a sample of a body lasting `d`) played backwards in the iteration starting at `base`.
#[inline]
fn reversed(s: &Sample, base: f32, d: f32) -> Sample {
    Sample { t: base + (d - s.t), v: s.v, vel: -s.vel }
}

/// Appends the reversed copy of `body` (lasting `d`), making one forward + backward cycle.
fn append_reversed(body: &mut Vec<Sample>, d: f32) {
    for i in (0..body.len()).rev() {
        let s = reversed(&body[i], d, d);
        push(body, s);
    }
}

/// Compiles `active` (from its start) mapped through `chain` into WAAPI tracks.
pub fn compile_waapi_track(active: &ActiveAnimation, chain: &ValueChain) -> WaapiAnimationPlan {
    let mut c = Compiler {
        active,
        chain,
        tracks: Vec::new(),
        cur: Vec::new(),
        cur_start: 0.0,
        ended: false,
    };
    let root = active.animation().root();
    c.emit(root, 0.0, (f32::NEG_INFINITY, f32::INFINITY));
    let total = active.duration_s();
    if !c.ended {
        c.flush(total);
    }
    let end = active
        .final_value()
        .map(|_| {
            let span = active.span(root);
            chain.eval(span.end, span.end_velocity)
        });
    WaapiAnimationPlan {
        tracks: c.tracks,
        end,
        total_ms: f64::from(total) * 1000.0,
    }
}

struct Compiler<'a> {
    active: &'a ActiveAnimation,
    chain: &'a ValueChain,
    tracks: Vec<WaapiKeyframePlan>,
    cur: Vec<Sample>,
    cur_start: f32,
    ended: bool,
}

impl Compiler<'_> {
    #[inline]
    fn node(&self, idx: u8) -> AnimationNode {
        self.active.animation().nodes()[usize::from(idx)]
    }

    /// Top-level emission: a repeat becomes its own iterated track.
    fn emit(&mut self, idx: u8, t0: f32, clamp: (f32, f32)) {
        if self.ended {
            return;
        }
        match self.node(idx) {
            AnimationNode::Then { first, second } => {
                self.emit(first, t0, clamp);
                self.emit(second, t0 + self.active.span(first).duration_s, clamp);
            }
            AnimationNode::Clamp { min, max, inner } => {
                self.emit(inner, t0, (clamp.0.max(min), clamp.1.min(max)));
            }
            AnimationNode::Repeat { inner, repeat, reverse } => {
                let d = self.active.span(inner).duration_s;
                let iterations = match repeat {
                    nativeview_motion::value::Repeat::Finite(n) => f64::from(n),
                    nativeview_motion::value::Repeat::Infinite => f64::INFINITY,
                };
                if !d.is_finite() {
                    return self.emit(inner, t0, clamp);
                }
                if d <= 0.0 || iterations == 0.0 {
                    let span = self.active.span(idx);
                    let (v, vel) = clamp_state((span.end, span.end_velocity), clamp.0, clamp.1);
                    return push(&mut self.cur, Sample { t: t0, v, vel });
                }
                self.flush(t0);
                let mut body = Vec::new();
                self.emit_body(inner, 0.0, clamp, &mut body);
                if reverse && self.chain.uses_velocity() {
                    // `alternate` replays forward keyframes backwards, which cannot negate a
                    // presented velocity: play explicit forward + reversed cycles, and an odd
                    // count's last forward iteration as its own track (a fractional cycle would
                    // rest on the reversed side of the turn's same-offset keyframes).
                    let forward = self.keyframes(&body, 0.0, d);
                    append_reversed(&mut body, d);
                    let cycles = (iterations / 2.0).floor();
                    if cycles > 0.0 {
                        let keyframes = self.keyframes(&body, 0.0, 2.0 * d);
                        self.push_track(t0, 2.0 * d, cycles, WaapiDirection::Normal, keyframes);
                    }
                    if iterations.is_finite() && iterations % 2.0 == 1.0 {
                        self.push_track(t0 + 2.0 * d * cycles as f32, d, 1.0, WaapiDirection::Normal, forward);
                    }
                } else {
                    let keyframes = self.keyframes(&body, 0.0, d);
                    let direction = if reverse { WaapiDirection::Alternate } else { WaapiDirection::Normal };
                    self.push_track(t0, d, iterations, direction, keyframes);
                }
                if iterations.is_finite() {
                    self.cur_start = t0 + d * iterations as f32;
                } else {
                    self.ended = true;
                }
            }
            _ => {
                let mut cur = std::mem::take(&mut self.cur);
                self.emit_body(idx, t0, clamp, &mut cur);
                self.cur = cur;
            }
        }
    }

    fn push_track(&mut self, t0: f32, d: f32, iterations: f64, direction: WaapiDirection, keyframes: Vec<WaapiKeyframe>) {
        self.tracks.push(WaapiKeyframePlan {
            delay_ms: f64::from(t0) * 1000.0,
            duration_ms: f64::from(d) * 1000.0,
            iterations,
            direction,
            fill: WaapiFill::Forwards,
            keyframes,
        });
    }

    /// Closes the samples collected since `cur_start` into a one-shot track ending at `end`.
    fn flush(&mut self, end: f32) {
        let samples = std::mem::take(&mut self.cur);
        let start = self.cur_start;
        self.cur_start = end;
        if samples.is_empty() || end <= start {
            return;
        }
        let keyframes = self.keyframes(&samples, start, end - start);
        self.push_track(start, end - start, 1.0, WaapiDirection::Normal, keyframes);
    }

    fn keyframes(&self, samples: &[Sample], start: f32, duration: f32) -> Vec<WaapiKeyframe> {
        let mut out = Vec::with_capacity(samples.len().max(2));
        let mut floor = 0.0;
        for s in samples {
            let offset = (f64::from(s.t - start) / f64::from(duration)).clamp(floor, 1.0);
            floor = offset;
            out.push(WaapiKeyframe { offset, value: self.chain.eval(s.v, s.vel) });
        }
        if let (Some(first), Some(last)) = (out.first().copied(), out.last().copied()) {
            if first.offset > 0.0 {
                out.insert(0, WaapiKeyframe { offset: 0.0, value: first.value });
            }
            if last.offset < 1.0 {
                out.push(WaapiKeyframe { offset: 1.0, value: last.value });
            }
        }
        out
    }

    #[inline]
    fn sample(&self, idx: u8, t: f32, t0: f32, clamp: (f32, f32), out: &mut Vec<Sample>) {
        let (v, vel) = self.active.eval_node(idx, t);
        let (v, vel) = clamp_state((v, vel), clamp.0, clamp.1);
        push(out, Sample { t: t0 + t, v, vel });
    }

    /// `n` uniform samples of node `idx` over `[0, d]`.
    fn sample_uniform(&self, idx: u8, d: f32, t0: f32, clamp: (f32, f32), n: usize, out: &mut Vec<Sample>) {
        for i in 0..n {
            self.sample(idx, d * i as f32 / (n - 1) as f32, t0, clamp, out);
        }
    }

    /// Emits node `idx` into one sample list (repeats unrolled or sampled uniformly).
    fn emit_body(&self, idx: u8, t0: f32, clamp: (f32, f32), out: &mut Vec<Sample>) {
        let span = self.active.span(idx);
        let d = span.duration_s;
        if d <= 0.0 {
            let (v, vel) = clamp_state((span.end, span.end_velocity), clamp.0, clamp.1);
            return push(out, Sample { t: t0, v, vel });
        }
        match self.node(idx) {
            AnimationNode::Spring { spec, .. } => {
                // `span.end` is the sanitized target the player settles on.
                let state = SpringState::with_velocity(span.start, span.start_velocity, span.end);
                let mut stops = [WaapiStop::default(); SPRING_STOPS];
                let (n, _) = sample_spring_waapi_stops(&state, &spec, &mut stops);
                for stop in &stops[..n] {
                    self.sample(idx, stop.offset * d, t0, clamp, out);
                }
            }
            AnimationNode::Decay { spec, min, max, .. } => {
                let state = DecayState::new(span.start, span.start_velocity);
                let mut stops = [WaapiStop::default(); DECAY_STOPS];
                let (n, _) = sample_decay_waapi_stops(&state, &spec, Some((min, max)), &mut stops);
                for stop in &stops[..n] {
                    self.sample(idx, stop.offset * d, t0, clamp, out);
                }
            }
            AnimationNode::Timing { easing: nativeview_motion::EasingCurve::Linear, .. } => {
                // Linear in time: exact with keyframes where the value crosses a clamp bound or
                // a mapping breakpoint (WAAPI interpolates linearly in between).
                let mut knots = [0.0; MAX_INTERPOLATE_STOPS];
                let Some(n) = self.chain.linear_knots(&mut knots) else {
                    return self.sample_uniform(idx, d, t0, clamp, TIMING_STOPS, out);
                };
                let (from, to) = (span.start, span.end);
                let mut times = [0.0_f32; MAX_INTERPOLATE_STOPS + 2];
                let mut m = 0;
                if from != to {
                    for x in knots[..n].iter().chain(&[clamp.0, clamp.1]) {
                        let t = (x - from) / (to - from) * d;
                        if t > 0.0 && t < d {
                            times[m] = t;
                            m += 1;
                        }
                    }
                }
                times[..m].sort_unstable_by(f32::total_cmp);
                self.sample(idx, 0.0, t0, clamp, out);
                for &t in &times[..m] {
                    self.sample(idx, t, t0, clamp, out);
                }
                self.sample(idx, d, t0, clamp, out);
            }
            AnimationNode::Timing { .. } => self.sample_uniform(idx, d, t0, clamp, TIMING_STOPS, out),
            AnimationNode::Hold { .. } => {
                self.sample(idx, 0.0, t0, clamp, out);
                self.sample(idx, d, t0, clamp, out);
            }
            AnimationNode::Then { first, second } => {
                self.emit_body(first, t0, clamp, out);
                self.emit_body(second, t0 + self.active.span(first).duration_s, clamp, out);
            }
            AnimationNode::Clamp { min, max, inner } => {
                self.emit_body(inner, t0, (clamp.0.max(min), clamp.1.min(max)), out);
            }
            AnimationNode::Repeat { inner, reverse, .. } => {
                let body_d = self.active.span(inner).duration_s;
                if !body_d.is_finite() || !d.is_finite() {
                    // Inside a repeat body only the first iteration of an unbounded repeat is
                    // reachable within one outer iteration's (finite) window.
                    return self.emit_body(inner, t0, clamp, out);
                }
                let mut body = Vec::new();
                self.emit_body(inner, 0.0, clamp, &mut body);
                let n = (d / body_d).round() as usize;
                if body.len().saturating_mul(n) > UNROLL_BUDGET {
                    return self.sample_uniform(idx, d, t0, clamp, FALLBACK_STOPS, out);
                }
                for k in 0..n {
                    let base = t0 + body_d * k as f32;
                    if reverse && k % 2 == 1 {
                        for s in body.iter().rev() {
                            push(out, reversed(s, base, body_d));
                        }
                    } else {
                        for s in &body {
                            push(out, Sample { t: base + s.t, ..*s });
                        }
                    }
                }
            }
        }
    }
}
