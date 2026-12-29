//! WAAPI trajectory compiler for [`MotionValueArena`] values, including `ValueKind::Spring`
//! followers of actively animating upstream sources (finite curves, sequences, delays, derived
//! graphs, nested springs, and infinite repeats) with zero per-frame script.

use nativeview_motion::value::{
    ActiveAnimation, AnimationNode, MotionValueArena, MotionValueId, Repeat, ValueKind,
};
use nativeview_physics::SpringState;

use super::{
    compile_waapi_track, ValueChain, WaapiAnimationPlan, WaapiDirection, WaapiFill, WaapiKeyframe,
    WaapiKeyframePlan, MAX_CHAIN_DEPTH,
};

/// Closed-form simulation step (matches `MotionValueArena::refresh` 120 Hz substepping).
const SIM_DT_S: f32 = 1.0 / 120.0;
/// Maximum keyframe stops kept per follower track after adaptive chord-error decimation.
const FOLLOWER_MAX_STOPS: usize = 96;
/// Upper bound on total simulated follower duration (s) for finite sources + settle tail.
const MAX_FINITE_SIM_S: f32 = 15.0;
/// Hard sample ceiling per finite simulation segment (prevents float stall or unbounded work).
const MAX_FINITE_SAMPLES: usize = 2048;
/// Upper bound on transient cycles simulated before emitting an infinite follower limit cycle.
const MAX_LIMIT_CYCLE_SIM_S: f32 = 10.0;
/// Hard sample ceiling per periodic cycle (bounds large infinite periods like `u32::MAX` ms).
const MAX_CYCLE_SAMPLES: usize = 1024;
/// Maximum cycles simulated to reach limit-cycle convergence on an infinite source.
const MAX_LIMIT_CYCLES: usize = 8;

/// Computes a bounded integer `(steps, step_dt)` pair covering `span_s` without float-stall loops.
#[inline]
fn bounded_steps(span_s: f32, max_samples: usize) -> (usize, f32) {
    if !span_s.is_finite() || span_s <= 0.0 {
        return (0, 0.0);
    }
    let min_dt = (span_s / max_samples as f32).max(SIM_DT_S);
    let steps = ((span_s / min_dt).ceil() as usize).clamp(1, max_samples);
    (steps, span_s / steps as f32)
}

#[derive(Debug, Clone, Copy)]
struct SimSample {
    t: f32,
    v: f32,
    vel: f32,
}

#[derive(Debug, Clone, Copy)]
enum Stage {
    Spring {
        spec: nativeview_motion::SpringSpec,
        val: f32,
        vel: f32,
    },
    Derived(ValueKind),
}

/// Compiles `id` (mapped through `chain`) from `arena` into a [`WaapiAnimationPlan`] plus its
/// initial `currentTime` seek offset in milliseconds (`None` when `id` is resting).
///
/// - `Source` / `ColorSource`: delegates directly to [`compile_waapi_track`] with
///   `seek_ms = active.elapsed_s() * 1000.0`.
/// - `Spring` follower of a static target: delegates to [`compile_waapi_track`] on `id`'s own
///   spring animation.
/// - `Spring` follower of an actively animating upstream source (including derived graphs and
///   nested springs): forward-simulates the exact closed-form spring ODE at 120 Hz from the
///   current arena instant (`seek_ms = 0.0`), adaptively decimates stops, and emits either a
///   single finite WAAPI track or a transient intro + infinite periodic limit-cycle track.
pub fn compile_waapi_value(
    arena: &MotionValueArena,
    id: MotionValueId,
    chain: &ValueChain,
) -> Option<(WaapiAnimationPlan, f64)> {
    match arena.kind(id)? {
        ValueKind::Spring { .. } => compile_spring_follower(arena, id, chain),
        ValueKind::Source | ValueKind::ColorSource { .. } => {
            let active = arena.animation(id).filter(|a| !a.is_finished())?;
            let seek_ms = f64::from(active.elapsed_s()) * 1000.0;
            Some((compile_waapi_track(active, chain), seek_ms))
        }
        _ => None,
    }
}

/// Walks upstream from `id` to find the highest upstream node owning an active unfinished
/// animation (either an animating `Source`/`ColorSource`, or an intermediate `ValueKind::Spring`
/// animating toward a static target such as `x.set(100.0)`), together with the ordered downstream
/// derived / spring stages that follow it.
fn collect_upstream_chain(
    arena: &MotionValueArena,
    id: MotionValueId,
) -> Option<(&ActiveAnimation, Vec<Stage>)> {
    let mut rev_ids = Vec::with_capacity(MAX_CHAIN_DEPTH);
    rev_ids.push(id);
    let mut cur = MotionValueId(arena.kind(id)?.source()?);
    let mut best: Option<(&ActiveAnimation, usize)> = None;
    for _ in 0..MAX_CHAIN_DEPTH {
        let kind = arena.kind(cur)?;
        if let Some(active) = arena.animation(cur).filter(|a| !a.is_finished()) {
            best = Some((active, rev_ids.len()));
        }
        match kind {
            ValueKind::Source | ValueKind::ColorSource { .. } => break,
            _ => {
                rev_ids.push(cur);
                let Some(next) = kind.source() else { break };
                cur = MotionValueId(next);
            }
        }
    }
    let (active, count) = best?;
    let mut stages = Vec::with_capacity(count);
    for &stage_id in rev_ids[..count].iter().rev() {
        match arena.kind(stage_id)? {
            ValueKind::Spring { spec, .. } => stages.push(Stage::Spring {
                spec,
                val: arena.value(stage_id),
                vel: arena.velocity(stage_id),
            }),
            k => stages.push(Stage::Derived(k)),
        }
    }
    Some((active, stages))
}

fn eval_stages_step(stages: &mut [Stage], mut u: f32, mut u_vel: f32, dt: f32, reduced: bool) -> (f32, f32) {
    for stage in stages.iter_mut() {
        match stage {
            Stage::Spring { spec, val, vel } => {
                if reduced {
                    *val = u;
                    *vel = 0.0;
                } else {
                    let (nv, nvel) = SpringState::with_velocity(*val, *vel, u).eval_at(spec, dt);
                    *val = nv;
                    *vel = nvel;
                }
                u = *val;
                u_vel = *vel;
            }
            Stage::Derived(kind) => {
                let (nv, nvel, _) = kind.derive_from(u, u_vel);
                u = nv;
                u_vel = nvel;
            }
        }
    }
    (u, u_vel)
}

fn current_output(stages: &[Stage]) -> (f32, f32) {
    let mut u = 0.0;
    let mut u_vel = 0.0;
    for stage in stages {
        match *stage {
            Stage::Spring { val, vel, .. } => {
                u = val;
                u_vel = vel;
            }
            Stage::Derived(kind) => {
                let (nv, nvel, _) = kind.derive_from(u, u_vel);
                u = nv;
                u_vel = nvel;
            }
        }
    }
    (u, u_vel)
}

fn stages_settle_s(stages: &[Stage], mut u_end: f32, mut u_vel: f32, reduced: bool) -> f32 {
    if reduced {
        return 0.0;
    }
    let mut settle = 0.0_f32;
    for stage in stages {
        match *stage {
            Stage::Spring { spec, val, vel } => {
                let s = SpringState::with_velocity(val, vel, u_end).settle_duration_s(&spec);
                settle += s;
                u_vel = 0.0;
            }
            Stage::Derived(kind) => {
                let (nv, nvel, _) = kind.derive_from(u_end, u_vel);
                u_end = nv;
                u_vel = nvel;
            }
        }
    }
    settle.min(MAX_FINITE_SIM_S)
}

/// Extracts `(intro_s, period_s)` for a top-level infinite repeat inside `active`, if any.
fn infinite_repeat_period(active: &ActiveAnimation) -> Option<(f32, f32)> {
    fn walk(active: &ActiveAnimation, idx: u8, t0: f32) -> Option<(f32, f32)> {
        match active.animation().nodes()[usize::from(idx)] {
            AnimationNode::Then { first, second } => {
                let d1 = active.span(first).duration_s;
                if !d1.is_finite() {
                    walk(active, first, t0)
                } else {
                    walk(active, second, t0 + d1)
                }
            }
            AnimationNode::Clamp { inner, .. } => walk(active, inner, t0),
            AnimationNode::Repeat { inner, repeat: Repeat::Infinite, reverse } => {
                let d = active.span(inner).duration_s;
                if !d.is_finite() || d <= 0.0 {
                    return None;
                }
                let period = if reverse { 2.0 * d } else { d };
                Some((t0, period))
            }
            _ => None,
        }
    }
    walk(active, active.animation().root(), 0.0)
}

fn compile_spring_follower(
    arena: &MotionValueArena,
    id: MotionValueId,
    chain: &ValueChain,
) -> Option<(WaapiAnimationPlan, f64)> {
    let Some((src_active, mut stages)) = collect_upstream_chain(arena, id) else {
        // Static upstream target: use `id`'s own closed-form spring animation directly.
        let active = arena.animation(id).filter(|a| !a.is_finished())?;
        let seek_ms = f64::from(active.elapsed_s()) * 1000.0;
        return Some((compile_waapi_track(active, chain), seek_ms));
    };

    let reduced = arena.preference().is_reduced();
    let src_elapsed = src_active.elapsed_s();
    let src_total = src_active.duration_s();

    if src_total.is_finite() {
        let rem_src = (src_total - src_elapsed).clamp(0.0, MAX_FINITE_SIM_S);
        let mut raw = Vec::with_capacity(256);
        let (v0, vel0) = current_output(&stages);
        raw.push(SimSample { t: 0.0, v: v0, vel: vel0 });

        let (src_steps, src_h) = bounded_steps(rem_src, MAX_FINITE_SAMPLES);
        for step in 1..=src_steps {
            let t = if step == src_steps { rem_src } else { step as f32 * src_h };
            let (u, u_vel) = src_active.eval_at(src_elapsed + t);
            let (v, vel) = eval_stages_step(&mut stages, u, u_vel, src_h, reduced);
            raw.push(SimSample { t, v, vel });
        }

        // Source reached its resting value; simulate remaining spring settle tail.
        let (u_end, u_end_vel) = src_active.eval_at(src_total);
        let tail_s = stages_settle_s(&stages, u_end, u_end_vel, reduced);
        let tail_end = (rem_src + tail_s).min(MAX_FINITE_SIM_S);
        let tail_span = (tail_end - rem_src).max(0.0);
        let (tail_steps, tail_h) = bounded_steps(tail_span, MAX_FINITE_SAMPLES);
        for step in 1..=tail_steps {
            let t = if step == tail_steps { tail_end } else { rem_src + step as f32 * tail_h };
            let (v, vel) = eval_stages_step(&mut stages, u_end, 0.0, tail_h, reduced);
            raw.push(SimSample { t, v, vel });
        }

        // Snap final resting value cleanly through any remaining derived stages.
        let final_target = eval_stages_step(&mut stages, u_end, 0.0, 0.0, true).0;
        if let Some(last) = raw.last_mut() {
            if (last.t - tail_end).abs() < 1e-5 {
                last.v = final_target;
                last.vel = 0.0;
            } else {
                raw.push(SimSample { t: tail_end, v: final_target, vel: 0.0 });
            }
        }
        let duration_s = raw.last().map_or(0.0, |s| s.t);
        if duration_s <= 0.0 {
            return None;
        }
        let decimated = decimate_samples(&raw, FOLLOWER_MAX_STOPS, chain.uses_velocity());
        let keyframes = samples_to_keyframes(&decimated, 0.0, duration_s, chain);
        let end = Some(chain.eval(final_target, 0.0));
        let total_ms = f64::from(duration_s) * 1000.0;
        let track = WaapiKeyframePlan {
            delay_ms: 0.0,
            duration_ms: total_ms,
            iterations: 1.0,
            direction: WaapiDirection::Normal,
            fill: WaapiFill::Forwards,
            keyframes,
        };
        return Some((WaapiAnimationPlan { tracks: vec![track], end, total_ms }, 0.0));
    }

    // Infinite-repeat upstream source: transient intro + periodic limit cycle track.
    let (intro_abs, period_s) = infinite_repeat_period(src_active)?;
    let intro_rem = (intro_abs - src_elapsed).clamp(0.0, MAX_LIMIT_CYCLE_SIM_S);
    let mut intro_samples = Vec::with_capacity(256);
    let (v0, vel0) = current_output(&stages);
    intro_samples.push(SimSample { t: 0.0, v: v0, vel: vel0 });

    let (intro_steps, intro_h) = bounded_steps(intro_rem, MAX_CYCLE_SAMPLES);
    for step in 1..=intro_steps {
        let t = if step == intro_steps { intro_rem } else { step as f32 * intro_h };
        let (u, u_vel) = src_active.eval_at(src_elapsed + t);
        let (v, vel) = eval_stages_step(&mut stages, u, u_vel, intro_h, reduced);
        intro_samples.push(SimSample { t, v, vel });
    }

    let max_cycles = ((MAX_LIMIT_CYCLE_SIM_S / period_s.max(SIM_DT_S)).ceil() as usize)
        .clamp(1, MAX_LIMIT_CYCLES);
    let (cycle_steps, cycle_h) = bounded_steps(period_s, MAX_CYCLE_SAMPLES);
    if cycle_steps == 0 {
        return None;
    }
    let mut cycle_start_t = intro_rem;
    let mut cycle_samples: Vec<SimSample> = Vec::with_capacity(cycle_steps + 1);
    for cycle_idx in 0..max_cycles {
        let start_state = current_output(&stages);
        cycle_start_t = intro_rem + cycle_idx as f32 * period_s;
        cycle_samples.clear();
        cycle_samples.push(SimSample { t: cycle_start_t, v: start_state.0, vel: start_state.1 });
        let mut min_v = start_state.0;
        let mut max_v = start_state.0;
        for step in 1..=cycle_steps {
            let local_t = if step == cycle_steps { period_s } else { step as f32 * cycle_h };
            let t = cycle_start_t + local_t;
            let (u, u_vel) = src_active.eval_at(src_elapsed + t);
            let (v, vel) = eval_stages_step(&mut stages, u, u_vel, cycle_h, reduced);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
            cycle_samples.push(SimSample { t, v, vel });
        }
        let end_state = current_output(&stages);
        let span = (max_v - min_v).max(1.0);
        let converged = (end_state.0 - start_state.0).abs() <= 1e-3 * span
            && (end_state.1 - start_state.1).abs() <= 2e-2 * span;
        if converged || reduced {
            break;
        }
        // Only append non-final cycles to the intro track so `intro_samples` never exceeds
        // `cycle_start_t` when `max_cycles` finishes without full convergence.
        if cycle_idx + 1 < max_cycles {
            intro_samples.extend_from_slice(&cycle_samples[1..]);
        }
    }

    // Close the periodic loop seam exactly so `offset 1.0` matches `offset 0.0`.
    let first = cycle_samples.first().copied();
    if let (Some(first), Some(last)) = (first, cycle_samples.last_mut()) {
        last.v = first.v;
        last.vel = first.vel;
    }

    let mut tracks = Vec::with_capacity(2);
    if cycle_start_t > 1e-4 && intro_samples.len() >= 2 {
        let dec_intro = decimate_samples(&intro_samples, FOLLOWER_MAX_STOPS, chain.uses_velocity());
        let kfs = samples_to_keyframes(&dec_intro, 0.0, cycle_start_t, chain);
        tracks.push(WaapiKeyframePlan {
            delay_ms: 0.0,
            duration_ms: f64::from(cycle_start_t) * 1000.0,
            iterations: 1.0,
            direction: WaapiDirection::Normal,
            fill: WaapiFill::Forwards,
            keyframes: kfs,
        });
    }
    let dec_cycle = decimate_samples(&cycle_samples, FOLLOWER_MAX_STOPS, chain.uses_velocity());
    let cycle_kfs = samples_to_keyframes(&dec_cycle, cycle_start_t, period_s, chain);
    tracks.push(WaapiKeyframePlan {
        delay_ms: f64::from(cycle_start_t) * 1000.0,
        duration_ms: f64::from(period_s) * 1000.0,
        iterations: f64::INFINITY,
        direction: WaapiDirection::Normal,
        fill: WaapiFill::Forwards,
        keyframes: cycle_kfs,
    });
    Some((WaapiAnimationPlan { tracks, end: None, total_ms: f64::INFINITY }, 0.0))
}

fn samples_to_keyframes(
    samples: &[SimSample],
    start_s: f32,
    duration_s: f32,
    chain: &ValueChain,
) -> Vec<WaapiKeyframe> {
    let mut out = Vec::with_capacity(samples.len().max(2));
    let mut floor = 0.0_f64;
    let dur = f64::from(duration_s.max(1e-6));
    for s in samples {
        let offset = (f64::from(s.t - start_s) / dur).clamp(floor, 1.0);
        floor = offset;
        out.push(WaapiKeyframe { offset, value: chain.eval(s.v, s.vel) });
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

/// Greedy Ramer-Douglas-Peucker chord-error decimation keeping `<= max_stops` stops while
/// preserving endpoints, extrema, and high-curvature segments to `< 1e-3 * span`.
fn decimate_samples(samples: &[SimSample], max_stops: usize, track_vel: bool) -> Vec<SimSample> {
    let n = samples.len();
    if n <= max_stops.max(2) {
        return samples.to_vec();
    }
    let (mut min_v, mut max_v) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_vel, mut max_vel) = (f32::INFINITY, f32::NEG_INFINITY);
    for s in samples {
        min_v = min_v.min(s.v);
        max_v = max_v.max(s.v);
        min_vel = min_vel.min(s.vel);
        max_vel = max_vel.max(s.vel);
    }
    let v_span = (max_v - min_v).max(1e-3);
    let vel_span = (max_vel - min_vel).max(1e-3);

    let mut kept = vec![0usize, n - 1];
    while kept.len() < max_stops {
        let mut best_err = 0.0_f32;
        let mut best_idx = 0usize;
        let mut best_insert_at = 0usize;
        for seg in 0..kept.len() - 1 {
            let a = kept[seg];
            let b = kept[seg + 1];
            if b <= a + 1 {
                continue;
            }
            let sa = samples[a];
            let sb = samples[b];
            let dt = (sb.t - sa.t).max(1e-6);
            for (i, s) in samples.iter().enumerate().take(b).skip(a + 1) {
                let u = (s.t - sa.t) / dt;
                let ev = (s.v - (sa.v + (sb.v - sa.v) * u)).abs() / v_span;
                let e = if track_vel {
                    let evel = (s.vel - (sa.vel + (sb.vel - sa.vel) * u)).abs() / vel_span;
                    ev.max(evel)
                } else {
                    ev
                };
                if e > best_err {
                    best_err = e;
                    best_idx = i;
                    best_insert_at = seg + 1;
                }
            }
        }
        if best_err < 8e-4 || best_idx == 0 {
            break;
        }
        kept.insert(best_insert_at, best_idx);
    }
    kept.into_iter().map(|i| samples[i]).collect()
}
