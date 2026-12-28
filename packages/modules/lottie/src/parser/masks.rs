//! Parsing and track-matte lowering for Lottie layer `masksProperties` (`mode: "a"|"s"`, `inv`,
//! `pt`, `o`). Lowering masks into synthetic `LOTTIE_LAYER_FLAG_MATTE_SOURCE` shape layers
//! parented to the masked layer reuses the existing `NVLT` v2 track-matte pipeline across every
//! host evaluator with zero extra opcodes.

use nativeview_codec::json::{JsonScanner, JsonValueKind};

use crate::builder::{LottieFillRule, TransformTracks};
use crate::parser::emit::emit_parsed_shapes;
use crate::parser::shapes::{parse_path_prop, ParsedPathKf, ParsedShape};
use crate::parser::tracks::{parse_num_prop, ParsedProp, ParsedTransform, SlotEmitCtx};
use crate::parser::{parse_bool_tolerant, LottieParseError, ParseBudget};
use crate::policy::{
    LOTTIE_LAYER_FLAG_MATTE_SOURCE, LOTTIE_LAYER_SHAPE, LOTTIE_MATTE_ALPHA,
    LOTTIE_MATTE_ALPHA_INVERTED, LOTTIE_MATTE_NONE,
};
use crate::builder::FlatAssetWriter;

#[derive(Debug, Clone)]
pub(crate) struct ParsedMask {
    pub inverted: bool,
    pub is_subtract: bool,
    pub path: Vec<ParsedPathKf>,
    pub opacity: ParsedProp,
}

impl ParsedMask {
    /// Returns the effective `NVLT` track matte mode (`Alpha` or `AlphaInverted`).
    #[inline]
    pub(crate) fn effective_matte_mode(&self) -> u32 {
        if self.is_subtract ^ self.inverted {
            LOTTIE_MATTE_ALPHA_INVERTED
        } else {
            LOTTIE_MATTE_ALPHA
        }
    }
}

pub(crate) fn parse_masks_array(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<Vec<ParsedMask>, LottieParseError> {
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
        budget.charge_shape_item()?;
        s.begin_object()?;
        let mut mode = String::from("a");
        let mut inverted = false;
        let mut path: Vec<ParsedPathKf> = Vec::new();
        let mut opacity = ParsedProp::static_scalar(100.0);
        while let Some(key) = s.next_key()? {
            match &*key {
                "mode" => mode = s.parse_str()?.into_owned(),
                "inv" => inverted = parse_bool_tolerant(s)?,
                "pt" => path = parse_path_prop(s, budget)?,
                "o" => opacity = parse_num_prop(s, [100.0, 0.0, 0.0, 0.0])?,
                _ => s.skip_value()?,
            }
        }
        if mode == "n" || path.is_empty() {
            continue;
        }
        // Each active mask lowers to GroupStart + Path + Fill + GroupEnd (4 shape records).
        budget.charge_shapes(4)?;
        out.push(ParsedMask {
            inverted,
            is_subtract: mode == "s",
            path,
            opacity,
        });
    }
    Ok(out)
}

/// Emits one synthetic hidden `LOTTIE_LAYER_FLAG_MATTE_SOURCE` shape layer parented to
/// `owner_layer_idx` holding all `masks` matching `matte_mode`, and returns its flat layer index.
pub(crate) fn emit_mask_matte_layer(
    writer: &mut FlatAssetWriter,
    slots: &mut SlotEmitCtx<'_>,
    owner_layer_idx: u32,
    ip: f32,
    op: f32,
    masks: &[ParsedMask],
) -> (u32, u32) {
    if writer.is_overflowed() {
        return (LOTTIE_MATTE_NONE, crate::policy::LOTTIE_NONE_INDEX);
    }
    let Some(first) = masks.first() else {
        return (LOTTIE_MATTE_NONE, crate::policy::LOTTIE_NONE_INDEX);
    };
    let matte_mode = first.effective_matte_mode();
    let mut shapes = Vec::with_capacity(masks.len());
    for mask in masks {
        if mask.effective_matte_mode() != matte_mode {
            continue;
        }
        shapes.push(ParsedShape::Group {
            items: vec![
                ParsedShape::Path {
                    keyframes: mask.path.clone(),
                    hidden: false,
                },
                ParsedShape::Fill {
                    color: ParsedProp::static_rgb(1.0, 1.0, 1.0),
                    opacity: mask.opacity.clone(),
                    rule: LottieFillRule::NonZero,
                    hidden: false,
                },
            ],
            transform: ParsedTransform::default(),
            hidden: false,
        });
    }
    let first_shape = writer.shapes.len() as u32;
    emit_parsed_shapes(writer, slots, &shapes);
    if writer.is_overflowed() {
        return (LOTTIE_MATTE_NONE, crate::policy::LOTTIE_NONE_INDEX);
    }
    let shape_count = (writer.shapes.len() as u32) - first_shape;
    let xform = TransformTracks::default();
    let Some(layer_idx) = writer.push_layer([
        LOTTIE_LAYER_SHAPE,
        owner_layer_idx,
        ip.to_bits(),
        op.to_bits(),
        0.0f32.to_bits(),
        xform.anchor,
        xform.position,
        xform.scale,
        xform.rotation,
        xform.opacity,
        first_shape,
        shape_count,
        0,
        0,
        1.0f32.to_bits(),
        LOTTIE_LAYER_FLAG_MATTE_SOURCE,
        LOTTIE_MATTE_NONE,
        crate::policy::LOTTIE_NONE_INDEX,
    ]) else {
        return (LOTTIE_MATTE_NONE, crate::policy::LOTTIE_NONE_INDEX);
    };
    (matte_mode, layer_idx)
}
