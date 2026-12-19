//! Allocation-free keyframe evaluation ([`evaluate_animation`]) with CSS per-property semantics:
//! each channel group interpolates between the steps that set it, missing `0%` / `100%` steps
//! take the node's underlying value, and the transform is one group whose unset axes keep the
//! underlying transform (exactly what `nativeview-motion-web` emits as full `transform` lists).

use nativeview_abi::ColorRgba;
use nativeview_tables::transform::Transform2D;

use crate::engine::{Channel, ChannelMask, ChannelValue, ChannelValues};

use super::{AnimationSpecView, MotionChannel, TranslateUnit, TRANSFORM_CHANNEL_BITS};

/// Engine channel groups and the keyframe channel bits each one reads.
const GROUPS: [(Channel, u16); 6] = [
    (Channel::Opacity, MotionChannel::Opacity.bit()),
    (Channel::Background, MotionChannel::Background.bit()),
    (Channel::BorderColor, MotionChannel::BorderColor.bit()),
    (Channel::TextColor, MotionChannel::TextColor.bit()),
    (Channel::BorderRadius, MotionChannel::BorderRadius.bit()),
    (Channel::Transform, TRANSFORM_CHANNEL_BITS),
];

/// Keyframe channel bits feeding the engine channels in `mask`.
pub(crate) fn bits_of(mask: ChannelMask) -> u16 {
    GROUPS.iter().filter(|(c, _)| mask.contains(*c)).fold(0, |b, &(_, bits)| b | bits)
}

/// Engine channels touched by keyframe channel `bits`.
pub(crate) fn channels_of(bits: u16) -> ChannelMask {
    GROUPS
        .iter()
        .filter(|&&(_, b)| bits & b != 0)
        .fold(ChannelMask::NONE, |m, &(c, _)| m.with(c))
}

/// Interpolates one channel group at keyframe progress `p` between the steps whose mask
/// intersects `bits` (implicit `0%` / `100%` steps carry `underlying`).
fn sample_group<V: ChannelValue>(
    spec: AnimationSpecView<'_>,
    p: f32,
    bits: u16,
    underlying: V,
    value_at: impl Fn(usize) -> V,
) -> V {
    let mut before: Option<usize> = None;
    let mut after: Option<usize> = None;
    for i in 0..spec.step_count() {
        if spec.step_mask(i) & bits == 0 {
            continue;
        }
        if spec.step_offset(i) <= p {
            before = Some(i);
        } else {
            after = Some(i);
            break;
        }
    }
    let (from_off, from, easing) = match before {
        Some(i) => (spec.step_offset(i), value_at(i), spec.step_easing(i)),
        None => (0.0, underlying, spec.default_easing()),
    };
    let (to_off, to) = match after {
        Some(i) => (spec.step_offset(i), value_at(i)),
        None if from_off >= 1.0 => return from,
        None => (1.0, underlying),
    };
    let span = to_off - from_off;
    let local = if span > 0.0 { ((p - from_off) / span).clamp(0.0, 1.0) } else { 1.0 };
    V::lerp(from, to, easing.sample(local))
}

/// Transform of step `i`: `underlying` with every axis the step sets replaced (percent
/// translations resolve against `box_size`).
#[inline]
fn step_transform(spec: AnimationSpecView<'_>, i: usize, underlying: Transform2D, box_size: [f32; 2]) -> Transform2D {
    let mask = spec.step_mask(i);
    let get = |ch: MotionChannel, base: f32| {
        if mask & ch.bit() == 0 { base } else { f32::from_bits(spec.step_value(i, ch)) }
    };
    let pct = |ch: MotionChannel, base: f32, extent: f32| {
        if mask & ch.bit() == 0 {
            base
        } else {
            let v = f32::from_bits(spec.step_value(i, ch));
            match spec.translate_unit() {
                TranslateUnit::Px => v,
                TranslateUnit::Percent => v / 100.0 * extent,
            }
        }
    };
    Transform2D {
        translate_x: pct(MotionChannel::TranslateX, underlying.translate_x, box_size[0]),
        translate_y: pct(MotionChannel::TranslateY, underlying.translate_y, box_size[1]),
        scale_x: get(MotionChannel::ScaleX, underlying.scale_x),
        scale_y: get(MotionChannel::ScaleY, underlying.scale_y),
        rotate_deg: get(MotionChannel::RotateDeg, underlying.rotate_deg),
        rotate_x: get(MotionChannel::RotateX, underlying.rotate_x),
        rotate_y: get(MotionChannel::RotateY, underlying.rotate_y),
        translate_z: get(MotionChannel::TranslateZ, underlying.translate_z),
        perspective: get(MotionChannel::Perspective, underlying.perspective).max(0.0),
        ..underlying
    }
}

/// Evaluates `spec` at keyframe progress `progress` (`0.0..=1.0`, see
/// [`super::AnimationTiming::progress_at`]) over `base`, restricted to the keyframe channels in
/// `filter`. Returns the values with every animated group replaced and the engine channels that
/// were replaced. Zero heap allocations.
pub fn evaluate_animation(
    spec: AnimationSpecView<'_>,
    progress: f32,
    mut base: ChannelValues,
    box_size: [f32; 2],
    filter: u16,
) -> (ChannelValues, ChannelMask) {
    let present = spec.channel_mask() & filter;
    let p = if progress.is_nan() { 0.0 } else { progress.clamp(0.0, 1.0) };
    let mut mask = ChannelMask::NONE;
    let scalar = |ch: MotionChannel| move |i: usize| f32::from_bits(spec.step_value(i, ch));
    let color = |ch: MotionChannel| move |i: usize| ColorRgba::from_u32(spec.step_value(i, ch));
    for (channel, bits) in GROUPS {
        let bits = bits & present;
        if bits == 0 {
            continue;
        }
        mask = mask.with(channel);
        match channel {
            // Like CSS computed values, step values clamp before interpolating.
            Channel::Opacity => {
                let at = scalar(MotionChannel::Opacity);
                // Clamping the result too keeps overshooting easings (springs, back-out beziers)
                // from extrapolating past the clamped endpoints.
                base.opacity =
                    sample_group(spec, p, bits, base.opacity.clamp(0.0, 1.0), |i| at(i).clamp(0.0, 1.0))
                        .clamp(0.0, 1.0);
            }
            Channel::Background => {
                base.background = sample_group(spec, p, bits, base.background, color(MotionChannel::Background));
            }
            Channel::BorderColor => {
                base.border_color =
                    sample_group(spec, p, bits, base.border_color, color(MotionChannel::BorderColor));
            }
            Channel::TextColor => {
                base.text_color = sample_group(spec, p, bits, base.text_color, color(MotionChannel::TextColor));
            }
            Channel::BorderRadius => {
                let at = scalar(MotionChannel::BorderRadius);
                base.border_radius =
                    sample_group(spec, p, bits, base.border_radius.max(0.0), |i| at(i).max(0.0)).max(0.0);
            }
            Channel::Transform => {
                let under = base.transform;
                base.transform =
                    sample_group(spec, p, bits, under, |i| step_transform(spec, i, under, box_size));
            }
            // No keyframe channel feeds corner shapes or filter lists.
            Channel::Corners | Channel::Filter | Channel::BackdropFilter => {}
        }
    }
    (base, mask)
}
