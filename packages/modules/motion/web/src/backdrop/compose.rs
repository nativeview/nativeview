//! Pure-Rust multiplicative opacity composition for nested backdrop-safe fades.
//!
//! When multiple fading ancestors (`Declarative`, `WebPresence`, `MotionValue`) route opacity
//! onto the same backdrop-filter descendant leaf, wrapper scrim color, or glass layer, combining
//! their curves multiplicatively (`own_opacity * prod_k f_k(t)`) guarantees
//! `outer(0.5) * inner(0.5) == 0.25` and `outer(0.0) * inner(0.5) == 0.0` on GPU-composited
//! WAAPI animations instead of letting `composite: "replace"` clobber outer fades.

use nativeview_motion::EasingCurve;

use crate::waapi_value::{WaapiAnimationPlan, WaapiDirection, WaapiFill, WaapiValue};
use crate::write_easing_css;

/// Maximum sample stops when multiplying 2+ simultaneous animated opacity tracks.
const MAX_COMPOSED_STOPS: usize = 64;

/// One WAAPI segment within an [`OpacityCurve::Animated`] trajectory.
#[derive(Debug, Clone, PartialEq)]
pub struct OpacitySegment {
    /// WAAPI `delay` (`ms`, in animation time).
    pub delay_ms: f64,
    /// Single iteration duration (`ms`, in animation time).
    pub duration_ms: f64,
    /// Iteration count (`1.0`, finite `N`, or `f64::INFINITY`).
    pub iterations: f64,
    /// `direction: "alternate"`.
    pub alternate: bool,
    /// Whether the end value persists after completion.
    pub fill_forwards: bool,
    /// Native CSS easing for 2-stop trajectories (`EasingCurve::Linear` for pre-sampled stops).
    pub easing: EasingCurve,
    /// Monotonic `(offset in 0..=1, factor in 0..=1)` stops.
    pub stops: Vec<(f64, f32)>,
}

impl OpacitySegment {
    fn eval_at_elapsed(&self, elapsed_ms: f64) -> Option<f32> {
        if self.stops.is_empty() || elapsed_ms < self.delay_ms {
            return None;
        }
        let local = elapsed_ms - self.delay_ms;
        let d = self.duration_ms;
        if d <= 0.0 || (self.iterations.is_finite() && local >= d * self.iterations) {
            if !self.fill_forwards {
                return Some(1.0);
            }
            return Some(self.end_value());
        }
        let iter = (local / d).floor().max(0.0) as u64;
        let frac = ((local - iter as f64 * d) / d).clamp(0.0, 1.0);
        let u = if self.alternate && iter % 2 == 1 { 1.0 - frac } else { frac };
        Some(eval_stops(&self.stops, self.easing, u))
    }

    fn end_value(&self) -> f32 {
        if self.stops.is_empty() {
            return 1.0;
        }
        if !self.iterations.is_finite() {
            return clamp01(self.stops[0].1);
        }
        let last_iter = (self.iterations - 1.0).max(0.0).floor() as u64;
        let rem = self.iterations - self.iterations.floor();
        let frac = if rem == 0.0 { 1.0 } else { rem };
        let u = if self.alternate && last_iter % 2 == 1 { 1.0 - frac } else { frac };
        eval_stops(&self.stops, self.easing, u)
    }
}

/// One ancestor's opacity contribution onto a shared target leaf, wrapper scrim, or glass layer.
#[derive(Debug, Clone, PartialEq)]
pub enum OpacityCurve {
    /// Constant opacity multiplier in `0.0..=1.0`.
    Static(f32),
    /// One or more stacked WAAPI segments launched at wall-clock `start_ms` (`performance.now()`),
    /// supporting sequences and intro + infinite-repeat trajectories faithfully.
    Animated {
        /// Wall-clock timestamp (`ms`) corresponding to local animation time `0.0`.
        start_ms: f64,
        /// WAAPI `playbackRate` (`> 0`).
        playback_rate: f64,
        /// Ordered WAAPI tracks (later active tracks override earlier held tracks).
        tracks: Vec<OpacitySegment>,
    },
}

impl OpacityCurve {
    /// Convenience constructor for a single-track animated opacity curve.
    pub fn single(start_ms: f64, playback_rate: f64, seg: OpacitySegment) -> Self {
        Self::Animated { start_ms, playback_rate: playback_rate.max(1e-4), tracks: vec![seg] }
    }

    /// Converts a compiled multi-track [`WaapiAnimationPlan`] (`MotionChannel::Opacity`) into an
    /// [`OpacityCurve`] preserving every intro and delayed infinite loop track.
    pub fn from_waapi_plan(
        plan: &WaapiAnimationPlan,
        seek_ms: f64,
        now_ms: f64,
        playback_rate: f64,
    ) -> Option<Self> {
        if plan.tracks.is_empty() {
            return None;
        }
        let rate = playback_rate.max(1e-4);
        let tracks = plan
            .tracks
            .iter()
            .filter(|tr| !tr.keyframes.is_empty())
            .map(|tr| OpacitySegment {
                delay_ms: tr.delay_ms,
                duration_ms: tr.duration_ms,
                iterations: tr.iterations,
                alternate: tr.direction == WaapiDirection::Alternate,
                fill_forwards: tr.fill == WaapiFill::Forwards || !tr.iterations.is_finite(),
                easing: EasingCurve::Linear,
                stops: tr
                    .keyframes
                    .iter()
                    .map(|kf| {
                        let v = match kf.value {
                            WaapiValue::Scalar(x) if x.is_finite() => x.clamp(0.0, 1.0),
                            _ => 1.0,
                        };
                        (kf.offset, v)
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();
        if tracks.is_empty() {
            return None;
        }
        Some(Self::Animated { start_ms: now_ms - seek_ms / rate, playback_rate: rate, tracks })
    }

    /// Adjusts `playback_rate` at wall-clock `now_ms` without jumping animation progress.
    pub fn rescale_at(&mut self, now_ms: f64, new_rate: f64) {
        if let Self::Animated { start_ms, playback_rate, .. } = self {
            let old_rate = playback_rate.max(1e-4);
            let next_rate = new_rate.max(1e-4);
            let anim_elapsed = (now_ms - *start_ms) * old_rate;
            *start_ms = now_ms - anim_elapsed / next_rate;
            *playback_rate = next_rate;
        }
    }

    /// Evaluates this curve's opacity factor at wall-clock timestamp `now_ms`.
    pub fn eval_at(&self, now_ms: f64) -> f32 {
        match self {
            Self::Static(v) => clamp01(*v),
            Self::Animated { start_ms, playback_rate, tracks } => {
                let mut out = tracks
                    .first()
                    .and_then(|tr| tr.stops.first())
                    .map_or(1.0, |s| clamp01(s.1));
                let elapsed = (now_ms - *start_ms) * playback_rate.max(1e-4);
                for tr in tracks {
                    if let Some(v) = tr.eval_at_elapsed(elapsed) {
                        out = v;
                    }
                }
                out
            }
        }
    }

    /// Whether the final track holds its end value after completion.
    pub fn holds_after_end(&self) -> bool {
        match self {
            Self::Static(_) => true,
            Self::Animated { tracks, .. } => tracks.last().is_some_and(|t| t.fill_forwards),
        }
    }

    /// Resting opacity multiplier once finite animations settle (`1.0` for `fill: backwards`).
    pub fn resting_factor(&self) -> f32 {
        match self {
            Self::Static(v) => clamp01(*v),
            Self::Animated { tracks, .. } => {
                let Some(last) = tracks.last() else {
                    return 1.0;
                };
                if !last.fill_forwards {
                    return 1.0;
                }
                last.end_value()
            }
        }
    }

    /// Remaining wall-clock duration (`ms`) from `now_ms`, or `None` if static or already settled.
    pub fn remaining_wall_ms(&self, now_ms: f64) -> Option<f64> {
        let Self::Animated { start_ms, playback_rate, tracks } = self else {
            return None;
        };
        let rate = playback_rate.max(1e-4);
        let elapsed = (now_ms - *start_ms) * rate;
        let mut max_rem = 0.0_f64;
        for tr in tracks {
            if !tr.iterations.is_finite() {
                return Some(f64::INFINITY);
            }
            let end = (tr.delay_ms + tr.duration_ms * tr.iterations).max(0.0);
            max_rem = max_rem.max((end - elapsed) / rate);
        }
        (max_rem > 0.5).then_some(max_rem)
    }

    /// For an infinite curve, returns `(remaining_delay_wall_ms, wall_period_ms)` relative to `now_ms`.
    fn infinite_wall_delay_and_period_ms(&self, now_ms: f64) -> Option<(f64, f64)> {
        let Self::Animated { start_ms, playback_rate, tracks } = self else {
            return None;
        };
        let tr = tracks.iter().find(|t| !t.iterations.is_finite() && t.duration_ms > 0.0)?;
        let rate = playback_rate.max(1e-4);
        let elapsed = (now_ms - *start_ms) * rate;
        let rem_delay = ((tr.delay_ms - elapsed).max(0.0)) / rate;
        let period = if tr.alternate { 2.0 * tr.duration_ms } else { tr.duration_ms } / rate;
        (period.is_finite() && period > 0.0).then_some((rem_delay, period))
    }
}

/// WAAPI `fill` mode emitted for a [`ComposedTrack`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposedFill {
    /// `"both"` — backwards-fills during initial delay and persists end value after finish.
    Both,
    /// `"forwards"` — never backwards-fills over an earlier intro track during `delay`; holds end value.
    Forwards,
    /// `"backwards"` — backwards-fills during delay and releases cleanly on finish.
    Backwards,
}

impl ComposedFill {
    /// WAAPI CSS string for this fill mode.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Forwards => "forwards",
            Self::Backwards => "backwards",
        }
    }
}

/// Composed GPU-compositable opacity output for one target leaf, wrapper scrim, or glass layer.
#[derive(Debug, Clone, PartialEq)]
pub struct ComposedOpacity {
    /// Optional zero-duration persisted hold (`None` when a lone `fill: backwards` fade-in returns
    /// cleanly to authored opacity without needing a lingering hold).
    pub hold: Option<f32>,
    /// Active WAAPI track(s) (1 for finite/pure loop, 2+ for multi-track intro + delayed loop).
    pub tracks: Vec<ComposedTrack>,
}

/// One composed WAAPI track ready for `element.animate(...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ComposedTrack {
    /// WAAPI `delay` (`ms`).
    pub delay_ms: f64,
    /// WAAPI `duration` (`ms`).
    pub duration_ms: f64,
    /// WAAPI `iterations` (`1.0` or `f64::INFINITY`).
    pub iterations: f64,
    /// WAAPI `direction: "alternate"` vs `"normal"`.
    pub alternate: bool,
    /// WAAPI `easing` string.
    pub easing: String,
    /// WAAPI `fill` mode (`"forwards"` on delayed follow-on tracks so they never clobber intro).
    pub fill: ComposedFill,
    /// WAAPI `playbackRate`.
    pub playback_rate: f64,
    /// Initial `currentTime` seek (`ms`).
    pub seek_ms: f64,
    /// `(offset in 0..=1, factor in 0..=1)` keyframes.
    pub stops: Vec<(f64, f32)>,
}

#[inline]
fn clamp01(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 }
}

fn eval_stops(stops: &[(f64, f32)], easing: EasingCurve, u: f64) -> f32 {
    let u = u.clamp(0.0, 1.0);
    if stops.len() == 1 {
        return clamp01(stops[0].1);
    }
    if stops.len() == 2 && !matches!(easing, EasingCurve::Linear) {
        let p = easing.sample(u as f32);
        return clamp01(stops[0].1 + (stops[1].1 - stops[0].1) * p);
    }
    if u <= stops[0].0 {
        return clamp01(stops[0].1);
    }
    let last = stops.len() - 1;
    if u >= stops[last].0 {
        return clamp01(stops[last].1);
    }
    let idx = stops.partition_point(|s| s.0 <= u).saturating_sub(1);
    let (oa, va) = stops[idx];
    let (ob, vb) = stops[(idx + 1).min(last)];
    let span = ob - oa;
    let frac = if span > 1e-12 { ((u - oa) / span).clamp(0.0, 1.0) as f32 } else { 1.0 };
    clamp01(va + (vb - va) * frac)
}

/// Composes `own_opacity` with all active ancestor `curves` at wall-clock time `now_ms`.
///
/// - **0 animated curves**: emits a single static hold `own_opacity * prod(static_i)`.
/// - **1 animated curve**: scales every track's exact stops by the static product (preserving
///   multi-track intros + delayed loops with `fill: "forwards"` on follow-on tracks).
/// - **2+ animated curves**: multiplies all curves on a unified wall-clock sample grid (with
///   `intro_end = max(max_finite_rem, max_inf_delay_rem)` and `fill: "forwards"` on any delayed
///   follow-on loop track so it never backwards-fills over the intro).
pub fn compose_opacity_curves(
    own_opacity: f32,
    curves: &[&OpacityCurve],
    now_ms: f64,
) -> ComposedOpacity {
    let own = clamp01(own_opacity);
    let mut static_prod = own;
    let mut has_static_hold = false;
    let mut animated: Vec<&OpacityCurve> = Vec::new();

    for &c in curves {
        match c {
            OpacityCurve::Static(v) => {
                static_prod *= clamp01(*v);
                has_static_hold = true;
            }
            OpacityCurve::Animated { .. } => {
                if c.remaining_wall_ms(now_ms).is_some() {
                    animated.push(c);
                } else if c.holds_after_end() {
                    static_prod *= c.resting_factor();
                    has_static_hold = true;
                }
            }
        }
    }

    if animated.is_empty() {
        return ComposedOpacity {
            hold: has_static_hold.then_some(clamp01(static_prod)),
            tracks: Vec::new(),
        };
    }

    // Fast path: single animated contributor -> exact lossless per-track scaling.
    if animated.len() == 1
        && let OpacityCurve::Animated { start_ms, playback_rate, tracks: segs } = animated[0]
    {
        let rate = playback_rate.max(1e-4);
        let seek_ms = ((now_ms - *start_ms) * rate).max(0.0);
        let mut tracks = Vec::with_capacity(segs.len());
        for (idx, seg) in segs.iter().enumerate() {
            let mut easing_css = String::new();
            if seg.stops.len() == 2 && !matches!(seg.easing, EasingCurve::Linear) {
                write_easing_css(seg.easing, &mut easing_css);
            } else {
                easing_css.push_str("linear");
            }
            let scaled_stops: Vec<(f64, f32)> = seg
                .stops
                .iter()
                .map(|&(off, v)| (off, clamp01(v * static_prod)))
                .collect();
            let fill = if idx > 0 {
                // Delayed follow-on tracks must NEVER backwards-fill over earlier intro tracks.
                if seg.fill_forwards { ComposedFill::Forwards } else { ComposedFill::Backwards }
            } else if seg.fill_forwards {
                ComposedFill::Both
            } else {
                ComposedFill::Backwards
            };
            tracks.push(ComposedTrack {
                delay_ms: seg.delay_ms,
                duration_ms: seg.duration_ms,
                iterations: seg.iterations,
                alternate: seg.alternate,
                easing: easing_css,
                fill,
                playback_rate: rate,
                seek_ms,
                stops: scaled_stops,
            });
        }
        let hold = if has_static_hold || animated[0].holds_after_end() {
            Some(clamp01(static_prod * animated[0].resting_factor()))
        } else {
            None
        };
        return ComposedOpacity { hold, tracks };
    }

    // Multi-contributor path: multiply all active curves on a unified wall-clock grid.
    let mut max_finite_rem = 0.0_f64;
    let mut max_inf_delay_rem = 0.0_f64;
    let mut inf_periods: Vec<f64> = Vec::new();
    let mut any_fill_forwards = has_static_hold;
    for &c in &animated {
        any_fill_forwards |= c.holds_after_end();
        match c.remaining_wall_ms(now_ms) {
            Some(r) if r.is_finite() => max_finite_rem = max_finite_rem.max(r),
            Some(_) => {
                if let Some((rem_delay, period)) = c.infinite_wall_delay_and_period_ms(now_ms) {
                    max_inf_delay_rem = max_inf_delay_rem.max(rem_delay);
                    inf_periods.push(period);
                }
            }
            None => {}
        }
    }

    let sample_window = |win_start: f64, win_dur: f64, iterations: f64, fill: ComposedFill| -> ComposedTrack {
        let count = ((win_dur / 16.0).ceil() as usize).clamp(16, MAX_COMPOSED_STOPS);
        let mut stops = Vec::with_capacity(count + 1);
        for i in 0..=count {
            let off = i as f64 / count as f64;
            let t = now_ms + win_start + off * win_dur;
            let mut val = static_prod;
            for &c in &animated {
                val *= c.eval_at(t);
            }
            stops.push((off, clamp01(val)));
        }
        ComposedTrack {
            delay_ms: win_start,
            duration_ms: win_dur,
            iterations,
            alternate: false,
            easing: "linear".to_owned(),
            fill,
            playback_rate: 1.0,
            seek_ms: 0.0,
            stops,
        }
    };

    let mut tracks = Vec::with_capacity(2);
    if inf_periods.is_empty() {
        if max_finite_rem > 0.5 {
            let fill = if any_fill_forwards { ComposedFill::Both } else { ComposedFill::Backwards };
            tracks.push(sample_window(0.0, max_finite_rem, 1.0, fill));
        }
    } else {
        let intro_end = max_finite_rem.max(max_inf_delay_rem);
        if intro_end > 0.5 {
            tracks.push(sample_window(0.0, intro_end, 1.0, ComposedFill::Both));
        }
        let period = inf_periods[0];
        let loop_fill = if intro_end > 0.5 { ComposedFill::Forwards } else { ComposedFill::Both };
        tracks.push(sample_window(intro_end, period, f64::INFINITY, loop_fill));
    }

    let hold = any_fill_forwards.then(|| {
        let mut rest = static_prod;
        for &c in &animated {
            rest *= c.resting_factor();
        }
        clamp01(rest)
    });
    ComposedOpacity { hold, tracks }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::waapi_value::{compile_waapi_track, ValueChain};
    use nativeview_motion::value::{with_delay, with_repeat, with_sequence, with_timing, Repeat};
    use nativeview_motion::MotionPreference;

    fn linear_fade(start_ms: f64, duration_ms: f64, from: f32, to: f32, fill_forwards: bool) -> OpacityCurve {
        OpacityCurve::single(
            start_ms,
            1.0,
            OpacitySegment {
                delay_ms: 0.0,
                duration_ms,
                iterations: 1.0,
                alternate: false,
                fill_forwards,
                easing: EasingCurve::Linear,
                stops: vec![(0.0, from), (1.0, to)],
            },
        )
    }

    #[test]
    fn nested_static_fades_compose_multiplicatively() {
        let outer = OpacityCurve::Static(0.5);
        let inner = OpacityCurve::Static(0.5);
        let res = compose_opacity_curves(1.0, &[&outer, &inner], 0.0);
        assert_eq!(res.hold, Some(0.25));
        assert!(res.tracks.is_empty());

        let zero_outer = OpacityCurve::Static(0.0);
        let res_zero = compose_opacity_curves(1.0, &[&zero_outer, &inner], 0.0);
        assert_eq!(res_zero.hold, Some(0.0));
    }

    #[test]
    fn nested_animated_and_static_fades_multiply_cleanly() {
        let outer = linear_fade(0.0, 200.0, 1.0, 0.0, true);
        let inner = OpacityCurve::Static(0.5);
        let res = compose_opacity_curves(0.8, &[&outer, &inner], 0.0);
        assert_eq!(res.tracks.len(), 1);
        assert!((res.tracks[0].stops[0].1 - 0.4).abs() < 1e-5);
        assert!((res.tracks[0].stops[1].1 - 0.0).abs() < 1e-5);
        assert_eq!(res.hold, Some(0.0));
    }

    #[test]
    fn nested_simultaneous_animated_fades_multiply_mid_flight() {
        let outer = linear_fade(0.0, 200.0, 1.0, 0.5, true);
        let inner = linear_fade(0.0, 200.0, 1.0, 0.5, true);
        let res = compose_opacity_curves(1.0, &[&outer, &inner], 0.0);
        assert_eq!(res.tracks.len(), 1);
        let stops = &res.tracks[0].stops;
        assert!((stops.first().unwrap().1 - 1.0).abs() < 1e-4);
        let mid = stops[stops.len() / 2].1;
        assert!((mid - 0.5625).abs() < 0.01, "expected 0.75*0.75=0.5625, got {mid}");
        assert!((stops.last().unwrap().1 - 0.25).abs() < 1e-4);
        assert!((res.hold.unwrap() - 0.25).abs() < 1e-4);
    }

    #[test]
    fn lone_backwards_fade_in_emits_no_persistent_hold() {
        let fade_in = linear_fade(0.0, 200.0, 0.2, 1.0, false);
        let res = compose_opacity_curves(1.0, &[&fade_in], 0.0);
        assert_eq!(res.hold, None);
        assert_eq!(res.tracks.len(), 1);
        assert_eq!(res.tracks[0].fill, ComposedFill::Backwards);
    }

    #[test]
    fn finite_plus_delayed_infinite_uses_forwards_fill_and_respects_inf_delay() {
        // Finite fade (200ms) + infinite pulse delayed by 500ms:
        // intro_end must be max(200, 500) = 500ms, and delayed loop track MUST use `Forwards`
        // (never `Both`, which would backwards-fill over the intro during [0, 500ms)).
        let finite = linear_fade(0.0, 200.0, 1.0, 0.5, true);
        let delayed_inf = OpacityCurve::single(
            0.0,
            1.0,
            OpacitySegment {
                delay_ms: 500.0,
                duration_ms: 300.0,
                iterations: f64::INFINITY,
                alternate: true,
                fill_forwards: true,
                easing: EasingCurve::Linear,
                stops: vec![(0.0, 1.0), (1.0, 0.2)],
            },
        );
        let res = compose_opacity_curves(1.0, &[&finite, &delayed_inf], 0.0);
        assert_eq!(res.tracks.len(), 2);
        assert!((res.tracks[0].duration_ms - 500.0).abs() < 1e-3);
        assert_eq!(res.tracks[0].fill, ComposedFill::Both);
        assert!((res.tracks[1].delay_ms - 500.0).abs() < 1e-3);
        assert_eq!(res.tracks[1].iterations, f64::INFINITY);
        assert_eq!(res.tracks[1].fill, ComposedFill::Forwards);
    }

    #[test]
    fn multi_track_waapi_plan_preserves_intro_and_delayed_infinite_loop() {
        let anim = with_sequence([
            with_timing(0.4, 250, EasingCurve::Linear),
            with_delay(100, with_repeat(with_timing(0.9, 400, EasingCurve::Linear), Repeat::Infinite, true)),
        ])
        .start(1.0, 0.0, MotionPreference::Full);
        let waapi_plan = compile_waapi_track(&anim, &ValueChain::default());
        assert!(waapi_plan.tracks.len() >= 2, "expected intro + loop tracks");

        let curve = OpacityCurve::from_waapi_plan(&waapi_plan, 0.0, 1000.0, 1.0).expect("curve");
        // Mid-intro (t = 1125ms => elapsed 125ms): 1.0 -> 0.4 linearly = 0.7!
        let mid_intro = curve.eval_at(1125.0);
        assert!((mid_intro - 0.7).abs() < 0.05, "intro must play before loop: {mid_intro}");
        let composed = compose_opacity_curves(1.0, &[&curve], 1000.0);
        assert_eq!(composed.tracks.len(), waapi_plan.tracks.len());
        assert_eq!(composed.tracks[0].fill, ComposedFill::Both);
        assert_eq!(composed.tracks[1].fill, ComposedFill::Forwards);
    }
}
