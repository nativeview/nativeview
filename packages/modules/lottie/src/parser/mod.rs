//! Zero-`serde_json` Lottie JSON parser built on [`nativeview_codec::json::JsonScanner`].
//!
//! Compiles standard Lottie 1.0 & 2.0 JSON (`v`, `fr`, `ip`, `op`, `w`, `h`, `markers`, `slots`,
//! `assets` precomps, `layers` with parent-child transforms and `tt`/`td`/`tp` track mattes,
//! cubic-bezier easing keyframes, bezier path morphing, rounded rects, ellipses, polystars,
//! solid/gradient fills, solid/gradient dashed strokes, trim paths, groups, solids, and precomps)
//! directly into a validated flat `NVLT` v2 [`LottieAsset`].

mod emit;
mod gradients;
mod masks;
mod shapes;
mod tracks;

use std::collections::HashMap;
use std::fmt;

use nativeview_abi::Key64;
use nativeview_codec::json::{JsonError, JsonLimits, JsonScanner, JsonValueKind};
use nativeview_store::Rgba;

use crate::builder::{FlatAssetWriter, TransformTracks};
use crate::format::LottieAsset;
use crate::policy::{
    LOTTIE_DEFAULT_FPS, LOTTIE_LAYER_FLAG_HIDDEN, LOTTIE_LAYER_FLAG_MATTE_SOURCE,
    LOTTIE_LAYER_NULL, LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_SHAPE, LOTTIE_LAYER_SOLID,
    LOTTIE_MATTE_LUMA_INVERTED, LOTTIE_MATTE_NONE, LOTTIE_MAX_JSON_BYTES, LOTTIE_MAX_LAYERS,
    LOTTIE_NONE_INDEX,
};

use self::masks::{emit_mask_matte_layer, parse_masks_array, ParsedMask};
use self::shapes::{parse_shapes_array, ParsedShape};
use self::tracks::{
    parse_num_prop, parse_transform_obj, write_transform, ParsedProp, ParsedTransform, SlotEmitCtx,
};

/// Error returned when parsing or validating a Lottie JSON document fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LottieParseError {
    /// Human-readable description of the parse or validation error.
    pub message: String,
    /// Optional byte offset in the source JSON.
    pub pos: Option<usize>,
}

impl LottieParseError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            pos: None,
        }
    }

    pub(crate) fn from_json(err: JsonError) -> Self {
        Self {
            message: format!("invalid Lottie JSON: {err}"),
            pos: Some(err.pos),
        }
    }
}

impl fmt::Display for LottieParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(pos) = self.pos {
            write!(f, "{} (byte {})", self.message, pos)
        } else {
            write!(f, "{}", self.message)
        }
    }
}

impl std::error::Error for LottieParseError {}

impl From<JsonError> for LottieParseError {
    fn from(err: JsonError) -> Self {
        Self::from_json(err)
    }
}

pub(crate) struct ParsedLayer {
    pub ty: i64,
    pub ind: Option<i64>,
    pub parent: Option<i64>,
    pub ip: f32,
    pub op: f32,
    pub st: f32,
    pub sr: f32,
    pub hidden: bool,
    pub is_matte_source: bool,
    pub matte_mode: u32,
    pub matte_parent_ind: Option<i64>,
    pub ks: ParsedTransform,
    pub shapes: Vec<ParsedShape>,
    pub masks: Vec<ParsedMask>,
    pub ref_id: Option<String>,
    pub solid_color: Rgba,
    pub solid_w: f32,
    pub solid_h: f32,
}

struct ParsedPrecomp {
    id: String,
    layers: Vec<ParsedLayer>,
}

struct ParsedMarker {
    name: String,
    time: f32,
    duration: f32,
}

/// Parses a Lottie JSON string into a validated flat [`LottieAsset`].
pub fn parse_lottie_json(json: &str) -> Result<LottieAsset, LottieParseError> {
    parse_lottie_json_bytes(json.as_bytes())
}

/// Parses Lottie JSON UTF-8 bytes into a validated flat [`LottieAsset`].
pub fn parse_lottie_json_bytes(bytes: &[u8]) -> Result<LottieAsset, LottieParseError> {
    let limits = JsonLimits {
        max_depth: 64,
        max_bytes: LOTTIE_MAX_JSON_BYTES,
        max_members: 1_000_000,
    };
    let s = JsonScanner::from_bytes(bytes, limits)?;
    parse_root(s)
}

fn parse_root(mut s: JsonScanner<'_>) -> Result<LottieAsset, LottieParseError> {
    s.begin_object()?;
    let mut width = 0.0f32;
    let mut height = 0.0f32;
    let mut fps = LOTTIE_DEFAULT_FPS as f32;
    let mut in_frame = 0.0f32;
    let mut out_frame = 60.0f32;
    let mut has_w = false;
    let mut has_h = false;
    let mut root_layers: Vec<ParsedLayer> = Vec::new();
    let mut precomps: Vec<ParsedPrecomp> = Vec::new();
    let mut markers: Vec<ParsedMarker> = Vec::new();
    let mut top_slots: HashMap<String, ParsedProp> = HashMap::new();

    while let Some(key) = s.next_key()? {
        match &*key {
            "w" => {
                width = parse_f32_tolerant(&mut s)?;
                has_w = true;
            }
            "h" => {
                height = parse_f32_tolerant(&mut s)?;
                has_h = true;
            }
            "fr" => fps = parse_f32_tolerant(&mut s)?,
            "ip" => in_frame = parse_f32_tolerant(&mut s)?,
            "op" => out_frame = parse_f32_tolerant(&mut s)?,
            "layers" => root_layers = parse_layers_array(&mut s, in_frame, out_frame)?,
            "assets" => precomps = parse_assets_array(&mut s, in_frame, out_frame)?,
            "markers" => markers = parse_markers_array(&mut s)?,
            "slots" => top_slots = parse_slots_obj(&mut s)?,
            _ => s.skip_value()?,
        }
    }
    s.finish()?;

    if !has_w
        || !has_h
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return Err(LottieParseError::new(
            "Lottie JSON must specify positive finite composition width `w` and height `h`",
        ));
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err(LottieParseError::new(
            "Lottie JSON frame rate `fr` must be positive and finite",
        ));
    }
    if !in_frame.is_finite() || !out_frame.is_finite() || out_frame < in_frame {
        return Err(LottieParseError::new(
            "Lottie JSON requires finite `ip <= op`",
        ));
    }

    let mut comp_id_to_idx: HashMap<String, u32> = HashMap::new();
    for (i, pc) in precomps.iter().enumerate() {
        comp_id_to_idx.insert(pc.id.clone(), (i + 1) as u32);
    }

    let mut writer = FlatAssetWriter::new(width, height, fps, in_frame, out_frame);
    let total_comps = 1 + precomps.len();
    writer.comps.resize(total_comps, [0, 0]);

    for m in &markers {
        writer.add_marker(Key64::of(m.name.as_str()), m.time, m.duration);
    }

    let mut slot_ctx = SlotEmitCtx::new(&top_slots);
    emit_comp_layers(&mut writer, &mut slot_ctx, 0, &root_layers, &comp_id_to_idx)?;
    for (i, pc) in precomps.iter().enumerate() {
        emit_comp_layers(&mut writer, &mut slot_ctx, i + 1, &pc.layers, &comp_id_to_idx)?;
    }
    slot_ctx.emit_unused_slots(&mut writer);

    writer
        .finish()
        .ok_or_else(|| LottieParseError::new("compiled Lottie asset failed validation"))
}

fn emit_comp_layers(
    writer: &mut FlatAssetWriter,
    slots: &mut SlotEmitCtx<'_>,
    comp_slot: usize,
    layers: &[ParsedLayer],
    comp_map: &HashMap<String, u32>,
) -> Result<(), LottieParseError> {
    let first_layer = writer.layers.len();
    if first_layer + layers.len() > LOTTIE_MAX_LAYERS {
        return Err(LottieParseError::new(
            "Lottie asset exceeds maximum layer limit",
        ));
    }

    let mut ind_map: HashMap<i64, u32> = HashMap::with_capacity(layers.len());
    for (local_i, layer) in layers.iter().enumerate() {
        if let Some(ind) = layer.ind {
            ind_map.insert(ind, (first_layer + local_i) as u32);
        }
    }

    // Resolve matte targets up front so we can mark matte source layers cleanly.
    let mut matte_targets: Vec<(u32, u32)> = Vec::with_capacity(layers.len());
    let mut is_matte_src: Vec<bool> = layers.iter().map(|l| l.is_matte_source).collect();

    for (local_i, layer) in layers.iter().enumerate() {
        let self_idx = (first_layer + local_i) as u32;
        if layer.matte_mode >= 1 && layer.matte_mode <= LOTTIE_MATTE_LUMA_INVERTED {
            let resolved_matte = if let Some(tp) = layer.matte_parent_ind {
                ind_map.get(&tp).copied()
            } else if local_i > 0 {
                Some((first_layer + local_i - 1) as u32)
            } else {
                None
            };
            if let Some(m_idx) = resolved_matte
                && m_idx != self_idx
                && (m_idx as usize) >= first_layer
                && (m_idx as usize) < first_layer + layers.len()
            {
                matte_targets.push((layer.matte_mode, m_idx));
                is_matte_src[(m_idx as usize) - first_layer] = true;
                continue;
            }
        }
        matte_targets.push((LOTTIE_MATTE_NONE, LOTTIE_NONE_INDEX));
    }

    for (local_i, layer) in layers.iter().enumerate() {
        let parent_idx = layer
            .parent
            .and_then(|p| ind_map.get(&p).copied())
            .unwrap_or(LOTTIE_NONE_INDEX);
        let xform: TransformTracks = write_transform(writer, slots, &layer.ks);
        let sr = if layer.sr.is_finite() && layer.sr != 0.0 {
            layer.sr
        } else {
            1.0
        };
        let mut flags = if layer.hidden {
            LOTTIE_LAYER_FLAG_HIDDEN
        } else {
            0
        };
        if is_matte_src[local_i] {
            flags |= LOTTIE_LAYER_FLAG_MATTE_SOURCE;
        }
        let (matte_mode, matte_layer) = matte_targets[local_i];

        let (kind, aux0, aux1, solid_w, solid_h) = match layer.ty {
            0 => {
                if let Some(cid) = layer
                    .ref_id
                    .as_ref()
                    .and_then(|id| comp_map.get(id).copied())
                {
                    (LOTTIE_LAYER_PRECOMP, cid, 0, 0.0, 0.0)
                } else {
                    (LOTTIE_LAYER_NULL, 0, 0, 0.0, 0.0)
                }
            }
            1 => (
                LOTTIE_LAYER_SOLID,
                0,
                layer.solid_color.to_word(),
                layer.solid_w.max(0.0),
                layer.solid_h.max(0.0),
            ),
            4 => {
                let first_shape = writer.shapes.len() as u32;
                emit::emit_parsed_shapes(writer, slots, &layer.shapes);
                let shape_count = (writer.shapes.len() as u32) - first_shape;
                (LOTTIE_LAYER_SHAPE, first_shape, shape_count, 0.0, 0.0)
            }
            _ => (LOTTIE_LAYER_NULL, 0, 0, 0.0, 0.0),
        };

        writer.layers.push([
            kind,
            parent_idx,
            layer.ip.to_bits(),
            layer.op.to_bits(),
            layer.st.to_bits(),
            xform.anchor,
            xform.position,
            xform.scale,
            xform.rotation,
            xform.opacity,
            aux0,
            aux1,
            solid_w.to_bits(),
            solid_h.to_bits(),
            sr.to_bits(),
            flags,
            matte_mode,
            matte_layer,
        ]);
    }

    // Lower layer `masksProperties` into synthetic `MATTE_SOURCE` shape layers parented to each
    // masked layer when no explicit track matte is already set.
    for (local_i, layer) in layers.iter().enumerate() {
        if layer.masks.is_empty() {
            continue;
        }
        let owner_idx = first_layer + local_i;
        if writer.layers[owner_idx][16] != LOTTIE_MATTE_NONE {
            continue;
        }
        if writer.layers.len() >= LOTTIE_MAX_LAYERS {
            return Err(LottieParseError::new(
                "Lottie asset exceeds maximum layer limit",
            ));
        }
        let (mode, matte_idx) = emit_mask_matte_layer(
            writer,
            slots,
            owner_idx as u32,
            layer.ip,
            layer.op,
            &layer.masks,
        );
        if mode != LOTTIE_MATTE_NONE {
            writer.layers[owner_idx][16] = mode;
            writer.layers[owner_idx][17] = matte_idx;
        }
    }

    let total_comp_layers = (writer.layers.len() - first_layer) as u32;
    writer.comps[comp_slot] = [first_layer as u32, total_comp_layers];
    Ok(())
}

fn parse_markers_array(s: &mut JsonScanner<'_>) -> Result<Vec<ParsedMarker>, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Array {
        s.skip_value()?;
        return Ok(Vec::new());
    }
    s.begin_array()?;
    let mut out = Vec::new();
    while s.next_element()? {
        if s.peek_kind()? != JsonValueKind::Object {
            s.skip_value()?;
            continue;
        }
        s.begin_object()?;
        let mut name: Option<String> = None;
        let mut time = 0.0f32;
        let mut duration = 0.0f32;
        while let Some(key) = s.next_key()? {
            match &*key {
                "cm" => name = Some(s.parse_str()?.into_owned()),
                "tm" => time = parse_f32_tolerant(s)?,
                "dr" => duration = parse_f32_tolerant(s)?,
                _ => s.skip_value()?,
            }
        }
        if let Some(name) = name {
            out.push(ParsedMarker {
                name,
                time,
                duration: duration.max(0.0),
            });
        }
    }
    Ok(out)
}

fn parse_slots_obj(
    s: &mut JsonScanner<'_>,
) -> Result<HashMap<String, ParsedProp>, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Object {
        s.skip_value()?;
        return Ok(HashMap::new());
    }
    s.begin_object()?;
    let mut out = HashMap::new();
    while let Some(slot_id) = s.next_key()? {
        let sid = slot_id.into_owned();
        if s.peek_kind()? != JsonValueKind::Object {
            s.skip_value()?;
            continue;
        }
        s.begin_object()?;
        let mut prop: Option<ParsedProp> = None;
        while let Some(key) = s.next_key()? {
            match &*key {
                "p" => prop = Some(parse_num_prop(s, [0.0; 4])?),
                _ => s.skip_value()?,
            }
        }
        if let Some(p) = prop {
            out.insert(sid, p);
        }
    }
    Ok(out)
}

fn parse_assets_array(
    s: &mut JsonScanner<'_>,
    comp_ip: f32,
    comp_op: f32,
) -> Result<Vec<ParsedPrecomp>, LottieParseError> {
    s.begin_array()?;
    let mut out = Vec::new();
    while s.next_element()? {
        if s.peek_kind()? != JsonValueKind::Object {
            s.skip_value()?;
            continue;
        }
        s.begin_object()?;
        let mut id: Option<String> = None;
        let mut layers: Option<Vec<ParsedLayer>> = None;
        while let Some(key) = s.next_key()? {
            match &*key {
                "id" => id = Some(s.parse_str()?.into_owned()),
                "layers" => layers = Some(parse_layers_array(s, comp_ip, comp_op)?),
                _ => s.skip_value()?,
            }
        }
        if let (Some(id), Some(layers)) = (id, layers) {
            out.push(ParsedPrecomp { id, layers });
        }
    }
    Ok(out)
}

fn parse_layers_array(
    s: &mut JsonScanner<'_>,
    comp_ip: f32,
    comp_op: f32,
) -> Result<Vec<ParsedLayer>, LottieParseError> {
    s.begin_array()?;
    let mut out = Vec::new();
    while s.next_element()? {
        if s.peek_kind()? != JsonValueKind::Object {
            s.skip_value()?;
            continue;
        }
        out.push(parse_layer_obj(s, comp_ip, comp_op)?);
    }
    Ok(out)
}

fn parse_layer_obj(
    s: &mut JsonScanner<'_>,
    comp_ip: f32,
    comp_op: f32,
) -> Result<ParsedLayer, LottieParseError> {
    s.begin_object()?;
    let mut layer = ParsedLayer {
        ty: 3,
        ind: None,
        parent: None,
        ip: comp_ip,
        op: comp_op,
        st: 0.0,
        sr: 1.0,
        hidden: false,
        is_matte_source: false,
        matte_mode: LOTTIE_MATTE_NONE,
        matte_parent_ind: None,
        ks: ParsedTransform::default(),
        shapes: Vec::new(),
        masks: Vec::new(),
        ref_id: None,
        solid_color: Rgba::TRANSPARENT,
        solid_w: 0.0,
        solid_h: 0.0,
    };

    while let Some(key) = s.next_key()? {
        match &*key {
            "ty" => layer.ty = parse_i64_tolerant(s)?,
            "ind" => layer.ind = Some(parse_i64_tolerant(s)?),
            "parent" => layer.parent = Some(parse_i64_tolerant(s)?),
            "ip" => layer.ip = parse_f32_tolerant(s)?,
            "op" => layer.op = parse_f32_tolerant(s)?,
            "st" => layer.st = parse_f32_tolerant(s)?,
            "sr" => layer.sr = parse_f32_tolerant(s)?,
            "hd" => layer.hidden = parse_bool_tolerant(s)?,
            "td" => layer.is_matte_source = parse_i64_tolerant(s)? != 0,
            "tt" => {
                let raw = parse_i64_tolerant(s)?;
                layer.matte_mode = if (1..=4).contains(&raw) {
                    raw as u32
                } else {
                    LOTTIE_MATTE_NONE
                };
            }
            "tp" => layer.matte_parent_ind = Some(parse_i64_tolerant(s)?),
            "ks" => layer.ks = parse_transform_obj(s)?,
            "shapes" => layer.shapes = parse_shapes_array(s)?,
            "masksProperties" => layer.masks = parse_masks_array(s)?,
            "refId" => layer.ref_id = Some(s.parse_str()?.into_owned()),
            "sc" => {
                let hex = s.parse_str()?;
                layer.solid_color = parse_hex_color(&hex).unwrap_or(Rgba::BLACK);
            }
            "sw" => layer.solid_w = parse_f32_tolerant(s)?,
            "sh" => layer.solid_h = parse_f32_tolerant(s)?,
            _ => s.skip_value()?,
        }
    }
    Ok(layer)
}

pub(crate) fn parse_f32_tolerant(s: &mut JsonScanner<'_>) -> Result<f32, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => Ok(s.parse_f64()? as f32),
        JsonValueKind::Bool => Ok(if s.parse_bool()? { 1.0 } else { 0.0 }),
        JsonValueKind::Null => {
            s.parse_null()?;
            Ok(0.0)
        }
        _ => {
            s.skip_value()?;
            Ok(0.0)
        }
    }
}

pub(crate) fn parse_i64_tolerant(s: &mut JsonScanner<'_>) -> Result<i64, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Number => Ok(s.parse_f64()? as i64),
        JsonValueKind::Bool => Ok(i64::from(s.parse_bool()?)),
        _ => {
            s.skip_value()?;
            Ok(0)
        }
    }
}

pub(crate) fn parse_bool_tolerant(s: &mut JsonScanner<'_>) -> Result<bool, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Bool => Ok(s.parse_bool()?),
        JsonValueKind::Number => Ok(s.parse_f64()? != 0.0),
        _ => {
            s.skip_value()?;
            Ok(false)
        }
    }
}

pub(crate) fn parse_hex_color(raw: &str) -> Option<Rgba> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    let b = hex.as_bytes();
    let nibble = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let byte = |hi: u8, lo: u8| -> Option<u8> { Some((nibble(hi)? << 4) | nibble(lo)?) };
    match b.len() {
        3 => {
            let r = nibble(b[0])? * 17;
            let g = nibble(b[1])? * 17;
            let bl = nibble(b[2])? * 17;
            Some(Rgba::new(r, g, bl, 255))
        }
        6 => Some(Rgba::new(
            byte(b[0], b[1])?,
            byte(b[2], b[3])?,
            byte(b[4], b[5])?,
            255,
        )),
        8 => Some(Rgba::new(
            byte(b[0], b[1])?,
            byte(b[2], b[3])?,
            byte(b[4], b[5])?,
            byte(b[6], b[7])?,
        )),
        _ => None,
    }
}
