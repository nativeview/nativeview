//! Zero-serialization CSS emission, structural hashing, and DOM `dir` synchronization for
//! [`LayoutExt`] (CSS Grid, `flex-basis`, `aspect-ratio`, `position` + insets, RTL logical
//! spacing) and [`Transform2D`] in [`crate::WebBackend`].

use crate::css::{Keyword, WriteCss};
use nativeview_abi::Dimension;
use nativeview_tables::layout_ext::{LayoutExt, PositionMode};
use nativeview_tables::tables::{Direction, Display};
use nativeview_tables::transform::Transform2D;

use crate::css::{canonical_f32, write_compact_dim, write_compact_num};

/// Emits compact native CSS declarations for [`LayoutExt`] into `out`.
pub fn write_compact_layout_ext_into(ext: Option<&LayoutExt>, out: &mut String) {
    let Some(ext) = ext else {
        return;
    };
    if ext.display != Display::Flex {
        out.push_str("display:");
        out.push_str(ext.display.keyword());
        out.push(';');
    }
    if ext.flex_basis != Dimension::Auto {
        out.push_str("flex-basis:");
        write_compact_dim(ext.flex_basis, out);
        out.push(';');
    }
    if let Some(ratio) = ext.aspect_ratio
        && ratio.is_finite()
        && ratio > 0.0
    {
        out.push_str("aspect-ratio:");
        write_compact_num(ratio, out);
        out.push(';');
    }
    if ext.position != PositionMode::Static || !ext.insets.is_auto() {
        out.push_str("position:");
        out.push_str(ext.position.keyword());
        out.push(';');
    }
    for (prop, dim) in [
        ("top:", ext.insets.top),
        ("right:", ext.insets.right),
        ("bottom:", ext.insets.bottom),
        ("left:", ext.insets.left),
    ] {
        if dim != Dimension::Auto {
            out.push_str(prop);
            write_compact_dim(dim, out);
            out.push(';');
        }
    }
    if let Some(ref grid) = ext.grid {
        if !grid.template_columns.is_empty() {
            out.push_str("grid-template-columns:");
            crate::css::write_grid_tracks(grid.template_columns.iter().copied(), out);
            out.push(';');
        }
        if !grid.template_rows.is_empty() {
            out.push_str("grid-template-rows:");
            crate::css::write_grid_tracks(grid.template_rows.iter().copied(), out);
            out.push(';');
        }
        if let Some(cg) = grid.column_gap {
            out.push_str("column-gap:");
            crate::css::write_px(canonical_f32(cg).max(0.0), out);
            out.push(';');
        }
        if let Some(rg) = grid.row_gap {
            out.push_str("row-gap:");
            crate::css::write_px(canonical_f32(rg).max(0.0), out);
            out.push(';');
        }
    }
    if !ext.grid_item.column.is_auto() {
        out.push_str("grid-column:");
        ext.grid_item.column.write_css(out);
        out.push(';');
    }
    if !ext.grid_item.row.is_auto() {
        out.push_str("grid-row:");
        ext.grid_item.row.write_css(out);
        out.push(';');
    }
    if let Some(v) = ext.padding_inline.start {
        out.push_str("padding-inline-start:");
        crate::css::write_px(canonical_f32(v).max(0.0), out);
        out.push(';');
    }
    if let Some(v) = ext.padding_inline.end {
        out.push_str("padding-inline-end:");
        crate::css::write_px(canonical_f32(v).max(0.0), out);
        out.push(';');
    }
    if let Some(v) = ext.margin_inline.start {
        out.push_str("margin-inline-start:");
        crate::css::write_px(canonical_f32(v), out);
        out.push(';');
    }
    if let Some(v) = ext.margin_inline.end {
        out.push_str("margin-inline-end:");
        crate::css::write_px(canonical_f32(v), out);
        out.push(';');
    }
}

/// Emits compact native CSS `transform:` (and optional `transform-origin:`) declarations into `out`.
pub fn write_compact_transform_into(tf: Option<Transform2D>, out: &mut String) {
    if let Some(tf) = tf {
        crate::css::write_transform_decls(&tf, false, out);
    }
}

/// Emits physical CSS `padding-left` / `padding-right` combining logical inline padding
/// (`pad_left` = start, `pad_right` = end when `logical`) with additive physical
/// `PaddingInsets` (`extra_left`, `extra_right`), honoring inherited RTL via `--nv-rtl`.
pub(crate) fn write_directional_padding_css(
    dir: Direction,
    logical: bool,
    pad_left: f32,
    pad_right: f32,
    extra_left: f32,
    extra_right: f32,
    out: &mut String,
) {
    let emit_px = |prop: &str, v: f32, out: &mut String| {
        if v != 0.0 {
            out.push_str(prop);
            crate::css::write_px(v, out);
            out.push(';');
        }
    };
    if !logical {
        emit_px("padding-left:", (pad_left + extra_left).max(0.0), out);
        emit_px("padding-right:", (pad_right + extra_right).max(0.0), out);
        return;
    }
    match dir {
        Direction::Ltr => {
            emit_px("padding-left:", (pad_left + extra_left).max(0.0), out);
            emit_px("padding-right:", (pad_right + extra_right).max(0.0), out);
        }
        Direction::Rtl => {
            emit_px("padding-left:", (pad_right + extra_left).max(0.0), out);
            emit_px("padding-right:", (pad_left + extra_right).max(0.0), out);
        }
        Direction::Inherit => {
            let emit_calc = |prop: &str, ltr_v: f32, rtl_v: f32, out: &mut String| {
                let delta = rtl_v - ltr_v;
                if delta == 0.0 {
                    emit_px(prop, ltr_v, out);
                    return;
                }
                out.push_str(prop);
                out.push_str("calc(");
                if ltr_v == 0.0 {
                    crate::css::write_px(delta, out);
                } else {
                    crate::css::write_px(ltr_v, out);
                    if delta > 0.0 {
                        out.push_str(" + ");
                        crate::css::write_px(delta, out);
                    } else {
                        out.push_str(" - ");
                        crate::css::write_px(-delta, out);
                    }
                }
                out.push_str(" * var(--nv-rtl,0));");
            };
            let ltr_l = (pad_left + extra_left).max(0.0);
            let rtl_l = (pad_right + extra_left).max(0.0);
            let ltr_r = (pad_right + extra_right).max(0.0);
            let rtl_r = (pad_left + extra_right).max(0.0);
            emit_calc("padding-left:", ltr_l, rtl_l, out);
            emit_calc("padding-right:", ltr_r, rtl_r, out);
        }
    }
}



