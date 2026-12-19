//! Parsing of Lottie animated/static numeric properties (`a`/`k`), split position (`s:true,x,y`),
//! cubic-bezier keyframe tangents (`o`/`i`/`h`), and layer/group transforms (`ks`/`tr`).

use nativeview_codec::json::{JsonScanner, JsonValueKind};

use crate::builder::{Easing, FlatAssetWriter, TransformTracks};
use crate::parser::{parse_bool_tolerant, parse_f32_tolerant, LottieParseError};

#[derive(Debug, Clone)]
pub(crate) struct ParsedKeyframe {
    pub time: f32,
    pub start: [f32; 4],
    pub end: Option<[f32; 4]>,
    pub has_start: bool,
    pub easing: Easing,
}

#[derive(Debug, Clone)]
pub(crate) enum ParsedProp {
    Static([f32; 4]),
    Keyframes(Vec<ParsedKeyframe>),
}

impl ParsedProp {
    pub(crate) fn static_scalar(v: f32) -> Self {
        Self::Static([v, 0.0, 0.0, 0.0])
    }

    pub(crate) fn static_vec2(x: f32, y: f32) -> Self {
        Self::Static([x, y, 0.0, 0.0])
    }

    pub(crate) fn static_rgb(r: f32, g: f32, b: f32) -> Self {
        Self::Static([r, g, b, 1.0])
    }

    /// Normalizes legacy 0..255 RGB color channels into 0..1 when any channel exceeds 1.0.
    pub(crate) fn normalize_color(&mut self) {
        let norm = |v: &mut [f32; 4]| {
            if v[0] > 1.0 || v[1] > 1.0 || v[2] > 1.0 {
                v[0] = (v[0] / 255.0).clamp(0.0, 1.0);
                v[1] = (v[1] / 255.0).clamp(0.0, 1.0);
                v[2] = (v[2] / 255.0).clamp(0.0, 1.0);
            }
        };
        match self {
            Self::Static(v) => norm(v),
            Self::Keyframes(kfs) => {
                for kf in kfs {
                    norm(&mut kf.start);
                    if let Some(e) = &mut kf.end {
                        norm(e);
                    }
                }
            }
        }
    }

    pub(crate) fn write_track(&self, writer: &mut FlatAssetWriter, dims: usize) -> u32 {
        match self {
            Self::Static(v) => writer.add_static_track(&v[..dims]),
            Self::Keyframes(kfs) => {
                let mut resolved: Vec<(f32, [f32; 4], Easing)> = Vec::with_capacity(kfs.len());
                for i in 0..kfs.len() {
                    let kf = &kfs[i];
                    let val = if kf.has_start {
                        kf.start
                    } else if i > 0 {
                        kfs[i - 1].end.unwrap_or(kfs[i - 1].start)
                    } else {
                        [0.0; 4]
                    };
                    resolved.push((kf.time, val, kf.easing));
                }
                // Sort stably by keyframe time if input JSON was out of order.
                resolved.sort_by(|a, b| a.0.total_cmp(&b.0));
                writer.add_keyframed_track(dims, &resolved)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedTransform {
    pub anchor: ParsedProp,
    pub position: ParsedProp,
    pub scale: ParsedProp,
    pub rotation: ParsedProp,
    pub opacity: ParsedProp,
}

impl Default for ParsedTransform {
    fn default() -> Self {
        Self {
            anchor: ParsedProp::static_vec2(0.0, 0.0),
            position: ParsedProp::static_vec2(0.0, 0.0),
            scale: ParsedProp::static_vec2(100.0, 100.0),
            rotation: ParsedProp::static_scalar(0.0),
            opacity: ParsedProp::static_scalar(100.0),
        }
    }
}

pub(crate) fn write_transform(
    writer: &mut FlatAssetWriter,
    tr: &ParsedTransform,
) -> TransformTracks {
    TransformTracks {
        anchor: tr.anchor.write_track(writer, 2),
        position: tr.position.write_track(writer, 2),
        scale: tr.scale.write_track(writer, 2),
        rotation: tr.rotation.write_track(writer, 1),
        opacity: tr.opacity.write_track(writer, 1),
    }
}

pub(crate) fn parse_transform_obj(
    s: &mut JsonScanner<'_>,
) -> Result<ParsedTransform, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Object {
        s.skip_value()?;
        return Ok(ParsedTransform::default());
    }
    s.begin_object()?;
    let mut tr = ParsedTransform::default();
    while let Some(key) = s.next_key()? {
        match &*key {
            "a" => tr.anchor = parse_num_prop(s, [0.0, 0.0, 0.0, 0.0])?,
            "p" => tr.position = parse_position_prop(s)?,
            "s" => tr.scale = parse_num_prop(s, [100.0, 100.0, 100.0, 100.0])?,
            "r" | "rz" => tr.rotation = parse_num_prop(s, [0.0; 4])?,
            "o" => tr.opacity = parse_num_prop(s, [100.0, 0.0, 0.0, 0.0])?,
            _ => s.skip_value()?,
        }
    }
    Ok(tr)
}

/// Parses a Lottie position property, supporting both standard `{a, k}` and split `{s: true, x, y}`.
fn parse_position_prop(s: &mut JsonScanner<'_>) -> Result<ParsedProp, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Object {
        s.skip_value()?;
        return Ok(ParsedProp::static_vec2(0.0, 0.0));
    }
    s.begin_object()?;
    let mut split = false;
    let mut prop_x: Option<ParsedProp> = None;
    let mut prop_y: Option<ParsedProp> = None;
    let mut combined: Option<ParsedProp> = None;

    while let Some(key) = s.next_key()? {
        match &*key {
            "s" => split = parse_bool_tolerant(s)?,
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

    if split || (combined.is_none() && (prop_x.is_some() || prop_y.is_some())) {
        let px = prop_x.unwrap_or_else(|| ParsedProp::static_scalar(0.0));
        let py = prop_y.unwrap_or_else(|| ParsedProp::static_scalar(0.0));
        return Ok(merge_split_2d(&px, &py));
    }
    Ok(combined.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0)))
}

/// Merges separate X and Y scalar properties into one unified 2D track by sampling at the union of
/// keyframe times (preserving exact easing when both share timestamps or one is static).
fn merge_split_2d(px: &ParsedProp, py: &ParsedProp) -> ParsedProp {
    match (px, py) {
        (ParsedProp::Static(vx), ParsedProp::Static(vy)) => ParsedProp::static_vec2(vx[0], vy[0]),
        (ParsedProp::Keyframes(kx), ParsedProp::Static(vy)) => {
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
            ParsedProp::Keyframes(merged)
        }
        (ParsedProp::Static(vx), ParsedProp::Keyframes(ky)) => {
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
            ParsedProp::Keyframes(merged)
        }
        (ParsedProp::Keyframes(kx), ParsedProp::Keyframes(ky)) => {
            let mut times: Vec<f32> = Vec::with_capacity(kx.len() + ky.len());
            for k in kx {
                times.push(k.time);
            }
            for k in ky {
                if !times.iter().any(|&t| (t - k.time).abs() < 1e-4) {
                    times.push(k.time);
                }
            }
            times.sort_by(f32::total_cmp);
            let eval_1d = |kfs: &[ParsedKeyframe], t: f32| -> (f32, Easing) {
                if kfs.is_empty() {
                    return (0.0, Easing::LINEAR);
                }
                if t <= kfs[0].time {
                    return (kfs[0].start[0], kfs[0].easing);
                }
                let last = kfs.len() - 1;
                if t >= kfs[last].time {
                    let v = if kfs[last].has_start {
                        kfs[last].start[0]
                    } else if last > 0 {
                        kfs[last - 1].end.map_or(kfs[last - 1].start[0], |e| e[0])
                    } else {
                        0.0
                    };
                    return (v, Easing::LINEAR);
                }
                for i in 0..last {
                    if t >= kfs[i].time && t <= kfs[i + 1].time {
                        let span = (kfs[i + 1].time - kfs[i].time).max(1e-6);
                        let u = ((t - kfs[i].time) / span).clamp(0.0, 1.0);
                        let v0 = kfs[i].start[0];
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
                        return (v0 + (v1 - v0) * eased, kfs[i].easing);
                    }
                }
                (kfs[0].start[0], Easing::LINEAR)
            };
            let merged = times
                .into_iter()
                .map(|t| {
                    let (vx, ex) = eval_1d(kx, t);
                    let (vy, _) = eval_1d(ky, t);
                    ParsedKeyframe {
                        time: t,
                        start: [vx, vy, 0.0, 0.0],
                        end: None,
                        has_start: true,
                        easing: ex,
                    }
                })
                .collect();
            ParsedProp::Keyframes(merged)
        }
    }
}

/// Parses a standard Lottie numeric property object `{"a": 0|1, "k": ...}` (or raw number/array).
pub(crate) fn parse_num_prop(
    s: &mut JsonScanner<'_>,
    default_val: [f32; 4],
) -> Result<ParsedProp, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => Ok(ParsedProp::Static([
            parse_f32_tolerant(s)?,
            default_val[1],
            default_val[2],
            default_val[3],
        ])),
        JsonValueKind::Array => parse_k_value(s, default_val),
        JsonValueKind::Object => {
            s.begin_object()?;
            let mut result: Option<ParsedProp> = None;
            while let Some(key) = s.next_key()? {
                match &*key {
                    "k" => result = Some(parse_k_value(s, default_val)?),
                    _ => s.skip_value()?,
                }
            }
            Ok(result.unwrap_or(ParsedProp::Static(default_val)))
        }
        _ => {
            s.skip_value()?;
            Ok(ParsedProp::Static(default_val))
        }
    }
}

pub(crate) fn parse_k_value(
    s: &mut JsonScanner<'_>,
    default_val: [f32; 4],
) -> Result<ParsedProp, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => Ok(ParsedProp::Static([
            parse_f32_tolerant(s)?,
            default_val[1],
            default_val[2],
            default_val[3],
        ])),
        JsonValueKind::Array => {
            s.begin_array()?;
            let mut nums = default_val;
            let mut count = 0usize;
            let mut kfs: Vec<ParsedKeyframe> = Vec::new();
            let mut is_kf = false;
            while s.next_element()? {
                match s.peek_kind()? {
                    JsonValueKind::Object => {
                        is_kf = true;
                        kfs.push(parse_num_keyframe(s, default_val)?);
                    }
                    JsonValueKind::Number => {
                        let v = parse_f32_tolerant(s)?;
                        if count < 4 {
                            nums[count] = v;
                        }
                        count += 1;
                    }
                    _ => s.skip_value()?,
                }
            }
            if is_kf {
                Ok(ParsedProp::Keyframes(kfs))
            } else {
                Ok(ParsedProp::Static(nums))
            }
        }
        _ => {
            s.skip_value()?;
            Ok(ParsedProp::Static(default_val))
        }
    }
}

fn parse_num_keyframe(
    s: &mut JsonScanner<'_>,
    default_val: [f32; 4],
) -> Result<ParsedKeyframe, LottieParseError> {
    s.begin_object()?;
    let mut kf = ParsedKeyframe {
        time: 0.0,
        start: default_val,
        end: None,
        has_start: false,
        easing: Easing::LINEAR,
    };
    while let Some(key) = s.next_key()? {
        match &*key {
            "t" => kf.time = parse_f32_tolerant(s)?,
            "s" => {
                kf.start = parse_vec4_or_scalar(s, default_val)?;
                kf.has_start = true;
            }
            "e" => {
                kf.end = Some(parse_vec4_or_scalar(s, default_val)?);
            }
            "h" => kf.easing.hold = parse_bool_tolerant(s)?,
            "o" => {
                let (ox, oy) = parse_easing_handle(s, 0.0, 0.0)?;
                kf.easing.ox = ox;
                kf.easing.oy = oy;
            }
            "i" => {
                let (ix, iy) = parse_easing_handle(s, 1.0, 1.0)?;
                kf.easing.ix = ix;
                kf.easing.iy = iy;
            }
            _ => s.skip_value()?,
        }
    }
    Ok(kf)
}

pub(crate) fn parse_easing_handle(
    s: &mut JsonScanner<'_>,
    def_x: f32,
    def_y: f32,
) -> Result<(f32, f32), LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Object {
        s.skip_value()?;
        return Ok((def_x, def_y));
    }
    s.begin_object()?;
    let mut x = def_x;
    let mut y = def_y;
    while let Some(key) = s.next_key()? {
        match &*key {
            "x" => x = parse_first_f32(s, def_x)?,
            "y" => y = parse_first_f32(s, def_y)?,
            _ => s.skip_value()?,
        }
    }
    Ok((x, y))
}

fn parse_first_f32(s: &mut JsonScanner<'_>, default: f32) -> Result<f32, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => parse_f32_tolerant(s),
        JsonValueKind::Array => {
            s.begin_array()?;
            let mut val = default;
            let mut got = false;
            while s.next_element()? {
                if !got {
                    val = parse_f32_tolerant(s)?;
                    got = true;
                } else {
                    s.skip_value()?;
                }
            }
            Ok(val)
        }
        _ => {
            s.skip_value()?;
            Ok(default)
        }
    }
}

fn parse_vec4_or_scalar(
    s: &mut JsonScanner<'_>,
    default_val: [f32; 4],
) -> Result<[f32; 4], LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => Ok([
            parse_f32_tolerant(s)?,
            default_val[1],
            default_val[2],
            default_val[3],
        ]),
        JsonValueKind::Array => {
            s.begin_array()?;
            let mut out = default_val;
            let mut i = 0usize;
            while s.next_element()? {
                if i < 4 {
                    out[i] = parse_f32_tolerant(s)?;
                } else {
                    s.skip_value()?;
                }
                i += 1;
            }
            Ok(out)
        }
        _ => {
            s.skip_value()?;
            Ok(default_val)
        }
    }
}
