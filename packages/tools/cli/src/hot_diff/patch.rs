//! Direct binary `nativeview_store::RowPatch` word lowering of typed attribute values for Tier-1
//! `HotPatchMsg::TemplatePatch` messages, with zero CSS string emission.

use nativeview_store::{Length, NvTable, Prop, RowPatch, ScalarField, WordValue};
use nativeview_tables::tables::{
    AlignItems, AlignSelf, CursorKind, Display, FlexDirection, FlexWrap, FontStyle, Interaction,
    JustifyContent, Layout, Overflow, OverflowWrap, Position, TextAlign, Typography, Visual,
    WhiteSpace,
};

use super::attrs::{AttrKind, AttrSpec, KeywordEnum};
use super::eval::TypedAttrValue;
use super::value_lower::{
    eval_color, eval_font_weight, eval_length, eval_line_height, eval_px_scalar,
    eval_text_decoration, eval_unitless, eval_z_index,
};

/// Encodes one typed attribute value directly into `patch` (`nativeview_store::RowPatch`).
/// Returns `Err(reason)` when the edit requires a Tier-2 rebuild (theme token, string/resource
/// column, or out-of-domain scalar).
pub fn encode_attr_into_row_patch(
    patch: &mut RowPatch,
    spec: &AttrSpec,
    value: &TypedAttrValue,
) -> Result<(), String> {
    let name = spec.name;
    if let TypedAttrValue::ThemeToken(path) = value {
        return Err(format!(
            "theme token `{path}` needs the running app's theme (Tier-2)"
        ));
    }
    match name {
        // Box sizing & flex lengths
        "width" => set_length(patch, Layout::WIDTH, spec, value),
        "height" => set_length(patch, Layout::HEIGHT, spec, value),
        "min-width" => set_length(patch, Layout::MIN_WIDTH, spec, value),
        "min-height" => set_length(patch, Layout::MIN_HEIGHT, spec, value),
        "max-width" => set_length(patch, Layout::MAX_WIDTH, spec, value),
        "max-height" => set_length(patch, Layout::MAX_HEIGHT, spec, value),
        "flex-basis" => set_length(patch, Layout::FLEX_BASIS, spec, value),
        "top" => set_length(patch, Layout::INSET_TOP, spec, value),
        "right" => set_length(patch, Layout::INSET_RIGHT, spec, value),
        "bottom" => set_length(patch, Layout::INSET_BOTTOM, spec, value),
        "left" => set_length(patch, Layout::INSET_LEFT, spec, value),
        "row-gap" => set_length(patch, Layout::ROW_GAP, spec, value),
        "column-gap" => set_length(patch, Layout::COLUMN_GAP, spec, value),
        "gap" => {
            let l = eval_length(spec, value)?;
            patch.set(Layout::ROW_GAP, l).set(Layout::COLUMN_GAP, l);
            Ok(())
        }
        "padding" => {
            let l = eval_length(spec, value)?;
            patch
                .set(Layout::PADDING_TOP, l)
                .set(Layout::PADDING_RIGHT, l)
                .set(Layout::PADDING_BOTTOM, l)
                .set(Layout::PADDING_LEFT, l);
            Ok(())
        }
        "padding-horizontal" => {
            let l = eval_length(spec, value)?;
            patch.set(Layout::PADDING_LEFT, l).set(Layout::PADDING_RIGHT, l);
            Ok(())
        }
        "padding-vertical" => {
            let l = eval_length(spec, value)?;
            patch.set(Layout::PADDING_TOP, l).set(Layout::PADDING_BOTTOM, l);
            Ok(())
        }
        "padding-top" => set_length(patch, Layout::PADDING_TOP, spec, value),
        "padding-right" => set_length(patch, Layout::PADDING_RIGHT, spec, value),
        "padding-bottom" => set_length(patch, Layout::PADDING_BOTTOM, spec, value),
        "padding-left" => set_length(patch, Layout::PADDING_LEFT, spec, value),
        "margin" => {
            let l = eval_length(spec, value)?;
            patch
                .set(Layout::MARGIN_TOP, l)
                .set(Layout::MARGIN_RIGHT, l)
                .set(Layout::MARGIN_BOTTOM, l)
                .set(Layout::MARGIN_LEFT, l);
            Ok(())
        }
        "margin-horizontal" => {
            let l = eval_length(spec, value)?;
            patch.set(Layout::MARGIN_LEFT, l).set(Layout::MARGIN_RIGHT, l);
            Ok(())
        }
        "margin-vertical" => {
            let l = eval_length(spec, value)?;
            patch.set(Layout::MARGIN_TOP, l).set(Layout::MARGIN_BOTTOM, l);
            Ok(())
        }
        "margin-top" => set_length(patch, Layout::MARGIN_TOP, spec, value),
        "margin-right" => set_length(patch, Layout::MARGIN_RIGHT, spec, value),
        "margin-bottom" => set_length(patch, Layout::MARGIN_BOTTOM, spec, value),
        "margin-left" => set_length(patch, Layout::MARGIN_LEFT, spec, value),
        // Layout scalars
        "flex-shorthand" => {
            let grow = eval_unitless(spec, value)?;
            patch
                .set(Layout::FLEX_GROW, grow)
                .set(Layout::FLEX_SHRINK, 1.0)
                .set(Layout::FLEX_BASIS, Length::percent(0.0));
            Ok(())
        }
        "flex" | "flex-grow" => {
            patch.set(Layout::FLEX_GROW, eval_unitless(spec, value)?);
            Ok(())
        }
        "flex-shrink" => {
            patch.set(Layout::FLEX_SHRINK, eval_unitless(spec, value)?);
            Ok(())
        }
        "aspect-ratio" => {
            let v = eval_unitless(spec, value)?;
            patch.set(Layout::ASPECT_RATIO, (v > 0.0).then_some(v));
            Ok(())
        }
        // Layout keyword enums
        "display" => set_kw::<Layout, Display>(patch, Layout::DISPLAY, spec, value),
        "position" => set_kw::<Layout, Position>(patch, Layout::POSITION, spec, value),
        "flex-direction" => {
            set_kw::<Layout, FlexDirection>(patch, Layout::FLEX_DIRECTION, spec, value)
        }
        "flex-wrap" => set_kw::<Layout, FlexWrap>(patch, Layout::FLEX_WRAP, spec, value),
        "justify-content" => {
            set_kw::<Layout, JustifyContent>(patch, Layout::JUSTIFY_CONTENT, spec, value)
        }
        "align-items" => set_kw::<Layout, AlignItems>(patch, Layout::ALIGN_ITEMS, spec, value),
        "align-self" => set_kw::<Layout, AlignSelf>(patch, Layout::ALIGN_SELF, spec, value),
        // Visual
        "background" | "background-color" => {
            patch.set(Visual::BACKGROUND, eval_color(spec, value)?);
            Ok(())
        }
        "border-color" => {
            patch.set(Visual::BORDER_COLOR, eval_color(spec, value)?);
            Ok(())
        }
        "border-width" => {
            patch.set(Visual::BORDER_WIDTH, eval_px_scalar(spec, value)?);
            Ok(())
        }
        "border-radius" => {
            patch.set(Visual::BORDER_RADIUS, eval_px_scalar(spec, value)?);
            Ok(())
        }
        "opacity" => {
            patch.set(Visual::OPACITY, eval_unitless(spec, value)?);
            Ok(())
        }
        "z-index" => {
            patch.set(Visual::Z_INDEX, Some(eval_z_index(spec, value)?));
            Ok(())
        }
        "overflow" => {
            let disc = eval_keyword(spec, value)?;
            let o = Overflow::from_bits(u32::from(disc));
            patch.set(Visual::OVERFLOW_X, o).set(Visual::OVERFLOW_Y, o);
            Ok(())
        }
        "overflow-x" => set_kw::<Visual, Overflow>(patch, Visual::OVERFLOW_X, spec, value),
        "overflow-y" => set_kw::<Visual, Overflow>(patch, Visual::OVERFLOW_Y, spec, value),
        // Typography
        "color" => {
            patch.set(Typography::COLOR, eval_color(spec, value)?);
            Ok(())
        }
        "font-size" => {
            patch.set(Typography::FONT_SIZE, eval_px_scalar(spec, value)?);
            Ok(())
        }
        "font-weight" => {
            patch.set(Typography::FONT_WEIGHT, eval_font_weight(spec, value)?);
            Ok(())
        }
        "line-height" => {
            patch.set(Typography::LINE_HEIGHT, eval_line_height(spec, value)?);
            Ok(())
        }
        "line-height-px" => {
            patch.set(
                Typography::LINE_HEIGHT,
                Length::points(eval_px_scalar(spec, value)?),
            );
            Ok(())
        }
        "text-decoration" => {
            patch.set(
                Typography::TEXT_DECORATION,
                eval_text_decoration(spec, value)?,
            );
            Ok(())
        }
        "font-style" => set_kw::<Typography, FontStyle>(patch, Typography::FONT_STYLE, spec, value),
        "text-align" => set_kw::<Typography, TextAlign>(patch, Typography::TEXT_ALIGN, spec, value),
        "white-space" => {
            set_kw::<Typography, WhiteSpace>(patch, Typography::WHITE_SPACE, spec, value)
        }
        "overflow-wrap" => {
            set_kw::<Typography, OverflowWrap>(patch, Typography::OVERFLOW_WRAP, spec, value)
        }
        // Interaction
        "cursor" => set_kw::<Interaction, CursorKind>(patch, Interaction::CURSOR, spec, value),
        _ => Err(format!("`{name}` has no binary RowPatch column mapping")),
    }
}

fn set_length(
    patch: &mut RowPatch,
    prop: Prop<Layout, Length>,
    spec: &AttrSpec,
    value: &TypedAttrValue,
) -> Result<(), String> {
    patch.set(prop, eval_length(spec, value)?);
    Ok(())
}

fn set_kw<T: NvTable, E: WordValue + ScalarField>(
    patch: &mut RowPatch,
    prop: Prop<T, E>,
    spec: &AttrSpec,
    value: &TypedAttrValue,
) -> Result<(), String> {
    let disc = eval_keyword(spec, value)?;
    patch.set(prop, E::from_bits(u32::from(disc)));
    Ok(())
}

fn eval_keyword(spec: &AttrSpec, value: &TypedAttrValue) -> Result<u8, String> {
    match spec.kind {
        AttrKind::Keyword(kw) | AttrKind::KeywordStr(kw) => {
            eval_keyword_from(kw, spec.name, value)
        }
        _ => Err(format!("`{}` is not a keyword attribute", spec.name)),
    }
}

fn eval_keyword_from(kw: &KeywordEnum, name: &str, value: &TypedAttrValue) -> Result<u8, String> {
    match value {
        TypedAttrValue::Enum { ty, variant } if ty.as_deref().is_none_or(|t| kw.matches_ty(t)) => {
            kw.discriminant(variant)
                .ok_or_else(|| format!("`{name}` does not accept {value}"))
        }
        TypedAttrValue::String(s) => kw
            .parse_keyword_str(s)
            .ok_or_else(|| format!("`{name}` cannot parse keyword {s:?}")),
        _ => Err(format!("`{name}` cannot carry {value}")),
    }
}


