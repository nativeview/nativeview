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
mod split_position;
mod tracks;

use std::collections::HashMap;
use std::fmt;

use nativeview_abi::Key64;
use nativeview_codec::json::{JsonError, JsonLimits, JsonScanner, JsonValueKind};
use nativeview_store::Rgba;

use crate::builder::FlatAssetWriter;
use crate::format::{LottieAsset, MAX_LOTTIE_WORDS};
use crate::policy::{
    LOTTIE_DEFAULT_FPS, LOTTIE_MATTE_NONE, LOTTIE_MAX_GRADIENTS, LOTTIE_MAX_JSON_BYTES,
    LOTTIE_MAX_LAYERS, LOTTIE_MAX_SHAPES,
};

use self::emit::emit_comp_layers;
use self::masks::{parse_masks_array, ParsedMask};
use self::shapes::{parse_shapes_array, ParsedShape};
use self::tracks::{
    parse_num_prop, parse_transform_obj, ParsedProp, ParsedTransform, SlotEmitCtx,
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

/// Incremental parser-side memory/record budget enforced before flat emission so crafted JSON
/// cannot allocate hundreds of megabytes of intermediate ASTs.
#[derive(Default)]
pub(crate) struct ParseBudget {
    layers: usize,
    shapes: usize,
    transforms: usize,
    shape_items: usize,
    gradients: usize,
    keyframe_words: usize,
    path_words: usize,
}

impl ParseBudget {
    const MAX_AST_WORDS: usize = MAX_LOTTIE_WORDS * 2;

    pub(crate) fn charge_layer(&mut self) -> Result<(), LottieParseError> {
        if self.layers >= LOTTIE_MAX_LAYERS {
            return Err(LottieParseError::new("Lottie asset exceeds maximum layer limit"));
        }
        self.layers += 1;
        Ok(())
    }

    pub(crate) fn charge_shapes(&mut self, count: usize) -> Result<(), LottieParseError> {
        self.shapes = self.shapes.saturating_add(count);
        if self.shapes > LOTTIE_MAX_SHAPES {
            return Err(LottieParseError::new("Lottie asset exceeds maximum shape limit"));
        }
        Ok(())
    }

    pub(crate) fn charge_transform(&mut self) -> Result<(), LottieParseError> {
        self.transforms = self.transforms.saturating_add(1);
        if self.transforms > LOTTIE_MAX_SHAPES {
            return Err(LottieParseError::new("Lottie asset exceeds maximum transform limit"));
        }
        Ok(())
    }

    pub(crate) fn charge_shape_item(&mut self) -> Result<(), LottieParseError> {
        self.shape_items = self.shape_items.saturating_add(1);
        if self.shape_items > LOTTIE_MAX_SHAPES * 2 {
            return Err(LottieParseError::new("Lottie asset exceeds maximum shape item limit"));
        }
        Ok(())
    }

    pub(crate) fn charge_gradient(&mut self) -> Result<(), LottieParseError> {
        self.gradients = self.gradients.saturating_add(1);
        if self.gradients > LOTTIE_MAX_GRADIENTS {
            return Err(LottieParseError::new("Lottie asset exceeds maximum gradient limit"));
        }
        Ok(())
    }

    pub(crate) fn charge_keyframe_words(&mut self, words: usize) -> Result<(), LottieParseError> {
        self.keyframe_words = self.keyframe_words.saturating_add(words);
        if self.keyframe_words > Self::MAX_AST_WORDS {
            return Err(LottieParseError::new("Lottie asset exceeds maximum keyframe budget"));
        }
        Ok(())
    }

    pub(crate) fn charge_path_words(&mut self, words: usize) -> Result<(), LottieParseError> {
        self.path_words = self.path_words.saturating_add(words);
        if self.path_words > Self::MAX_AST_WORDS {
            return Err(LottieParseError::new("Lottie asset exceeds maximum path budget"));
        }
        Ok(())
    }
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
    let mut budget = ParseBudget::default();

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
            "layers" => root_layers = parse_layers_array(&mut s, in_frame, out_frame, &mut budget)?,
            "assets" => precomps = parse_assets_array(&mut s, in_frame, out_frame, &mut budget)?,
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
    if !writer.alloc_comps(total_comps) {
        return Err(LottieParseError::new(
            "Lottie asset exceeds maximum word limit",
        ));
    }

    for m in &markers {
        writer.add_marker(Key64::of(m.name.as_str()), m.time, m.duration);
    }

    let mut slot_ctx = SlotEmitCtx::new(&top_slots);
    emit_comp_layers(&mut writer, &mut slot_ctx, 0, &root_layers, &comp_id_to_idx)?;
    for (i, pc) in precomps.iter().enumerate() {
        emit_comp_layers(&mut writer, &mut slot_ctx, i + 1, &pc.layers, &comp_id_to_idx)?;
    }
    slot_ctx.emit_unused_slots(&mut writer);
    if writer.is_overflowed() {
        return Err(LottieParseError::new(
            "Lottie asset exceeds maximum word limit",
        ));
    }

    writer
        .finish()
        .ok_or_else(|| LottieParseError::new("compiled Lottie asset failed validation"))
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
    budget: &mut ParseBudget,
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
                "layers" => layers = Some(parse_layers_array(s, comp_ip, comp_op, budget)?),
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
    budget: &mut ParseBudget,
) -> Result<Vec<ParsedLayer>, LottieParseError> {
    s.begin_array()?;
    let mut out = Vec::new();
    while s.next_element()? {
        if s.peek_kind()? != JsonValueKind::Object {
            s.skip_value()?;
            continue;
        }
        budget.charge_layer()?;
        out.push(parse_layer_obj(s, comp_ip, comp_op, budget)?);
    }
    Ok(out)
}

fn parse_layer_obj(
    s: &mut JsonScanner<'_>,
    comp_ip: f32,
    comp_op: f32,
    budget: &mut ParseBudget,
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
            "shapes" => layer.shapes = parse_shapes_array(s, budget)?,
            "masksProperties" => layer.masks = parse_masks_array(s, budget)?,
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
