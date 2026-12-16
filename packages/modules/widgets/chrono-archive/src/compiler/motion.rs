//! Decoder from `nv.motion` `ANIMATIONS` (`nv.res.animations`) into continuous iOS 27
//! `DisplayList` Effect tag-11 (`DlEffectAnimation`) loops.

use nativeview_motion::Motion;

use crate::display_list::{DlEffectAnimation, DlTiming, Vec2};
use crate::scene_tables::SceneCursor;

/// Decodes `nv.motion` `ANIMATIONS` (`nv.res.animations`) into continuous iOS 27 `DlEffectAnimation`s.
pub(crate) fn decode_motion_animations(
    scene: &SceneCursor<'_>,
    idx: usize,
    size: Vec2,
) -> Vec<DlEffectAnimation> {
    let Some(mrow) = scene.words_of::<Motion>(idx) else {
        return Vec::new();
    };
    let Some(words) = scene.read_resource_words(mrow, Motion::ANIMATIONS) else {
        return Vec::new();
    };
    let count = words.first().copied().unwrap_or(0) as usize;
    let mut pos = 1usize;
    let mut out = Vec::new();

    for _ in 0..count {
        if pos + 12 > words.len() {
            break;
        }
        let duration_ms = words[pos + 2];
        let delay_ms = words[pos + 3];
        let iterations = f32::from_bits(words[pos + 4]);
        let flags = words[pos + 5];
        let easing_tag = words[pos + 6];
        let e0 = f32::from_bits(words[pos + 7]);
        let e1 = f32::from_bits(words[pos + 8]);
        let e2 = f32::from_bits(words[pos + 9]);
        let e3 = f32::from_bits(words[pos + 10]);
        let step_count = words[pos + 11] as usize;
        pos += 12;

        let step_words = step_count.saturating_mul(16);
        if pos + step_words > words.len() {
            break;
        }
        if step_count >= 2 {
            let first = &words[pos..pos + 16];
            let last = &words[pos + (step_count - 1) * 16..pos + step_count * 16];
            let f_mask = first[0] & 0x3FF;
            let l_mask = last[0] & 0x3FF;
            let common = f_mask & l_mask;

            let dir = flags & 0x03;
            let autoreverses = dir == 2 || dir == 3;
            let repeat_count = if iterations.is_infinite() || iterations <= 0.0 {
                None
            } else {
                Some(iterations.round() as i64)
            };
            let bezier = match easing_tag {
                0 => None, // linear
                1 => Some((0.25, 0.1, 0.25, 1.0)),
                2 => Some((0.42, 0.0, 1.0, 1.0)),
                3 => Some((0.0, 0.0, 0.58, 1.0)),
                4 => Some((0.42, 0.0, 0.58, 1.0)),
                5 => Some((f64::from(e0), f64::from(e1), f64::from(e2), f64::from(e3))),
                _ => Some((0.42, 0.0, 0.58, 1.0)),
            };
            let timing = DlTiming {
                duration_s: f64::from(duration_ms.max(16)) / 1000.0,
                bezier,
                delay_s: f64::from(delay_ms) / 1000.0,
                repeat_count,
                autoreverses,
                speed: 1.0,
            };

            // Channels: 0=Opacity, 5=TranslateX, 6=TranslateY, 7=ScaleX, 8=ScaleY, 9=RotateDeg
            if (common & ((1 << 5) | (1 << 6))) != 0 {
                let fx =
                    if (common & (1 << 5)) != 0 { f32::from_bits(first[6 + 5]) } else { 0.0 };
                let fy =
                    if (common & (1 << 6)) != 0 { f32::from_bits(first[6 + 6]) } else { 0.0 };
                let tx =
                    if (common & (1 << 5)) != 0 { f32::from_bits(last[6 + 5]) } else { 0.0 };
                let ty =
                    if (common & (1 << 6)) != 0 { f32::from_bits(last[6 + 6]) } else { 0.0 };
                out.push(DlEffectAnimation::Offset {
                    from: Vec2::new(fx, fy),
                    to: Vec2::new(tx, ty),
                    timing,
                    size,
                });
            }
            if (common & ((1 << 7) | (1 << 8))) != 0 {
                let fx =
                    if (common & (1 << 7)) != 0 { f32::from_bits(first[6 + 7]) } else { 1.0 };
                let fy =
                    if (common & (1 << 8)) != 0 { f32::from_bits(first[6 + 8]) } else { 1.0 };
                let tx =
                    if (common & (1 << 7)) != 0 { f32::from_bits(last[6 + 7]) } else { 1.0 };
                let ty =
                    if (common & (1 << 8)) != 0 { f32::from_bits(last[6 + 8]) } else { 1.0 };
                out.push(DlEffectAnimation::Scale {
                    from: Vec2::new(fx, fy),
                    to: Vec2::new(tx, ty),
                    anchor: Vec2::new(0.5, 0.5),
                    timing,
                    size,
                });
            }
            if (common & (1 << 9)) != 0 {
                let fr = f64::from(f32::from_bits(first[6 + 9])).to_radians();
                let tr = f64::from(f32::from_bits(last[6 + 9])).to_radians();
                out.push(DlEffectAnimation::Rotation {
                    from_rad: fr,
                    to_rad: tr,
                    anchor: Vec2::new(0.5, 0.5),
                    timing,
                    size,
                });
            }
            if (common & (1 << 0)) != 0 {
                let fo = f32::from_bits(first[6]);
                let to = f32::from_bits(last[6]);
                out.push(DlEffectAnimation::Opacity { from: fo, to, timing, size });
            }
        }
        pos += step_words;
    }
    out
}
