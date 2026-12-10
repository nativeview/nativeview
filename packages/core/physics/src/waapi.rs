//! Zero-allocation Web Animations API (WAAPI) keyframe stop samplers for analytical spring and
//! decay trajectories ([`WaapiStop`], [`sample_spring_waapi_stops`],
//! [`sample_decay_waapi_stops`]).
//!
//! The Web host compiles a spring or decay into `element.animate(keyframes, { duration, easing:
//! "linear" })` once, so the browser compositor plays the whole trajectory with no per-frame
//! WASM work. Interrupting mid-flight reads `animation.currentTime` and recovers the exact
//! `(value, velocity)` via [`SpringState::eval_at`] / [`DecayState::eval_at_clamped`] at
//! `currentTime / 1000.0` seconds; every sampled stop lies exactly on that same curve.

use std::f64::consts::PI;

use crate::decay::sanitize_range;
use crate::{finite_or, DecaySpec, DecayState, SpringSpec, SpringState};

/// Stops spent on a monotone trajectory (keeps linear-playback error well under `1 %` of the
/// travelled distance with error-equidistributed placement).
const BASE_STOPS: usize = 24;
/// Additional stops per visible half-oscillation of an under-damped spring.
const STOPS_PER_HALF_OSCILLATION: f64 = 4.0;
/// Quadrature cells used to integrate the stop density (stack-only).
const QUADRATURE: usize = 256;
/// Density floor as a fraction of the mean density, so near-settled tails keep resolution.
const DENSITY_FLOOR: f64 = 0.05;
/// Largest ratio between the last and first quadrature cell widths of a graded grid.
const MAX_GRID_GRADING: f64 = 1e6;

/// One WAAPI keyframe stop: `{ offset, <property>: value }`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WaapiStop {
    /// Normalized keyframe offset in `[0.0, 1.0]` (`t / duration`), non-decreasing across stops.
    pub offset: f32,
    /// Animated scalar value at this offset.
    pub value: f32,
}

/// Samples a spring trajectory into WAAPI keyframe stops without allocating.
///
/// Writes `count` stops into `out[..count]` and returns `(count, duration_s)`, where
/// `duration_s == state.settle_duration_s(spec)`. The first stop is `{ 0.0, eval_at(0.0) }`
/// (the current value) and the last is exactly `{ 1.0, target }`. The stop count adapts to the
/// number of half-oscillations within the settle window (24 for a monotone spring, 4 more per
/// half-oscillation) and is capped at `out.len()`. Stops are placed where they equalize the
/// linear-interpolation error of WAAPI `easing: "linear"` playback (dense where the curve
/// bends). Every stop before the last satisfies `value == state.eval_at(spec, offset *
/// duration_s).0` up to `f32` rounding of the time.
///
/// `duration_s` is capped at `10.0` seconds (see [`SpringState::settle_duration_s`]): an
/// undamped or very soft spring that is still moving at `10.0` s jumps from its last sampled
/// value to `target` at the final stop.
///
/// A settled spring yields two stops and `duration_s == 0.0`; `out.len() < 2` writes nothing
/// and returns `(0, duration_s)`.
///
/// # Examples
///
/// ```rust
/// use nativeview_physics::{sample_spring_waapi_stops, SpringSpec, SpringState, WaapiStop};
///
/// let spec = SpringSpec::bouncy();
/// let state = SpringState::with_velocity(0.0, 300.0, 120.0);
/// let mut stops = [WaapiStop::default(); 64];
/// let (count, duration_s) = sample_spring_waapi_stops(&state, &spec, &mut stops);
/// let stops = &stops[..count];
/// assert_eq!(stops[0], WaapiStop { offset: 0.0, value: 0.0 });
/// assert_eq!(stops[count - 1], WaapiStop { offset: 1.0, value: 120.0 });
/// assert_eq!(duration_s, state.settle_duration_s(&spec));
/// ```
pub fn sample_spring_waapi_stops(
    state: &SpringState,
    spec: &SpringSpec,
    out: &mut [WaapiStop],
) -> (usize, f32) {
    let duration_s = state.settle_duration_s(spec);
    let target = finite_or(state.target, 0.0);
    let trajectory = SpringState { target, ..*state }.trajectory(spec);
    let half_oscillations = trajectory.damped_frequency() * f64::from(duration_s) / PI;
    // Float-to-int `as` saturates (NaN -> 0, +inf -> usize::MAX); `saturating_add` keeps a stiff
    // undamped spring (billions of half-oscillations) from overflowing past `usize::MAX`.
    let oscillation_stops = (half_oscillations * STOPS_PER_HALF_OSCILLATION).ceil() as usize;
    let count = fill_stops(
        out,
        BASE_STOPS.saturating_add(oscillation_stops),
        duration_s,
        trajectory.transient_rate(),
        target,
        |t| state.eval_at(spec, t).0,
        |t| {
            let (x, v) = trajectory.at(t);
            trajectory.acceleration(x, v)
        },
    );
    (count, duration_s)
}

/// Samples a decay trajectory (optionally stopping dead at `clamp = Some((min, max))`) into WAAPI
/// keyframe stops without allocating.
///
/// Writes `count` stops into `out[..count]` and returns `(count, duration_s)`, where
/// `duration_s` is the exact stopping time ([`DecayState::settle_duration_s`], or the boundary
/// hit time when the clamp is reached first). Stops follow [`DecayState::eval_at_clamped`]
/// exactly, start at `{ 0.0, current value }`, and end at `{ 1.0, resting value }` (projected
/// stop position or the hit bound). Uses up to 24 stops (capped at `out.len()`), placed where
/// they equalize linear-interpolation error.
///
/// A settled state (or a start outside the clamp range) yields two stops and
/// `duration_s == 0.0`; `out.len() < 2` writes nothing and returns `(0, duration_s)`.
///
/// # Examples
///
/// ```rust
/// use nativeview_physics::{sample_decay_waapi_stops, DecaySpec, DecayState, WaapiStop};
///
/// let spec = DecaySpec::apple();
/// let fling = DecayState::new(0.0, 2000.0);
/// let mut stops = [WaapiStop::default(); 32];
/// let (count, duration_s) =
///     sample_decay_waapi_stops(&fling, &spec, Some((-300.0, 300.0)), &mut stops);
/// assert_eq!(stops[count - 1], WaapiStop { offset: 1.0, value: 300.0 });
/// assert!(duration_s < fling.settle_duration_s(&spec));
/// ```
pub fn sample_decay_waapi_stops(
    state: &DecayState,
    spec: &DecaySpec,
    clamp: Option<(f32, f32)>,
    out: &mut [WaapiStop],
) -> (usize, f32) {
    let (lo, hi) = clamp.map_or((f32::NEG_INFINITY, f32::INFINITY), |(a, b)| sanitize_range(a, b));
    let (duration_s, rest) = state.clamped_rest(spec, lo, hi);
    // Before the stop/hit time the clamped trajectory is the free one: `x'' = k v0 e^(k t)`.
    let k = spec.decay_rate();
    let launch = f64::from(state.eval_at_clamped(spec, 0.0, lo, hi).1);
    let count = fill_stops(
        out,
        BASE_STOPS,
        duration_s,
        -k,
        rest,
        |t| state.eval_at_clamped(spec, t, lo, hi).0,
        |t| k * launch * (k * t).exp(),
    );
    (count, duration_s)
}

/// Writes `min(wanted, out.len())` stops sampled from `eval` over `[0, duration_s]`, forcing the
/// last stop to `{ 1.0, end }`. `value(t)` is the exact stop value; `accel(t)` the analytic
/// acceleration within `[0, duration_s)`; `transient_rate` (1/s) is the decay rate of the
/// trajectory's fastest non-oscillatory component.
///
/// Piecewise-linear interpolation error on a segment of length `h` is about `h^2 |x''| / 8`, so
/// stops are placed to equidistribute `integral sqrt(|x''(t)|) dt` (the error-optimal density),
/// floored at a fraction of its mean so settling tails keep some resolution. The density is
/// integrated on a fixed stack quadrature grid, geometrically graded by
/// `transient_rate * duration_s` so microsecond-scale transients of stiff springs are resolved
/// while lightly damped oscillations keep near-uniform resolution, then inverted
/// piecewise-linearly.
fn fill_stops(
    out: &mut [WaapiStop],
    wanted: usize,
    duration_s: f32,
    transient_rate: f64,
    end: f32,
    value: impl Fn(f32) -> f32,
    accel: impl Fn(f64) -> f64,
) -> usize {
    if out.len() < 2 {
        return 0;
    }
    let count = if duration_s > 0.0 {
        wanted.clamp(2, out.len())
    } else {
        2
    };
    if count == 2 {
        out[0] = WaapiStop {
            offset: 0.0,
            value: value(0.0),
        };
        out[1] = WaapiStop {
            offset: 1.0,
            value: end,
        };
        return 2;
    }
    let grid = graded_grid(f64::from(duration_s), transient_rate);

    // cumulative[i] = integral of the floored density over the first `i` cells (midpoint rule).
    let mut cumulative = [0.0_f64; QUADRATURE + 1];
    let mut mean = 0.0;
    for i in 0..QUADRATURE {
        let density = accel(0.5 * (grid[i] + grid[i + 1])).abs().sqrt();
        cumulative[i + 1] = density;
        mean += density * (grid[i + 1] - grid[i]);
    }
    let duration = grid[QUADRATURE];
    let floor = DENSITY_FLOOR * mean / duration.max(f64::MIN_POSITIVE);
    for i in 0..QUADRATURE {
        cumulative[i + 1] = cumulative[i] + cumulative[i + 1].max(floor) * (grid[i + 1] - grid[i]);
    }
    let total = cumulative[QUADRATURE];
    let equidistribute = total > 0.0 && total.is_finite();

    let last = count - 1;
    let mut cell = 0;
    for (i, stop) in out[..last].iter_mut().enumerate() {
        let u = i as f64 / last as f64;
        let t = if equidistribute {
            let level = total * u;
            while cell + 1 < QUADRATURE && cumulative[cell + 1] < level {
                cell += 1;
            }
            let mass = cumulative[cell + 1] - cumulative[cell];
            let frac = if mass > 0.0 {
                ((level - cumulative[cell]) / mass).clamp(0.0, 1.0)
            } else {
                0.0
            };
            grid[cell] + frac * (grid[cell + 1] - grid[cell])
        } else {
            u * duration
        };
        let t = t as f32;
        let offset = if duration_s > 0.0 { (t / duration_s).clamp(0.0, 1.0) } else { 0.0 };
        *stop = WaapiStop {
            offset,
            value: value(t),
        };
    }
    out[last] = WaapiStop {
        offset: 1.0,
        value: end,
    };
    count
}

/// Quadrature nodes `t_i = T (r^(i/N) - 1) / (r - 1)` with grading ratio
/// `r = transient_rate * T` (clamped to `[1, MAX_GRID_GRADING]`; uniform when `r` is near `1`),
/// built incrementally with a single `exp`.
fn graded_grid(duration: f64, transient_rate: f64) -> [f64; QUADRATURE + 1] {
    let mut grid = [0.0_f64; QUADRATURE + 1];
    let ratio = (transient_rate * duration).clamp(1.0, MAX_GRID_GRADING);
    let ln_ratio = if ratio.is_finite() { ratio.ln() } else { 0.0 };
    if ln_ratio > 1e-6 {
        let step = (ln_ratio / QUADRATURE as f64).exp();
        let scale = duration / ln_ratio.exp_m1();
        let mut pow = 1.0;
        for node in &mut grid[1..QUADRATURE] {
            pow *= step;
            *node = scale * (pow - 1.0);
        }
    } else {
        for (i, node) in grid[1..QUADRATURE].iter_mut().enumerate() {
            *node = duration * (i + 1) as f64 / QUADRATURE as f64;
        }
    }
    grid[QUADRATURE] = duration;
    grid
}
