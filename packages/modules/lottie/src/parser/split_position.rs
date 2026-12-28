//! Parsing and O(N log N) / O(N) linear two-pointer merging for split Lottie 2D position
//! properties (`{"s": true, "x": ..., "y": ...}`).

use std::borrow::Cow;

use nativeview_codec::json::{JsonScanner, JsonValueKind};

use crate::builder::Easing;
use crate::parser::tracks::{
    parse_k_value, parse_num_prop, ParsedKeyframe, ParsedProp, ParsedPropValue,
};
use crate::parser::{parse_bool_tolerant, LottieParseError};

/// Parses a Lottie position property, supporting both standard `{a, k, sid}` and split
/// `{s: true, x, y}`.
pub(crate) fn parse_position_prop(s: &mut JsonScanner<'_>) -> Result<ParsedProp, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Object {
        s.skip_value()?;
        return Ok(ParsedProp::static_vec2(0.0, 0.0));
    }
    s.begin_object()?;
    let mut split = false;
    let mut prop_x: Option<ParsedProp> = None;
    let mut prop_y: Option<ParsedProp> = None;
    let mut combined: Option<ParsedProp> = None;
    let mut sid: Option<String> = None;

    while let Some(key) = s.next_key()? {
        match &*key {
            "s" => split = parse_bool_tolerant(s)?,
            "sid" => sid = Some(s.parse_str()?.into_owned()),
            "x" => {
                if s.peek_kind()? == JsonValueKind::Object {
                    prop_x = Some(parse_num_prop(s, [0.0; 4])?);
                } else {
                    s.skip_value()?;
                }
            }
            "y" => {
                if s.peek_kind()? == JsonValueKind::Object {
                    prop_y = Some(parse_num_prop(s, [0.0; 4])?);
                } else {
                    s.skip_value()?;
                }
            }
            "k" => combined = Some(parse_k_value(s, [0.0; 4])?),
            _ => s.skip_value()?,
        }
    }

    let mut result = if split || (combined.is_none() && (prop_x.is_some() || prop_y.is_some())) {
        let px = prop_x.unwrap_or_else(|| ParsedProp::static_scalar(0.0));
        let py = prop_y.unwrap_or_else(|| ParsedProp::static_scalar(0.0));
        merge_split_2d(&px, &py)
    } else {
        combined.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0))
    };
    if sid.is_some() {
        result.sid = sid;
    }
    Ok(result)
}

fn ensure_sorted_keyframes(kfs: &[ParsedKeyframe]) -> Cow<'_, [ParsedKeyframe]> {
    let sorted = kfs
        .windows(2)
        .all(|w| w[0].time.is_finite() && w[1].time.is_finite() && w[0].time <= w[1].time);
    if sorted {
        Cow::Borrowed(kfs)
    } else {
        let mut owned = kfs.to_vec();
        for kf in &mut owned {
            if !kf.time.is_finite() {
                kf.time = 0.0;
            }
        }
        owned.sort_by(|a, b| a.time.total_cmp(&b.time));
        Cow::Owned(owned)
    }
}

fn merge_sorted_times(kx: &[ParsedKeyframe], ky: &[ParsedKeyframe]) -> Vec<f32> {
    let mut times: Vec<f32> = Vec::with_capacity(kx.len() + ky.len());
    let mut ix = 0usize;
    let mut iy = 0usize;
    let mut push_unique = |t: f32| {
        if times.last().is_none_or(|&prev| (t - prev).abs() >= 1e-4) {
            times.push(t);
        }
    };
    while ix < kx.len() && iy < ky.len() {
        let tx = kx[ix].time;
        let ty = ky[iy].time;
        if tx <= ty {
            push_unique(tx);
            ix += 1;
        } else {
            push_unique(ty);
            iy += 1;
        }
    }
    while ix < kx.len() {
        push_unique(kx[ix].time);
        ix += 1;
    }
    while iy < ky.len() {
        push_unique(ky[iy].time);
        iy += 1;
    }
    times
}

#[inline]
fn keyframe_start_x(kfs: &[ParsedKeyframe], idx: usize) -> f32 {
    if kfs[idx].has_start {
        kfs[idx].start[0]
    } else if idx > 0 {
        kfs[idx - 1].end.map_or(kfs[idx - 1].start[0], |e| e[0])
    } else {
        0.0
    }
}

fn eval_1d_sorted(kfs: &[ParsedKeyframe], cursor: &mut usize, t: f32) -> (f32, Easing) {
    if kfs.is_empty() {
        return (0.0, Easing::LINEAR);
    }
    if t <= kfs[0].time {
        return (kfs[0].start[0], kfs[0].easing);
    }
    let last = kfs.len() - 1;
    if t >= kfs[last].time {
        return (keyframe_start_x(kfs, last), Easing::LINEAR);
    }
    while *cursor + 1 < last && kfs[*cursor + 1].time <= t {
        *cursor += 1;
    }
    let i = *cursor;
    let v0 = keyframe_start_x(kfs, i);
    if (t - kfs[i].time).abs() <= 1e-6 {
        return (v0, kfs[i].easing);
    }
    let span = (kfs[i + 1].time - kfs[i].time).max(1e-6);
    let u = ((t - kfs[i].time) / span).clamp(0.0, 1.0);
    let v1 = if kfs[i + 1].has_start {
        kfs[i + 1].start[0]
    } else {
        kfs[i].end.map_or(v0, |e| e[0])
    };
    let eased = if kfs[i].easing.hold {
        0.0
    } else {
        crate::eval::solve_cubic_bezier_easing(
            u,
            kfs[i].easing.ox,
            kfs[i].easing.oy,
            kfs[i].easing.ix,
            kfs[i].easing.iy,
        )
    };
    (v0 + (v1 - v0) * eased, kfs[i].easing)
}

/// Merges separate X and Y scalar properties into one unified 2D track in O(N) when inputs are
/// sorted (O(N log N) otherwise) by sampling at the union of keyframe times.
fn merge_split_2d(px: &ParsedProp, py: &ParsedProp) -> ParsedProp {
    let val = match (&px.value, &py.value) {
        (ParsedPropValue::Static(vx), ParsedPropValue::Static(vy)) => {
            ParsedPropValue::Static([vx[0], vy[0], 0.0, 0.0])
        }
        (ParsedPropValue::Keyframes(kx), ParsedPropValue::Static(vy)) => {
            let merged = kx
                .iter()
                .map(|k| ParsedKeyframe {
                    time: k.time,
                    start: [k.start[0], vy[0], 0.0, 0.0],
                    end: k.end.map(|e| [e[0], vy[0], 0.0, 0.0]),
                    has_start: k.has_start,
                    easing: k.easing,
                })
                .collect();
            ParsedPropValue::Keyframes(merged)
        }
        (ParsedPropValue::Static(vx), ParsedPropValue::Keyframes(ky)) => {
            let merged = ky
                .iter()
                .map(|k| ParsedKeyframe {
                    time: k.time,
                    start: [vx[0], k.start[0], 0.0, 0.0],
                    end: k.end.map(|e| [vx[0], e[0], 0.0, 0.0]),
                    has_start: k.has_start,
                    easing: k.easing,
                })
                .collect();
            ParsedPropValue::Keyframes(merged)
        }
        (ParsedPropValue::Keyframes(kx), ParsedPropValue::Keyframes(ky)) => {
            let sx = ensure_sorted_keyframes(kx);
            let sy = ensure_sorted_keyframes(ky);
            let times = merge_sorted_times(&sx, &sy);
            let mut cx = 0usize;
            let mut cy = 0usize;
            let merged = times
                .into_iter()
                .map(|t| {
                    let (vx, ex) = eval_1d_sorted(&sx, &mut cx, t);
                    let (vy, _) = eval_1d_sorted(&sy, &mut cy, t);
                    ParsedKeyframe {
                        time: t,
                        start: [vx, vy, 0.0, 0.0],
                        end: None,
                        has_start: true,
                        easing: ex,
                    }
                })
                .collect();
            ParsedPropValue::Keyframes(merged)
        }
    };
    ParsedProp {
        value: val,
        sid: None,
        inferred_dims: 2,
    }
}
