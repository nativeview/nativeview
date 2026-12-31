//! Shared numeric kernels, C1/C2 Hermite tapers, tempered recency decay,
//! zero-copy circular sample views, and velocity bounds for `DragVelocity`.

use nativeview_physics::VelocityTrackerConfig;

pub(super) const DRAG: VelocityTrackerConfig = VelocityTrackerConfig::DRAG;
pub(super) const MIN_US: u64 = DRAG.min_dt_ms.as_u64() * 1_000;
pub(super) const WINDOW_US: u64 = DRAG.pause_reset_ms.as_u64() * 1_000;
/// Age (us) at which samples begin C1 tapering toward zero weight (`WINDOW_US`).
pub(super) const WIN_LO_US: f64 = WINDOW_US as f64;
/// Hard ring-buffer eviction age (us): `16 ms` C1 taper past `WINDOW_US` preserves
/// full 6-frame 60 Hz windows (`age == 100_000`) while guaranteeing `0.00 dp/s` eviction.
pub(super) const EVICT_US: u64 = WINDOW_US + 16_000;
/// Held-frame span (one 60 Hz frame) when a lift arrives shortly after the final move.
pub(super) const RECENT_US: u64 = 16_667;
/// Power-of-two lossless ring-buffer capacity (`256` samples covers `2,200 Hz` across `116 ms`).
pub(super) const RAW_CAP: usize = 256;
pub(super) const RAW_MASK: usize = RAW_CAP - 1;
/// Capacity fullness ramp start (`224..256`) so `> 2,200 Hz` streams fade `s[0]` to `0` before eviction.
const CAP_FADE_START: f64 = (RAW_CAP - 32) as f64;
const CAP_TAIL_LEN: f64 = 24.0;
/// Convex Gaussian-to-tempered-Gaussian kernel parameters: exact Gaussian to `O(a^6)` across
/// normal frames while keeping `37.5..100 ms` burst anchors well-conditioned.
const KERNEL_K: f64 = 14.0;
const KERNEL_BETA: f64 = 0.14;
/// Fraction of an unobserved held-back lift interval attributed to the lift itself.
const LIFT_HOLD_BETA: f64 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Mark { pub(super) pos: f32, pub(super) us: u64 }

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct RawSample { pub(super) pos: f32, pub(super) rel_us: u32 }
impl RawSample { pub(super) const ZERO: Self = Self { pos: 0.0, rel_us: 0 }; }

/// Zero-copy view into the circular raw-sample buffer (eliminates per-sample stack flattening).
#[derive(Clone, Copy)]
pub(super) struct RingSlice<'a> {
    samples: &'a [RawSample; RAW_CAP], head: usize, len: usize, base_us: u64,
}

impl<'a> RingSlice<'a> {
    #[inline(always)]
    pub(super) const fn new(samples: &'a [RawSample; RAW_CAP], head: usize, len: usize, base_us: u64) -> Self {
        Self { samples, head, len, base_us }
    }
    #[inline(always)] pub(super) const fn len(&self) -> usize { self.len }
    #[inline(always)]
    pub(super) const fn raw_parts(&self) -> (&'a [RawSample; RAW_CAP], usize, usize, u64) {
        (self.samples, self.head, self.len, self.base_us)
    }
    #[inline(always)] fn get(&self, i: usize) -> RawSample { self.samples[(self.head + i) & RAW_MASK] }
    #[inline(always)] pub(super) fn pos(&self, i: usize) -> f32 { self.get(i).pos }
    #[inline(always)] pub(super) fn us(&self, i: usize) -> u64 { self.base_us.saturating_add(u64::from(self.get(i).rel_us)) }
    #[inline(always)]
    pub(super) fn mark(&self, i: usize) -> Mark {
        let s = self.get(i);
        Mark { pos: s.pos, us: self.base_us.saturating_add(u64::from(s.rel_us)) }
    }
    #[inline(always)]
    pub(super) const fn slice_from(&self, offset: usize) -> Self {
        Self {
            samples: self.samples,
            head: (self.head + offset) & RAW_MASK,
            len: self.len.saturating_sub(offset),
            base_us: self.base_us,
        }
    }
}

pub(super) fn clamp_velocity(speed: f64) -> f32 {
    if !speed.is_finite() { return 0.0; }
    let limit = f64::from(DRAG.max_velocity);
    speed.clamp(-limit, limit) as f32
}

pub(super) fn speed_between(from_pos: f32, from_us: u64, to_pos: f32, to_us: u64) -> f64 {
    let span = to_us.saturating_sub(from_us);
    if span == 0 { return 0.0; }
    let taper = 1.0 - smooth_drop(span as f64, 0.0, 500.0);
    (f64::from(to_pos) - f64::from(from_pos)) * 1_000_000.0 / (span.max(MIN_US) as f64) * taper
}

/// C1 cubic Hermite drop: `1.0` for `x <= lo`, `0.0` for `x >= hi`.
#[inline(always)]
pub(super) fn smooth_drop(x: f64, lo: f64, hi: f64) -> f64 {
    if x <= lo { return 1.0; }
    if x >= hi { return 0.0; }
    let u = (x - lo) / (hi - lo);
    1.0 - u * u * (3.0 - 2.0 * u)
}

/// C2 quintic Hermite drop: `1.0` for `x <= lo`, `0.0` for `x >= hi`, zero 1st & 2nd endpoint derivatives.
#[inline(always)]
pub(super) fn smooth2_drop(x: f64, lo: f64, hi: f64) -> f64 {
    if x <= lo { return 1.0; }
    if x >= hi { return 0.0; }
    let u = (x - lo) / (hi - lo);
    1.0 - u * u * u * (10.0 + u * (-15.0 + 6.0 * u))
}

/// Scale-invariant C^inf smooth minimum of two non-negative numbers (`smin(0, b) == 0`).
#[inline(always)]
pub(super) fn smooth_min(a: f64, b: f64) -> f64 {
    if a <= 0.0 || b <= 0.0 { return 0.0; }
    let (m, big) = if a <= b { (a, b) } else { (b, a) };
    let r = m / big;
    let r2 = r * r;
    let r4 = r2 * r2;
    m / (1.0 + r4 * r4).powf(0.125)
}

/// C^inf Gaussian-to-tempered recency kernel: bit-exact `exp(-a^2)` on burst-free streams
/// (`sub_env == 0`) and smoothly tempered on burst streams to prevent `1e-34` anchor underflow.
#[inline(always)]
pub(super) fn recency_w(a: f64, sub_env: f64) -> f64 {
    let a2 = a * a;
    if sub_env <= 0.0 { return (-a2).exp(); }
    let t_phi = (1.0 - KERNEL_BETA) * KERNEL_K * (a2 / KERNEL_K).tanh() + KERNEL_BETA * a2;
    (-((1.0 - sub_env) * a2 + sub_env * t_phi)).exp()
}

/// C1 window-age taper: `1.0` for `age <= 100 ms`, strictly `0.0` at `age >= 116 ms`.
#[inline(always)] pub(super) fn win_w(age_us: f64) -> f64 { smooth_drop(age_us, WIN_LO_US, EVICT_US as f64) }
/// Capacity saturation factor (`0.0` for `n <= 224`, `1.0` at `n == RAW_CAP`).
#[inline(always)] pub(super) fn cap_full(n: usize) -> f64 { 1.0 - smooth_drop(n as f64, CAP_FADE_START, RAW_CAP as f64) }
/// Leading-sample capacity taper (`0.0` at `i == 0` when `full == 1.0`).
#[inline(always)]
pub(super) fn cap_w(i: usize, full: f64) -> f64 {
    if full <= 0.0 { 1.0 } else { 1.0 - full * smooth_drop(i as f64, 0.0, CAP_TAIL_LEN) }
}

/// Smoothly accounts for up to one unobserved held-back frame (`hold_cap`) while
/// preserving exact velocity invariance on a steady held lift sample.
pub(super) fn held_lift(dx: f64, dt_us: f64, prior_speed: f64, hold_cap: f64) -> f64 {
    if dx == 0.0 { return 0.0; }
    let dt_eff = dt_us.max(MIN_US as f64);
    let hold = (hold_cap - dt_eff).max(0.0);
    let prior = if dx * prior_speed > 0.0 { prior_speed.abs() } else { 0.0 };
    let mag = (dx.abs() - (1.0 - LIFT_HOLD_BETA) * prior * hold * 1e-6).max(0.0)
        * 1_000_000.0 / (dt_eff + LIFT_HOLD_BETA * hold);
    mag.copysign(dx)
}
