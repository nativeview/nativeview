//! Parsing and stop normalization for Lottie gradients (`gf`/`gs` `"g": {"p", "k"}`) and
//! stroke dash arrays (`st`/`gs` `"d": [{"n": "d"|"g"|"o", "v": ...}]`).

use nativeview_codec::json::{JsonScanner, JsonValueKind};

use crate::builder::{Easing, FlatAssetWriter, GradientStopInput, LottieDashItem, LottieDashKind};
use crate::parser::tracks::{parse_easing_handle, parse_num_prop, ParsedProp, SlotEmitCtx};
use crate::format::MAX_LOTTIE_WORDS;
use crate::parser::{
    parse_bool_tolerant, parse_f32_tolerant, parse_i64_tolerant, LottieParseError, ParseBudget,
};
use crate::policy::{
    LOTTIE_GRADIENT_WORDS, LOTTIE_KEYFRAME_WORDS, LOTTIE_MAX_DASH_ITEMS, LOTTIE_MAX_GRADIENTS,
    LOTTIE_MAX_GRADIENT_STOPS,
};

const MAX_GRADIENT_KEYFRAMES: usize = MAX_LOTTIE_WORDS / (LOTTIE_KEYFRAME_WORDS + 5);
const MAX_GRADIENT_RAW_FLOATS: usize = 4096;

#[derive(Debug, Clone)]
pub(crate) struct ParsedDashEntry {
    pub kind: LottieDashKind,
    pub value: ParsedProp,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ParsedDashList {
    pub items: Vec<ParsedDashEntry>,
    pub offset: Option<ParsedProp>,
}

impl ParsedDashList {
    pub(crate) fn write(
        &self,
        writer: &mut FlatAssetWriter,
        slots: &mut SlotEmitCtx<'_>,
    ) -> (Vec<LottieDashItem>, Option<u32>) {
        let mut out = Vec::with_capacity(self.items.len().min(LOTTIE_MAX_DASH_ITEMS));
        for entry in self.items.iter().take(LOTTIE_MAX_DASH_ITEMS) {
            let track = entry.value.write_track_with_slot(writer, slots, 1, false);
            out.push(LottieDashItem {
                kind: entry.kind,
                track,
            });
        }
        let offset = self
            .offset
            .as_ref()
            .map(|p| p.write_track_with_slot(writer, slots, 1, false));
        (out, offset)
    }
}

pub(crate) fn parse_dashes_array(
    s: &mut JsonScanner<'_>,
) -> Result<ParsedDashList, LottieParseError> {
    s.begin_array()?;
    let mut list = ParsedDashList::default();
    while s.next_element()? {
        if s.peek_kind()? != JsonValueKind::Object {
            s.skip_value()?;
            continue;
        }
        s.begin_object()?;
        let mut kind_str = String::new();
        let mut val: Option<ParsedProp> = None;
        while let Some(key) = s.next_key()? {
            match &*key {
                "n" => kind_str = s.parse_str()?.into_owned(),
                "v" => val = Some(parse_num_prop(s, [0.0; 4])?),
                _ => s.skip_value()?,
            }
        }
        let Some(prop) = val else {
            continue;
        };
        match kind_str.as_str() {
            "o" => list.offset = Some(prop),
            "g" => list.items.push(ParsedDashEntry {
                kind: LottieDashKind::Gap,
                value: prop,
            }),
            "d" => list.items.push(ParsedDashEntry {
                kind: LottieDashKind::Dash,
                value: prop,
            }),
            _ => {}
        }
    }
    Ok(list)
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedGradientKf {
    pub time: f32,
    pub stops: Vec<GradientStopInput>,
    pub easing: Easing,
}

#[derive(Debug, Clone)]
pub(crate) enum ParsedGradientStops {
    Static(Vec<GradientStopInput>),
    Keyframes(Vec<ParsedGradientKf>),
}

impl Default for ParsedGradientStops {
    fn default() -> Self {
        Self::Static(vec![
            GradientStopInput::rgb(0.0, 0.0, 0.0, 0.0),
            GradientStopInput::rgb(1.0, 1.0, 1.0, 1.0),
        ])
    }
}

impl ParsedGradientStops {
    pub(crate) fn write(&self, writer: &mut FlatAssetWriter) -> u32 {
        if writer.is_overflowed() || writer.gradients.len() >= LOTTIE_MAX_GRADIENTS {
            writer.mark_overflowed();
            return 0;
        }
        match self {
            Self::Static(stops) => writer.add_static_gradient(stops),
            Self::Keyframes(kfs) => {
                if kfs.is_empty() {
                    return writer.add_static_gradient(&[]);
                }
                if kfs.len() == 1 {
                    return writer.add_static_gradient(&kfs[0].stops);
                }
                let target_count = kfs
                    .iter()
                    .map(|k| k.stops.len())
                    .max()
                    .unwrap_or(1)
                    .clamp(1, LOTTIE_MAX_GRADIENT_STOPS);
                let needed = kfs
                    .len()
                    .checked_mul(LOTTIE_KEYFRAME_WORDS + target_count * 5)
                    .and_then(|n| n.checked_add(LOTTIE_GRADIENT_WORDS));
                if needed.is_none_or(|n| !writer.can_fit_words(n)) {
                    writer.mark_overflowed();
                    return 0;
                }
                let mut order: Vec<usize> = (0..kfs.len()).collect();
                order.sort_by(|&a, &b| kfs[a].time.total_cmp(&kfs[b].time));
                let normalized: Vec<(f32, Vec<GradientStopInput>, Easing)> = order
                    .into_iter()
                    .map(|idx| {
                        let k = &kfs[idx];
                        (k.time, resample_stops(&k.stops, target_count), k.easing)
                    })
                    .collect();
                let refs: Vec<(f32, &[GradientStopInput], Easing)> = normalized
                    .iter()
                    .map(|(t, s, e)| (*t, s.as_slice(), *e))
                    .collect();
                writer.add_keyframed_gradient(target_count, &refs)
            }
        }
    }
}

pub(crate) fn parse_gradient_obj(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<ParsedGradientStops, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Object {
        s.skip_value()?;
        return Ok(ParsedGradientStops::default());
    }
    budget.charge_gradient()?;
    s.begin_object()?;
    let mut color_count: usize = 0;
    let mut raw_static: Option<Vec<f32>> = None;
    let mut raw_kfs: Option<Vec<RawGradientKf>> = None;

    while let Some(key) = s.next_key()? {
        match &*key {
            "p" => color_count = parse_i64_tolerant(s)?.max(0) as usize,
            "k" => {
                let (st, kfs) = parse_gradient_k_prop(s, budget)?;
                raw_static = st;
                raw_kfs = kfs;
            }
            _ => s.skip_value()?,
        }
    }

    if let Some(kfs) = raw_kfs {
        let mut out = Vec::with_capacity(kfs.len());
        let mut max_stops = 1usize;
        for i in 0..kfs.len() {
            let (t, ref start, _, ease) = kfs[i];
            let vals = if let Some(v) = start {
                v.as_slice()
            } else if i > 0 {
                kfs[i - 1]
                    .2
                    .as_deref()
                    .or(kfs[i - 1].1.as_deref())
                    .unwrap_or(&[])
            } else {
                &[]
            };
            let cc = if color_count > 0 {
                color_count
            } else {
                (vals.len() / 4).max(1)
            };
            let stops = normalize_lottie_gradient_stops(vals, cc);
            max_stops = max_stops.max(stops.len().min(LOTTIE_MAX_GRADIENT_STOPS));
            budget.charge_keyframe_words(LOTTIE_KEYFRAME_WORDS + stops.len() * 5)?;
            out.push(ParsedGradientKf {
                time: t,
                stops,
                easing: ease,
            });
        }
        // Also bound the post-resample word footprint of this keyframed gradient before emission.
        let resampled_words = out
            .len()
            .saturating_mul(LOTTIE_KEYFRAME_WORDS + max_stops * 5);
        if resampled_words > MAX_LOTTIE_WORDS {
            return Err(LottieParseError::new(
                "Lottie gradient exceeds maximum word limit",
            ));
        }
        return Ok(ParsedGradientStops::Keyframes(out));
    }

    if let Some(vals) = raw_static {
        let cc = if color_count > 0 {
            color_count
        } else {
            (vals.len() / 4).max(1)
        };
        return Ok(ParsedGradientStops::Static(normalize_lottie_gradient_stops(
            &vals, cc,
        )));
    }

    Ok(ParsedGradientStops::default())
}

type RawGradientKf = (f32, Option<Vec<f32>>, Option<Vec<f32>>, Easing);
type ParsedGradK = (Option<Vec<f32>>, Option<Vec<RawGradientKf>>);

fn parse_gradient_k_prop(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<ParsedGradK, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Object => {
            s.begin_object()?;
            let mut st = None;
            let mut kfs = None;
            while let Some(key) = s.next_key()? {
                if &*key == "k" {
                    let (a, b) = parse_gradient_k_array(s, budget)?;
                    st = a;
                    kfs = b;
                } else {
                    s.skip_value()?;
                }
            }
            Ok((st, kfs))
        }
        JsonValueKind::Array => parse_gradient_k_array(s, budget),
        _ => {
            s.skip_value()?;
            Ok((None, None))
        }
    }
}

fn parse_gradient_k_array(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<ParsedGradK, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Array {
        s.skip_value()?;
        return Ok((None, None));
    }
    s.begin_array()?;
    let mut nums = Vec::new();
    let mut kfs = Vec::new();
    let mut is_kf = false;
    while s.next_element()? {
        match s.peek_kind()? {
            JsonValueKind::Object => {
                is_kf = true;
                if kfs.len() >= MAX_GRADIENT_KEYFRAMES {
                    return Err(LottieParseError::new(
                        "Lottie gradient exceeds maximum keyframe limit",
                    ));
                }
                budget.charge_keyframe_words(LOTTIE_KEYFRAME_WORDS)?;
                kfs.push(parse_gradient_kf_obj(s)?);
            }
            JsonValueKind::Number => {
                let v = parse_f32_tolerant(s)?;
                if nums.len() < MAX_GRADIENT_RAW_FLOATS {
                    nums.push(v);
                }
            }
            _ => s.skip_value()?,
        }
    }
    if is_kf {
        Ok((None, Some(kfs)))
    } else {
        Ok((Some(nums), None))
    }
}

fn parse_gradient_kf_obj(s: &mut JsonScanner<'_>) -> Result<RawGradientKf, LottieParseError> {
    s.begin_object()?;
    let mut time = 0.0f32;
    let mut start: Option<Vec<f32>> = None;
    let mut end: Option<Vec<f32>> = None;
    let mut easing = Easing::LINEAR;
    while let Some(key) = s.next_key()? {
        match &*key {
            "t" => time = parse_f32_tolerant(s)?,
            "s" => start = Some(parse_f32_vec(s)?),
            "e" => end = Some(parse_f32_vec(s)?),
            "h" => easing.hold = parse_bool_tolerant(s)?,
            "o" => {
                let (ox, oy) = parse_easing_handle(s, 0.0, 0.0)?;
                easing.ox = ox;
                easing.oy = oy;
            }
            "i" => {
                let (ix, iy) = parse_easing_handle(s, 1.0, 1.0)?;
                easing.ix = ix;
                easing.iy = iy;
            }
            _ => s.skip_value()?,
        }
    }
    Ok((time, start, end, easing))
}

fn parse_f32_vec(s: &mut JsonScanner<'_>) -> Result<Vec<f32>, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Array {
        s.skip_value()?;
        return Ok(Vec::new());
    }
    s.begin_array()?;
    let mut out = Vec::new();
    while s.next_element()? {
        let v = parse_f32_tolerant(s)?;
        if out.len() < MAX_GRADIENT_RAW_FLOATS {
            out.push(v);
        }
    }
    Ok(out)
}

/// Normalizes Lottie's packed `[t0, r0, g0, b0, ..., (at0, a0, ...)]` gradient array into
/// ascending 5-float stops `[offset, r, g, b, a]` (clamped to `1..=LOTTIE_MAX_GRADIENT_STOPS`).
pub(crate) fn normalize_lottie_gradient_stops(
    raw: &[f32],
    color_count: usize,
) -> Vec<GradientStopInput> {
    let max_color_stops = raw.len() / 4;
    let cc = color_count.min(max_color_stops);
    if cc == 0 {
        return vec![GradientStopInput::rgb(0.0, 0.0, 0.0, 0.0)];
    }

    let mut color_stops: Vec<(f32, [f32; 3])> = Vec::with_capacity(cc);
    for i in 0..cc {
        let base = i * 4;
        let t = raw[base].clamp(0.0, 1.0);
        let mut r = raw[base + 1];
        let mut g = raw[base + 2];
        let mut b = raw[base + 3];
        if r > 1.0 || g > 1.0 || b > 1.0 {
            r /= 255.0;
            g /= 255.0;
            b /= 255.0;
        }
        color_stops.push((t, [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)]));
    }
    color_stops.sort_by(|a, b| a.0.total_cmp(&b.0));

    let alpha_start = cc * 4;
    let alpha_count = raw.len().saturating_sub(alpha_start) / 2;
    if alpha_count == 0 {
        return color_stops
            .into_iter()
            .take(LOTTIE_MAX_GRADIENT_STOPS)
            .map(|(t, rgb)| GradientStopInput::rgba(t, rgb[0], rgb[1], rgb[2], 1.0))
            .collect();
    }

    let mut alpha_stops: Vec<(f32, f32)> = Vec::with_capacity(alpha_count);
    for j in 0..alpha_count {
        let base = alpha_start + j * 2;
        let t = raw[base].clamp(0.0, 1.0);
        let a = raw[base + 1].clamp(0.0, 1.0);
        alpha_stops.push((t, a));
    }
    alpha_stops.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut offsets: Vec<f32> = Vec::with_capacity(color_stops.len() + alpha_stops.len());
    for &(t, _) in &color_stops {
        offsets.push(t);
    }
    for &(t, _) in &alpha_stops {
        offsets.push(t);
    }
    offsets.sort_by(f32::total_cmp);

    let mut unique: Vec<f32> = Vec::with_capacity(offsets.len());
    for t in offsets {
        if unique.last().is_none_or(|&prev| (t - prev).abs() > 1e-4) {
            unique.push(t);
        }
    }
    if unique.len() > LOTTIE_MAX_GRADIENT_STOPS {
        unique.truncate(LOTTIE_MAX_GRADIENT_STOPS);
    }

    unique
        .into_iter()
        .map(|t| {
            let rgb = sample_color_stops(&color_stops, t);
            let a = sample_alpha_stops(&alpha_stops, t);
            GradientStopInput::rgba(t, rgb[0], rgb[1], rgb[2], a)
        })
        .collect()
}

fn sample_color_stops(stops: &[(f32, [f32; 3])], t: f32) -> [f32; 3] {
    if stops.len() == 1 || t <= stops[0].0 {
        return stops[0].1;
    }
    let last = stops.len() - 1;
    if t >= stops[last].0 {
        return stops[last].1;
    }
    for i in 0..last {
        let (t0, c0) = stops[i];
        let (t1, c1) = stops[i + 1];
        if t >= t0 && t <= t1 {
            let span = t1 - t0;
            if span <= 1e-6 {
                return c0;
            }
            let u = ((t - t0) / span).clamp(0.0, 1.0);
            return [
                c0[0] + (c1[0] - c0[0]) * u,
                c0[1] + (c1[1] - c0[1]) * u,
                c0[2] + (c1[2] - c0[2]) * u,
            ];
        }
    }
    stops[last].1
}

fn sample_alpha_stops(stops: &[(f32, f32)], t: f32) -> f32 {
    if stops.len() == 1 || t <= stops[0].0 {
        return stops[0].1;
    }
    let last = stops.len() - 1;
    if t >= stops[last].0 {
        return stops[last].1;
    }
    for i in 0..last {
        let (t0, a0) = stops[i];
        let (t1, a1) = stops[i + 1];
        if t >= t0 && t <= t1 {
            let span = t1 - t0;
            if span <= 1e-6 {
                return a0;
            }
            let u = ((t - t0) / span).clamp(0.0, 1.0);
            return a0 + (a1 - a0) * u;
        }
    }
    stops[last].1
}

fn resample_stops(stops: &[GradientStopInput], target_count: usize) -> Vec<GradientStopInput> {
    if stops.len() == target_count {
        return stops.to_vec();
    }
    if stops.is_empty() {
        return vec![GradientStopInput::rgb(0.0, 0.0, 0.0, 0.0); target_count];
    }
    let mut out = Vec::with_capacity(target_count);
    let denom = (target_count.saturating_sub(1)).max(1) as f32;
    for i in 0..target_count {
        let u = if target_count == 1 {
            0.0
        } else {
            (i as f32) / denom
        };
        let pos = u * ((stops.len() - 1) as f32);
        let lo = (pos.floor() as usize).min(stops.len() - 1);
        let hi = (lo + 1).min(stops.len() - 1);
        let f = pos - (lo as f32);
        let a = stops[lo];
        let b = stops[hi];
        out.push(GradientStopInput {
            offset: a.offset + (b.offset - a.offset) * f,
            r: a.r + (b.r - a.r) * f,
            g: a.g + (b.g - a.g) * f,
            b: a.b + (b.b - a.b) * f,
            a: a.a + (b.a - a.a) * f,
        });
    }
    out
}
