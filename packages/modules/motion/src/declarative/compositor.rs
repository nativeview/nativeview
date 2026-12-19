//! Host compositor animation offload split for [`DeclarativeMotionTickHook`].
//!
//! Keeps `DeclarativeMotionTickHook` as the single source of truth for `MotionPreference::Reduce`,
//! presence exit-holds, retargeting, and generation IDs, while offloading tracks covered by the
//! host's [`nativeview_abi::NvCompositorAnimCaps`] bitmask onto `NvSceneView::compositor_animations`
//! and downgrading `TickDemand` (`Idle` for infinite `@keyframes`, `AfterMs(remaining_ms)` for
//! finite tracks).

use nativeview_abi::{
    ColorRgba, NodeId, NvAnimKeyframe, NvCompositorAnimation, NV_COMP_ANIM_CAP_KEYFRAMES_BORDER_RADIUS,
    NV_COMP_ANIM_CAP_KEYFRAMES_COLOR, NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY,
    NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM, NV_COMP_ANIM_CAP_TRANSITION_SPRING,
    NV_COMP_ANIM_CAP_TRANSITION_TIMED, NV_COMP_ANIM_DIR_NORMAL, NV_COMP_ANIM_EASING_CUBIC_BEZIER,
    NV_COMP_ANIM_EASING_EASE, NV_COMP_ANIM_EASING_EASE_IN, NV_COMP_ANIM_EASING_EASE_IN_OUT,
    NV_COMP_ANIM_EASING_EASE_OUT, NV_COMP_ANIM_EASING_LINEAR, NV_COMP_ANIM_FILL_BOTH,
    NV_COMP_ANIM_KIND_KEYFRAME, NV_COMP_ANIM_KIND_SPRING, NV_COMP_ANIM_KIND_TIMED,
    NV_COMP_ANIM_PLAY_PAUSED, NV_COMP_ANIM_PLAY_RUNNING, NV_COMP_ANIM_PROP_BACKGROUND,
    NV_COMP_ANIM_PROP_BORDER_COLOR, NV_COMP_ANIM_PROP_BORDER_RADIUS, NV_COMP_ANIM_PROP_OPACITY,
    NV_COMP_ANIM_PROP_ROTATE_DEG, NV_COMP_ANIM_PROP_SCALE_X, NV_COMP_ANIM_PROP_SCALE_Y,
    NV_COMP_ANIM_PROP_TRANSLATE_X, NV_COMP_ANIM_PROP_TRANSLATE_Y,
};
use nativeview_engine::TickDemand;
use nativeview_physics::EasingCurve;
use nativeview_tables::transform::Transform2D;

use crate::engine::{Channel, ChannelAnim, ChannelMask, ChannelValue, ChannelValues, KeyframeTrackView};
use crate::keyframes::{AnimationSpecView, IterationCount, MotionChannel, TranslateUnit};

use super::state::NodeMotionState;
use super::DeclarativeMotionTickHook;

/// Maps an [`EasingCurve`] to `(NV_COMP_ANIM_EASING_*, [x1, y1, x2, y2])`, or `None` when not
/// representable on the compositor ABI (e.g. `Step` or `Spring` inside a keyframe).
#[inline]
pub(super) fn easing_to_abi(easing: EasingCurve) -> Option<(u8, [f32; 4])> {
    match easing {
        EasingCurve::Linear => Some((NV_COMP_ANIM_EASING_LINEAR, [0.0; 4])),
        EasingCurve::Ease => Some((NV_COMP_ANIM_EASING_EASE, [0.25, 0.1, 0.25, 1.0])),
        EasingCurve::EaseIn => Some((NV_COMP_ANIM_EASING_EASE_IN, [0.42, 0.0, 1.0, 1.0])),
        EasingCurve::EaseOut => Some((NV_COMP_ANIM_EASING_EASE_OUT, [0.0, 0.0, 0.58, 1.0])),
        EasingCurve::EaseInOut => Some((NV_COMP_ANIM_EASING_EASE_IN_OUT, [0.42, 0.0, 0.58, 1.0])),
        EasingCurve::CubicBezier(x1, y1, x2, y2) => {
            Some((NV_COMP_ANIM_EASING_CUBIC_BEZIER, [x1, y1, x2, y2]))
        }
        EasingCurve::Step { .. } | EasingCurve::Spring(_) => None,
    }
}

#[inline]
const fn keyframe_channel_cap(ch: MotionChannel) -> u32 {
    match ch {
        MotionChannel::TranslateX
        | MotionChannel::TranslateY
        | MotionChannel::ScaleX
        | MotionChannel::ScaleY
        | MotionChannel::RotateDeg => NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM,
        MotionChannel::Opacity => NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY,
        MotionChannel::Background | MotionChannel::BorderColor => NV_COMP_ANIM_CAP_KEYFRAMES_COLOR,
        MotionChannel::BorderRadius => NV_COMP_ANIM_CAP_KEYFRAMES_BORDER_RADIUS,
        MotionChannel::TextColor
        | MotionChannel::RotateX
        | MotionChannel::RotateY
        | MotionChannel::TranslateZ
        | MotionChannel::Perspective => 0,
    }
}

#[inline]
const fn keyframe_channel_prop(ch: MotionChannel) -> Option<u8> {
    match ch {
        MotionChannel::TranslateX => Some(NV_COMP_ANIM_PROP_TRANSLATE_X),
        MotionChannel::TranslateY => Some(NV_COMP_ANIM_PROP_TRANSLATE_Y),
        MotionChannel::ScaleX => Some(NV_COMP_ANIM_PROP_SCALE_X),
        MotionChannel::ScaleY => Some(NV_COMP_ANIM_PROP_SCALE_Y),
        MotionChannel::RotateDeg => Some(NV_COMP_ANIM_PROP_ROTATE_DEG),
        MotionChannel::Opacity => Some(NV_COMP_ANIM_PROP_OPACITY),
        MotionChannel::Background => Some(NV_COMP_ANIM_PROP_BACKGROUND),
        MotionChannel::BorderColor => Some(NV_COMP_ANIM_PROP_BORDER_COLOR),
        MotionChannel::BorderRadius => Some(NV_COMP_ANIM_PROP_BORDER_RADIUS),
        MotionChannel::TextColor
        | MotionChannel::RotateX
        | MotionChannel::RotateY
        | MotionChannel::TranslateZ
        | MotionChannel::Perspective => None,
    }
}

#[inline]
const fn keyframe_channel_engine_channel(ch: MotionChannel) -> Channel {
    match ch {
        MotionChannel::Opacity => Channel::Opacity,
        MotionChannel::Background => Channel::Background,
        MotionChannel::BorderColor => Channel::BorderColor,
        MotionChannel::TextColor => Channel::TextColor,
        MotionChannel::BorderRadius => Channel::BorderRadius,
        MotionChannel::TranslateX
        | MotionChannel::TranslateY
        | MotionChannel::ScaleX
        | MotionChannel::ScaleY
        | MotionChannel::RotateDeg
        | MotionChannel::RotateX
        | MotionChannel::RotateY
        | MotionChannel::TranslateZ
        | MotionChannel::Perspective => Channel::Transform,
    }
}

#[inline]
fn is_center_origin(t: Transform2D) -> bool {
    !f32::differs(t.origin_x, 0.5) && !f32::differs(t.origin_y, 0.5)
}

fn can_offload_keyframe_channel(
    spec: AnimationSpecView<'_>,
    ch: MotionChannel,
    caps: u32,
    center_origin: bool,
) -> bool {
    let cap = keyframe_channel_cap(ch);
    if cap == 0 || (caps & cap) == 0 || spec.duration_ms().0 == 0 || easing_to_abi(spec.default_easing()).is_none() {
        return false;
    }
    if matches!(ch, MotionChannel::ScaleX | MotionChannel::ScaleY | MotionChannel::RotateDeg) && !center_origin {
        return false;
    }
    (0..spec.step_count())
        .all(|i| spec.step_mask(i) & ch.bit() == 0 || easing_to_abi(spec.step_easing(i)).is_some())
}

fn can_offload_channel_anim<V: ChannelValue>(ch: Channel, anim: &ChannelAnim<V>, caps: u32) -> bool {
    if ch == Channel::TextColor {
        return false;
    }
    if let Some((_, easing)) = anim.timed_params() {
        (caps & NV_COMP_ANIM_CAP_TRANSITION_TIMED) != 0 && easing_to_abi(easing).is_some()
    } else if anim.spring_params().is_some() {
        (caps & NV_COMP_ANIM_CAP_TRANSITION_SPRING) != 0
    } else {
        false
    }
}

fn can_offload_transform_anim(anim: &ChannelAnim<Transform2D>, caps: u32) -> bool {
    if !can_offload_channel_anim(Channel::Transform, anim, caps) {
        return false;
    }
    let (from, to) = (anim.from_value(), anim.target());
    if from.has_3d() || to.has_3d() {
        return false;
    }
    if f32::differs(from.origin_x, to.origin_x) || f32::differs(from.origin_y, to.origin_y) {
        return false;
    }
    let rot_or_scale = f32::differs(from.scale_x, to.scale_x)
        || f32::differs(from.scale_y, to.scale_y)
        || f32::differs(from.rotate_deg, to.rotate_deg)
        || anim.spring_params().is_some_and(|(_, s)| s.get(2..5).is_some_and(|a| a.iter().any(|x| x.velocity.abs() > 1e-4)));
    !rot_or_scale || is_center_origin(from)
}

/// Transition channels on `state` that are currently offloaded to the host compositor.
pub(super) fn offloaded_transition_mask(state: &NodeMotionState, caps: u32) -> ChannelMask {
    if caps == 0 {
        return ChannelMask::NONE;
    }
    let mut mask = ChannelMask::NONE;
    if let Some(a) = &state.channels.background
        && can_offload_channel_anim(Channel::Background, a, caps)
    {
        mask = mask.with(Channel::Background);
    }
    if let Some(a) = &state.channels.border_color
        && can_offload_channel_anim(Channel::BorderColor, a, caps)
    {
        mask = mask.with(Channel::BorderColor);
    }
    if let Some(a) = &state.channels.border_radius
        && state.scroll_active.border_radius.is_none()
        && can_offload_channel_anim(Channel::BorderRadius, a, caps)
    {
        mask = mask.with(Channel::BorderRadius);
    }
    if let Some(a) = &state.channels.opacity
        && state.scroll_active.opacity.is_none()
        && can_offload_channel_anim(Channel::Opacity, a, caps)
    {
        mask = mask.with(Channel::Opacity);
    }
    if let Some(a) = &state.channels.transform
        && !state.scroll_active.has_transform()
        && can_offload_transform_anim(a, caps)
    {
        mask = mask.with(Channel::Transform);
    }
    mask
}

/// Engine channels whose `@keyframes` evaluation is offloaded to the host compositor.
pub(super) fn offloaded_keyframe_channels(state: &NodeMotionState, caps: u32) -> ChannelMask {
    if caps == 0 || state.keyframes.is_empty() {
        return ChannelMask::NONE;
    }
    let center_origin = is_center_origin(state.target.transform)
        && is_center_origin(state.current_values().transform);
    let mut offloaded = ChannelMask::NONE;
    let mut cpu_needed = ChannelMask::NONE;
    state.keyframes.for_each_track(|track| {
        if !track.visible || (!track.running && !track.paused) {
            // Static held final pose (e.g. `fill_mode: Forwards` after finish) stays on CPU at 0Hz.
            if track.visible {
                let bits = track.spec.channel_mask() & track.filter;
                for ch in MotionChannel::ALL {
                    if bits & ch.bit() != 0 {
                        cpu_needed = cpu_needed.with(keyframe_channel_engine_channel(ch));
                    }
                }
            }
            return;
        }
        let bits = track.spec.channel_mask() & track.filter;
        for ch in MotionChannel::ALL {
            if bits & ch.bit() == 0 {
                continue;
            }
            let engine_ch = keyframe_channel_engine_channel(ch);
            let scroll_conflict = match engine_ch {
                Channel::Opacity => state.scroll_active.opacity.is_some(),
                Channel::BorderRadius => state.scroll_active.border_radius.is_some(),
                Channel::Transform => state.scroll_active.has_transform(),
                _ => false,
            };
            if !scroll_conflict && can_offload_keyframe_channel(track.spec, ch, caps, center_origin) {
                offloaded = offloaded.with(engine_ch);
            } else {
                cpu_needed = cpu_needed.with(engine_ch);
            }
        }
    });
    // If any track on the same engine channel requires CPU, keep that engine channel on CPU.
    offloaded.without(cpu_needed)
}

/// Computes the scheduling [`TickDemand`] for one active slot under `caps`.
pub(super) fn compute_slot_demand(state: &NodeMotionState, caps: u32) -> TickDemand {
    if caps == 0 {
        return if state.has_active() { TickDemand::NextFrame } else { TickDemand::Idle };
    }
    if state.rect.is_active() {
        return TickDemand::NextFrame;
    }
    let mut demand = TickDemand::Idle;
    let offloaded_tr = offloaded_transition_mask(state, caps);
    let active_tr = state.channels.active_mask();
    if !active_tr.without(offloaded_tr).is_empty() {
        return TickDemand::NextFrame;
    }
    if let Some(a) = &state.channels.background {
        demand = demand.merge(TickDemand::AfterMs(a.remaining_ms()));
    }
    if let Some(a) = &state.channels.border_color {
        demand = demand.merge(TickDemand::AfterMs(a.remaining_ms()));
    }
    if let Some(a) = &state.channels.border_radius {
        demand = demand.merge(TickDemand::AfterMs(a.remaining_ms()));
    }
    if let Some(a) = &state.channels.opacity {
        demand = demand.merge(TickDemand::AfterMs(a.remaining_ms()));
    }
    if let Some(a) = &state.channels.transform {
        demand = demand.merge(TickDemand::AfterMs(a.remaining_ms()));
    }

    let offloaded_kf = offloaded_keyframe_channels(state, caps);
    let mut needs_next_frame = false;
    state.keyframes.for_each_track(|track| {
        if needs_next_frame || !track.running {
            return;
        }
        let bits = track.spec.channel_mask() & track.filter;
        let all_offloaded = MotionChannel::ALL.into_iter().all(|ch| {
            bits & ch.bit() == 0 || offloaded_kf.contains(keyframe_channel_engine_channel(ch))
        });
        if !all_offloaded {
            needs_next_frame = true;
            return;
        }
        let timing = track.spec.timing();
        if !timing.is_infinite() {
            let rem_s = (timing.end_s() - track.elapsed_s).max(0.0);
            let rem_ms = (rem_s * 1000.0).ceil().clamp(1.0, f64::from(u32::MAX)) as u32;
            demand = demand.merge(TickDemand::AfterMs(rem_ms));
        }
        // Infinite offloaded `@keyframes` contribute `TickDemand::Idle` (0Hz wakeups).
    });
    if needs_next_frame {
        TickDemand::NextFrame
    } else {
        demand
    }
}

#[inline]
fn normalized_initial_velocity(raw_vel: f32, from: f32, to: f32) -> f32 {
    let delta = to - from;
    if delta.abs() > 1e-4 && raw_vel.is_finite() {
        raw_vel / delta
    } else {
        0.0
    }
}

fn apply_transition_timing<V: ChannelValue>(
    out: &mut NvCompositorAnimation,
    anim: &ChannelAnim<V>,
    init_vel: f32,
) -> bool {
    if let Some((duration_ms, easing)) = anim.timed_params() {
        let Some((ek, bz)) = easing_to_abi(easing) else {
            return false;
        };
        out.kind = NV_COMP_ANIM_KIND_TIMED;
        out.duration_ms = duration_ms;
        out.easing_kind = ek;
        out.bezier_x1 = bz[0];
        out.bezier_y1 = bz[1];
        out.bezier_x2 = bz[2];
        out.bezier_y2 = bz[3];
        true
    } else if let Some((spec, _)) = anim.spring_params() {
        out.kind = NV_COMP_ANIM_KIND_SPRING;
        out.duration_ms = spec.settle_duration_s() * 1000.0;
        out.spring_mass = spec.mass.max(1e-4);
        out.spring_stiffness = spec.stiffness.max(1e-4);
        out.spring_damping = spec.damping.max(0.0);
        out.spring_initial_velocity = init_vel;
        true
    } else {
        false
    }
}

fn transition_base<V: ChannelValue>(
    node_id: NodeId,
    prop: u8,
    anim: &ChannelAnim<V>,
) -> NvCompositorAnimation {
    NvCompositorAnimation {
        node_id,
        track_id: u32::from(prop),
        generation: anim.generation(),
        property: prop,
        direction: NV_COMP_ANIM_DIR_NORMAL,
        fill_mode: NV_COMP_ANIM_FILL_BOTH,
        play_state: NV_COMP_ANIM_PLAY_RUNNING,
        delay_ms: anim.delay_ms(),
        elapsed_ms: anim.elapsed_ms(),
        iterations: 1.0,
        ..NvCompositorAnimation::default()
    }
}

fn build_scalar_transition(
    node_id: NodeId,
    prop: u8,
    anim: &ChannelAnim<f32>,
    from: f32,
    to: f32,
) -> Option<NvCompositorAnimation> {
    let mut out = transition_base(node_id, prop, anim);
    out.from_f32 = from;
    out.to_f32 = to;
    let raw_vel = anim.spring_params().and_then(|(_, s)| s.first()).map_or(0.0, |s| s.velocity);
    let init_vel = normalized_initial_velocity(raw_vel, from, to);
    apply_transition_timing(&mut out, anim, init_vel).then_some(out)
}

fn build_color_transition(
    node_id: NodeId,
    prop: u8,
    anim: &ChannelAnim<ColorRgba>,
) -> Option<NvCompositorAnimation> {
    let mut out = transition_base(node_id, prop, anim);
    out.from_rgba = anim.from_value().to_u32();
    out.to_rgba = anim.target().to_u32();
    apply_transition_timing(&mut out, anim, 0.0).then_some(out)
}

fn emit_transform_transitions(
    node_id: NodeId,
    anim: &ChannelAnim<Transform2D>,
    emit: &mut impl FnMut(&NvCompositorAnimation, &[NvAnimKeyframe]),
) {
    let from = anim.from_value();
    let to = anim.target();
    let axes = [
        (NV_COMP_ANIM_PROP_TRANSLATE_X, from.translate_x, to.translate_x, 0usize),
        (NV_COMP_ANIM_PROP_TRANSLATE_Y, from.translate_y, to.translate_y, 1usize),
        (NV_COMP_ANIM_PROP_SCALE_X, from.scale_x, to.scale_x, 2usize),
        (NV_COMP_ANIM_PROP_SCALE_Y, from.scale_y, to.scale_y, 3usize),
        (NV_COMP_ANIM_PROP_ROTATE_DEG, from.rotate_deg, to.rotate_deg, 4usize),
    ];
    for (prop, fv, tv, axis_idx) in axes {
        let raw_vel = anim
            .spring_params()
            .and_then(|(_, s)| s.get(axis_idx))
            .map_or(0.0, |s| s.velocity);
        if !f32::differs(fv, tv) && raw_vel.abs() <= 1e-4 {
            continue;
        }
        let mut out = transition_base(node_id, prop, anim);
        out.from_f32 = fv;
        out.to_f32 = tv;
        if apply_transition_timing(&mut out, anim, normalized_initial_velocity(raw_vel, fv, tv)) {
            emit(&out, &[]);
        }
    }
}

#[inline]
fn underlying_keyframe_value(ch: MotionChannel, base: &ChannelValues) -> (f32, u32) {
    match ch {
        MotionChannel::Opacity => (base.opacity.clamp(0.0, 1.0), 0),
        MotionChannel::Background => (0.0, base.background.to_u32()),
        MotionChannel::BorderColor => (0.0, base.border_color.to_u32()),
        MotionChannel::BorderRadius => (base.border_radius.max(0.0), 0),
        MotionChannel::TranslateX => (base.transform.translate_x, 0),
        MotionChannel::TranslateY => (base.transform.translate_y, 0),
        MotionChannel::ScaleX => (base.transform.scale_x, 0),
        MotionChannel::ScaleY => (base.transform.scale_y, 0),
        MotionChannel::RotateDeg => (base.transform.rotate_deg, 0),
        MotionChannel::RotateX => (base.transform.rotate_x, 0),
        MotionChannel::RotateY => (base.transform.rotate_y, 0),
        MotionChannel::TranslateZ => (base.transform.translate_z, 0),
        MotionChannel::Perspective => (base.transform.perspective, 0),
        MotionChannel::TextColor => (0.0, base.text_color.to_u32()),
    }
}

#[inline]
fn step_keyframe_value(
    spec: AnimationSpecView<'_>,
    step_idx: usize,
    ch: MotionChannel,
    box_size: [f32; 2],
) -> (f32, u32) {
    let raw = spec.step_value(step_idx, ch);
    if ch.is_color() {
        return (0.0, raw);
    }
    let v = f32::from_bits(raw);
    let resolved = match ch {
        MotionChannel::Opacity => v.clamp(0.0, 1.0),
        MotionChannel::BorderRadius => v.max(0.0),
        MotionChannel::TranslateX => match spec.translate_unit() {
            TranslateUnit::Px => v,
            TranslateUnit::Percent => v / 100.0 * box_size[0],
        },
        MotionChannel::TranslateY => match spec.translate_unit() {
            TranslateUnit::Px => v,
            TranslateUnit::Percent => v / 100.0 * box_size[1],
        },
        _ => v,
    };
    (resolved, 0)
}

#[inline]
fn keyframe_track_id(spec_id: nativeview_abi::Key64, prop: u8) -> u32 {
    let hash = (spec_id.lo() ^ spec_id.hi()) & 0x07FF_FFFF;
    0x8000_0000 | (hash << 4) | u32::from(prop)
}

#[inline]
fn make_kf_stop(offset: f32, value_f32: f32, value_rgba: u32, easing_kind: u8, bz: [f32; 4]) -> NvAnimKeyframe {
    NvAnimKeyframe {
        offset,
        value_f32,
        value_rgba,
        easing_kind,
        bezier_x1: bz[0],
        bezier_y1: bz[1],
        bezier_x2: bz[2],
        bezier_y2: bz[3],
        ..NvAnimKeyframe::default()
    }
}

fn emit_keyframe_track(
    node_id: NodeId,
    track: KeyframeTrackView<'_>,
    base: &ChannelValues,
    box_size: [f32; 2],
    offloaded_kf: ChannelMask,
    scratch: &mut Vec<NvAnimKeyframe>,
    emit: &mut impl FnMut(&NvCompositorAnimation, &[NvAnimKeyframe]),
) {
    if !track.visible || (!track.running && !track.paused) {
        return;
    }
    let spec = track.spec;
    let Some((def_ek, def_bz)) = easing_to_abi(spec.default_easing()) else {
        return;
    };
    let bits = spec.channel_mask() & track.filter;
    let iterations = match spec.iteration_count() {
        IterationCount::Infinite => 0.0,
        IterationCount::Finite(n) => n,
    };
    let play_state = if track.paused { NV_COMP_ANIM_PLAY_PAUSED } else { NV_COMP_ANIM_PLAY_RUNNING };

    for ch in MotionChannel::ALL {
        if bits & ch.bit() == 0 || !offloaded_kf.contains(keyframe_channel_engine_channel(ch)) {
            continue;
        }
        let Some(prop) = keyframe_channel_prop(ch) else {
            continue;
        };
        scratch.clear();
        let (under_f32, under_rgba) = underlying_keyframe_value(ch, base);
        for i in 0..spec.step_count() {
            if spec.step_mask(i) & ch.bit() == 0 {
                continue;
            }
            let Some((ek, bz)) = easing_to_abi(spec.step_easing(i)) else {
                scratch.clear();
                break;
            };
            let offset = spec.step_offset(i);
            if scratch.is_empty() && offset > 0.0 {
                scratch.push(make_kf_stop(0.0, under_f32, under_rgba, def_ek, def_bz));
            }
            let (vf, vr) = step_keyframe_value(spec, i, ch, box_size);
            scratch.push(make_kf_stop(offset, vf, vr, ek, bz));
        }
        if scratch.is_empty() {
            continue;
        }
        if scratch.last().is_some_and(|k| k.offset < 1.0) {
            scratch.push(make_kf_stop(1.0, under_f32, under_rgba, def_ek, def_bz));
        }
        let anim = NvCompositorAnimation {
            node_id,
            track_id: keyframe_track_id(spec.id(), prop),
            generation: track.generation,
            property: prop,
            kind: NV_COMP_ANIM_KIND_KEYFRAME,
            direction: spec.direction() as u8,
            fill_mode: spec.fill_mode() as u8,
            play_state,
            easing_kind: def_ek,
            duration_ms: spec.duration_ms().0 as f32,
            delay_ms: spec.delay_ms().0 as f32,
            elapsed_ms: (track.elapsed_s * 1000.0) as f32,
            iterations,
            bezier_x1: def_bz[0],
            bezier_y1: def_bz[1],
            bezier_x2: def_bz[2],
            bezier_y2: def_bz[3],
            ..NvCompositorAnimation::default()
        };
        emit(&anim, scratch.as_slice());
    }
}

impl DeclarativeMotionTickHook {
    /// Computes active-slot [`TickDemand`] under `self.compositor_anim_caps`.
    pub(super) fn active_slots_demand(&self) -> TickDemand {
        if self.active_slots.is_empty() {
            return TickDemand::Idle;
        }
        let caps = self.compositor_anim_caps;
        if caps == 0 {
            return TickDemand::NextFrame;
        }
        let mut out = TickDemand::Idle;
        for &idx in &self.active_slots {
            if let Some(state) = self.slots.get(idx).and_then(Option::as_ref) {
                out = out.merge(compute_slot_demand(state, caps));
                if matches!(out, TickDemand::NextFrame) {
                    return TickDemand::NextFrame;
                }
            }
        }
        out
    }

    /// Emits all active compositor-offloaded animations for tracked slots (0 allocations once warm).
    pub(super) fn for_each_compositor_animation(
        &mut self,
        mut emit: impl FnMut(&NvCompositorAnimation, &[NvAnimKeyframe]),
    ) {
        let caps = self.compositor_anim_caps;
        if caps == 0 {
            return;
        }
        let mut scratch = core::mem::take(&mut self.keyframe_scratch);
        for i in 0..self.active_slots.len() {
            let idx = self.active_slots[i];
            let box_size = self.box_size(idx);
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                emit_slot_compositor_anims(state, box_size, caps, &mut scratch, &mut emit);
                state.clear_just_started();
            }
        }
        for i in 0..self.keyframe_slots.len() {
            let idx = self.keyframe_slots[i];
            let box_size = self.box_size(idx);
            let Some(state) = self.slots.get(idx).and_then(Option::as_ref) else {
                continue;
            };
            if state.in_active_list {
                continue;
            }
            emit_slot_compositor_anims(state, box_size, caps, &mut scratch, &mut emit);
        }
        self.keyframe_scratch = scratch;
    }
}

fn emit_slot_compositor_anims(
    state: &NodeMotionState,
    box_size: [f32; 2],
    caps: u32,
    scratch: &mut Vec<NvAnimKeyframe>,
    emit: &mut impl FnMut(&NvCompositorAnimation, &[NvAnimKeyframe]),
) {
    let offloaded_tr = offloaded_transition_mask(state, caps);
    if !offloaded_tr.is_empty() {
        if offloaded_tr.contains(Channel::Background)
            && let Some(a) = &state.channels.background
            && let Some(c) = build_color_transition(state.id, NV_COMP_ANIM_PROP_BACKGROUND, a)
        {
            emit(&c, &[]);
        }
        if offloaded_tr.contains(Channel::BorderColor)
            && let Some(a) = &state.channels.border_color
            && let Some(c) = build_color_transition(state.id, NV_COMP_ANIM_PROP_BORDER_COLOR, a)
        {
            emit(&c, &[]);
        }
        if offloaded_tr.contains(Channel::BorderRadius)
            && let Some(a) = &state.channels.border_radius
            && let Some(c) = build_scalar_transition(state.id, NV_COMP_ANIM_PROP_BORDER_RADIUS, a, a.from_value().max(0.0), a.target().max(0.0))
        {
            emit(&c, &[]);
        }
        if offloaded_tr.contains(Channel::Opacity)
            && let Some(a) = &state.channels.opacity
            && let Some(c) = build_scalar_transition(state.id, NV_COMP_ANIM_PROP_OPACITY, a, a.from_value().clamp(0.0, 1.0), a.target().clamp(0.0, 1.0))
        {
            emit(&c, &[]);
        }
        if offloaded_tr.contains(Channel::Transform)
            && let Some(a) = &state.channels.transform
        {
            emit_transform_transitions(state.id, a, emit);
        }
    }

    let offloaded_kf = offloaded_keyframe_channels(state, caps);
    if !offloaded_kf.is_empty() {
        let base = state.current_values();
        state.keyframes.for_each_track(|track| {
            emit_keyframe_track(state.id, track, &base, box_size, offloaded_kf, scratch, emit);
        });
    }
}
