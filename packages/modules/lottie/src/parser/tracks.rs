//! Parsing of Lottie animated/static numeric properties (`a`/`k`/`sid`), split position
//! (`s:true,x,y`), cubic-bezier keyframe tangents (`o`/`i`/`h`), and layer/group transforms
//! (`ks`/`tr`).

use std::collections::{HashMap, HashSet};

use nativeview_abi::Key64;
use nativeview_codec::json::{JsonScanner, JsonValueKind};

use crate::builder::{Easing, FlatAssetWriter, TransformTracks};
use crate::format::MAX_LOTTIE_WORDS;
use crate::parser::split_position::parse_position_prop;
use crate::parser::{parse_bool_tolerant, parse_f32_tolerant, LottieParseError};
use crate::policy::{
    LOTTIE_KEYFRAME_WORDS, LOTTIE_MAX_SLOTS, LOTTIE_NONE_INDEX, LOTTIE_SLOT_COLOR,
    LOTTIE_SLOT_SCALAR, LOTTIE_SLOT_VEC2, LOTTIE_SLOT_VEC4, LOTTIE_TRACK_WORDS,
};

const MAX_PROP_KEYFRAMES: usize = MAX_LOTTIE_WORDS / LOTTIE_KEYFRAME_WORDS;

#[derive(Debug, Clone)]
pub(crate) struct ParsedKeyframe {
    pub time: f32,
    pub start: [f32; 4],
    pub end: Option<[f32; 4]>,
    pub has_start: bool,
    pub easing: Easing,
}

#[derive(Debug, Clone)]
pub(crate) enum ParsedPropValue {
    Static([f32; 4]),
    Keyframes(Vec<ParsedKeyframe>),
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedProp {
    pub value: ParsedPropValue,
    pub sid: Option<String>,
    pub inferred_dims: u8,
}

/// Shared emission context resolving Lottie 2.0 top-level `"slots"` defaults and deduplicating
/// emitted slot tracks across references so repeated `sid` bindings share one flat track.
pub(crate) struct SlotEmitCtx<'a> {
    pub top_slots: &'a HashMap<String, ParsedProp>,
    pub emitted_sids: HashSet<String>,
    emitted_top_tracks: HashMap<(String, usize, bool), u32>,
}

impl<'a> SlotEmitCtx<'a> {
    pub(crate) fn new(top_slots: &'a HashMap<String, ParsedProp>) -> Self {
        Self {
            top_slots,
            emitted_sids: HashSet::new(),
            emitted_top_tracks: HashMap::new(),
        }
    }

    /// Emits any top-level `"slots"` entries that were not bound by any layer property so
    /// `LottieAsset::slot(name)` still discovers them.
    pub(crate) fn emit_unused_slots(&mut self, writer: &mut FlatAssetWriter) {
        let mut unused: Vec<(&String, &ParsedProp)> = self
            .top_slots
            .iter()
            .filter(|(k, _)| !self.emitted_sids.contains(k.as_str()))
            .collect();
        unused.sort_by(|a, b| a.0.cmp(b.0));
        for (sid, prop) in unused {
            if writer.is_overflowed() || writer.slots.len() >= LOTTIE_MAX_SLOTS {
                break;
            }
            let is_color = sid.contains("color") || sid.contains("Color");
            let (kind, dims) = if is_color {
                (LOTTIE_SLOT_COLOR, 3)
            } else {
                match prop.inferred_dims {
                    0 | 1 => (LOTTIE_SLOT_SCALAR, 1),
                    2 => (LOTTIE_SLOT_VEC2, 2),
                    3 => (LOTTIE_SLOT_COLOR, 3),
                    _ => (LOTTIE_SLOT_VEC4, 4),
                }
            };
            let track = prop.write_raw_track_ex(writer, dims, kind == LOTTIE_SLOT_COLOR);
            if writer.is_overflowed() {
                break;
            }
            let slot_idx = writer.add_slot(Key64::of(sid.as_str()), kind, track);
            if slot_idx != LOTTIE_NONE_INDEX {
                writer.bind_track_slot(track, slot_idx);
            }
        }
    }
}

#[inline]
fn normalize_rgb_in_place(v: &mut [f32; 4]) {
    if v[0] > 1.0 || v[1] > 1.0 || v[2] > 1.0 {
        v[0] = (v[0] / 255.0).clamp(0.0, 1.0);
        v[1] = (v[1] / 255.0).clamp(0.0, 1.0);
        v[2] = (v[2] / 255.0).clamp(0.0, 1.0);
    }
}

impl ParsedProp {
    pub(crate) fn static_scalar(v: f32) -> Self {
        Self {
            value: ParsedPropValue::Static([v, 0.0, 0.0, 0.0]),
            sid: None,
            inferred_dims: 1,
        }
    }

    pub(crate) fn static_vec2(x: f32, y: f32) -> Self {
        Self {
            value: ParsedPropValue::Static([x, y, 0.0, 0.0]),
            sid: None,
            inferred_dims: 2,
        }
    }

    pub(crate) fn static_rgb(r: f32, g: f32, b: f32) -> Self {
        Self {
            value: ParsedPropValue::Static([r, g, b, 1.0]),
            sid: None,
            inferred_dims: 3,
        }
    }

    /// Normalizes legacy 0..255 RGB color channels into 0..1 when any channel exceeds 1.0.
    pub(crate) fn normalize_color(&mut self) {
        match &mut self.value {
            ParsedPropValue::Static(v) => normalize_rgb_in_place(v),
            ParsedPropValue::Keyframes(kfs) => {
                for kf in kfs {
                    normalize_rgb_in_place(&mut kf.start);
                    if let Some(e) = &mut kf.end {
                        normalize_rgb_in_place(e);
                    }
                }
            }
        }
    }

    pub(crate) fn write_raw_track(&self, writer: &mut FlatAssetWriter, dims: usize) -> u32 {
        self.write_raw_track_ex(writer, dims, false)
    }

    pub(crate) fn write_raw_track_ex(
        &self,
        writer: &mut FlatAssetWriter,
        dims: usize,
        normalize_color: bool,
    ) -> u32 {
        if writer.is_overflowed() {
            return LOTTIE_NONE_INDEX;
        }
        let dims = dims.clamp(1, 4);
        match &self.value {
            ParsedPropValue::Static(v) => {
                let mut val = *v;
                if normalize_color {
                    normalize_rgb_in_place(&mut val);
                }
                writer.add_static_track(&val[..dims])
            }
            ParsedPropValue::Keyframes(kfs) => {
                if kfs.len() > 1 {
                    let needed = kfs
                        .len()
                        .checked_mul(LOTTIE_KEYFRAME_WORDS + dims)
                        .and_then(|n| n.checked_add(LOTTIE_TRACK_WORDS));
                    if needed.is_none_or(|n| !writer.can_fit_words(n)) {
                        writer.mark_overflowed();
                        return LOTTIE_NONE_INDEX;
                    }
                }
                let mut resolved: Vec<(f32, [f32; 4], Easing)> = Vec::with_capacity(kfs.len());
                for i in 0..kfs.len() {
                    let kf = &kfs[i];
                    let mut val = if kf.has_start {
                        kf.start
                    } else if i > 0 {
                        kfs[i - 1].end.unwrap_or(kfs[i - 1].start)
                    } else {
                        [0.0; 4]
                    };
                    if normalize_color {
                        normalize_rgb_in_place(&mut val);
                    }
                    resolved.push((kf.time, val, kf.easing));
                }
                resolved.sort_by(|a, b| a.0.total_cmp(&b.0));
                writer.add_keyframed_track(dims, &resolved)
            }
        }
    }

    pub(crate) fn write_track_with_slot(
        &self,
        writer: &mut FlatAssetWriter,
        slots: &mut SlotEmitCtx<'_>,
        dims: usize,
        is_color: bool,
    ) -> u32 {
        if writer.is_overflowed() {
            return LOTTIE_NONE_INDEX;
        }
        let Some(sid) = self.sid.as_deref() else {
            return self.write_raw_track(writer, dims);
        };
        let slot_kind = if is_color {
            LOTTIE_SLOT_COLOR
        } else {
            match dims {
                1 => LOTTIE_SLOT_SCALAR,
                2 => LOTTIE_SLOT_VEC2,
                3 => LOTTIE_SLOT_COLOR,
                _ => LOTTIE_SLOT_VEC4,
            }
        };
        if let Some(top_prop) = slots.top_slots.get(sid) {
            let cache_key = (sid.to_owned(), dims, is_color);
            if let Some(&cached_track) = slots.emitted_top_tracks.get(&cache_key) {
                return cached_track;
            }
            let track = top_prop.write_raw_track_ex(writer, dims, is_color);
            if writer.is_overflowed() {
                return LOTTIE_NONE_INDEX;
            }
            let slot_idx = writer.add_slot(Key64::of(sid), slot_kind, track);
            if slot_idx != LOTTIE_NONE_INDEX {
                writer.bind_track_slot(track, slot_idx);
            }
            slots.emitted_sids.insert(sid.to_owned());
            slots.emitted_top_tracks.insert(cache_key, track);
            return track;
        }

        let track = self.write_raw_track_ex(writer, dims, is_color);
        if writer.is_overflowed() {
            return LOTTIE_NONE_INDEX;
        }
        let slot_idx = writer.add_slot(Key64::of(sid), slot_kind, track);
        if slot_idx != LOTTIE_NONE_INDEX {
            writer.bind_track_slot(track, slot_idx);
        }
        slots.emitted_sids.insert(sid.to_owned());
        track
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
    slots: &mut SlotEmitCtx<'_>,
    tr: &ParsedTransform,
) -> TransformTracks {
    TransformTracks {
        anchor: tr.anchor.write_track_with_slot(writer, slots, 2, false),
        position: tr.position.write_track_with_slot(writer, slots, 2, false),
        scale: tr.scale.write_track_with_slot(writer, slots, 2, false),
        rotation: tr.rotation.write_track_with_slot(writer, slots, 1, false),
        opacity: tr.opacity.write_track_with_slot(writer, slots, 1, false),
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

/// Parses a standard Lottie numeric property object `{"a": 0|1, "k": ..., "sid": "..."}` (or raw number/array).
pub(crate) fn parse_num_prop(
    s: &mut JsonScanner<'_>,
    default_val: [f32; 4],
) -> Result<ParsedProp, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => Ok(ParsedProp {
            value: ParsedPropValue::Static([
                parse_f32_tolerant(s)?,
                default_val[1],
                default_val[2],
                default_val[3],
            ]),
            sid: None,
            inferred_dims: 1,
        }),
        JsonValueKind::Array => parse_k_value(s, default_val),
        JsonValueKind::Object => {
            s.begin_object()?;
            let mut result: Option<ParsedProp> = None;
            let mut sid: Option<String> = None;
            while let Some(key) = s.next_key()? {
                match &*key {
                    "k" => result = Some(parse_k_value(s, default_val)?),
                    "sid" => sid = Some(s.parse_str()?.into_owned()),
                    _ => s.skip_value()?,
                }
            }
            let mut prop = result.unwrap_or(ParsedProp {
                value: ParsedPropValue::Static(default_val),
                sid: None,
                inferred_dims: 1,
            });
            if sid.is_some() {
                prop.sid = sid;
            }
            Ok(prop)
        }
        _ => {
            s.skip_value()?;
            Ok(ParsedProp {
                value: ParsedPropValue::Static(default_val),
                sid: None,
                inferred_dims: 1,
            })
        }
    }
}

pub(crate) fn parse_k_value(
    s: &mut JsonScanner<'_>,
    default_val: [f32; 4],
) -> Result<ParsedProp, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => Ok(ParsedProp {
            value: ParsedPropValue::Static([
                parse_f32_tolerant(s)?,
                default_val[1],
                default_val[2],
                default_val[3],
            ]),
            sid: None,
            inferred_dims: 1,
        }),
        JsonValueKind::Array => {
            s.begin_array()?;
            let mut nums = default_val;
            let mut count = 0usize;
            let mut kfs: Vec<ParsedKeyframe> = Vec::new();
            let mut is_kf = false;
            let mut kf_dims = 1u8;
            while s.next_element()? {
                match s.peek_kind()? {
                    JsonValueKind::Object => {
                        is_kf = true;
                        if kfs.len() >= MAX_PROP_KEYFRAMES {
                            return Err(LottieParseError::new(
                                "Lottie property exceeds maximum keyframe limit",
                            ));
                        }
                        let (kf, d) = parse_num_keyframe(s, default_val)?;
                        kf_dims = kf_dims.max(d);
                        kfs.push(kf);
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
                Ok(ParsedProp {
                    value: ParsedPropValue::Keyframes(kfs),
                    sid: None,
                    inferred_dims: kf_dims,
                })
            } else {
                Ok(ParsedProp {
                    value: ParsedPropValue::Static(nums),
                    sid: None,
                    inferred_dims: count.clamp(1, 4) as u8,
                })
            }
        }
        _ => {
            s.skip_value()?;
            Ok(ParsedProp {
                value: ParsedPropValue::Static(default_val),
                sid: None,
                inferred_dims: 1,
            })
        }
    }
}

fn parse_num_keyframe(
    s: &mut JsonScanner<'_>,
    default_val: [f32; 4],
) -> Result<(ParsedKeyframe, u8), LottieParseError> {
    s.begin_object()?;
    let mut kf = ParsedKeyframe {
        time: 0.0,
        start: default_val,
        end: None,
        has_start: false,
        easing: Easing::LINEAR,
    };
    let mut dims = 1u8;
    while let Some(key) = s.next_key()? {
        match &*key {
            "t" => kf.time = parse_f32_tolerant(s)?,
            "s" => {
                let (v, d) = parse_vec4_or_scalar(s, default_val)?;
                kf.start = v;
                kf.has_start = true;
                dims = dims.max(d);
            }
            "e" => {
                let (v, d) = parse_vec4_or_scalar(s, default_val)?;
                kf.end = Some(v);
                dims = dims.max(d);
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
    Ok((kf, dims))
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
) -> Result<([f32; 4], u8), LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => Ok((
            [
                parse_f32_tolerant(s)?,
                default_val[1],
                default_val[2],
                default_val[3],
            ],
            1,
        )),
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
            Ok((out, i.clamp(1, 4) as u8))
        }
        _ => {
            s.skip_value()?;
            Ok((default_val, 1))
        }
    }
}
