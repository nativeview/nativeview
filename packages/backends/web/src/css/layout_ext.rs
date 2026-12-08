//! Zero-serialization CSS emission, structural hashing, and DOM `dir` synchronization for
//! [`LayoutExt`] (CSS Grid, `flex-basis`, `aspect-ratio`, `position` + insets, RTL logical
//! spacing) and [`Transform2D`] in [`crate::WebBackend`].

use crate::css::{Keyword, WriteCss};
use nativeview_abi::Dimension;
use nativeview_store::Length;
use nativeview_tables::layout_ext::{LayoutExt, PositionMode};
use nativeview_tables::tables::{Direction, Display};
use nativeview_tables::transform::Transform2D;

use crate::css::{canonical_f32, write_compact_dim, write_compact_length, write_compact_num};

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

#[inline]
fn pad_points(len: Length) -> Option<f32> {
    if len.is_auto() {
        Some(0.0)
    } else if len.is_points() {
        Some(canonical_f32(len.value()).max(0.0))
    } else if canonical_f32(len.value()) == 0.0 {
        Some(0.0)
    } else {
        None
    }
}

#[inline]
fn write_pad_len(len: Length, out: &mut String) {
    if len.is_points() {
        crate::css::write_px(canonical_f32(len.value()).max(0.0), out);
    } else {
        write_compact_length(len, out);
    }
}

fn emit_single_pad(prop: &str, len: Length, ex: f32, emit_zero: bool, out: &mut String) {
    if let Some(px) = pad_points(len) {
        let total = (px + ex).max(0.0);
        if total != 0.0 || emit_zero {
            out.push_str(prop);
            crate::css::write_px(total, out);
            out.push(';');
        }
        return;
    }
    out.push_str(prop);
    if ex > 0.0 {
        out.push_str("calc(");
        write_pad_len(len, out);
        out.push_str(" + ");
        crate::css::write_px(ex, out);
        out.push_str(");");
    } else {
        write_pad_len(len, out);
        out.push(';');
    }
}

fn emit_dir_calc_pad(
    prop: &str,
    ltr: Length,
    rtl: Length,
    ex: f32,
    emit_zero: bool,
    out: &mut String,
) {
    if ltr == rtl {
        emit_single_pad(prop, ltr, ex, emit_zero, out);
        return;
    }
    if let (Some(ltr_px), Some(rtl_px)) = (pad_points(ltr), pad_points(rtl)) {
        let ltr_v = (ltr_px + ex).max(0.0);
        let rtl_v = (rtl_px + ex).max(0.0);
        let delta = rtl_v - ltr_v;
        if delta == 0.0 {
            if ltr_v != 0.0 || emit_zero {
                out.push_str(prop);
                crate::css::write_px(ltr_v, out);
                out.push(';');
            }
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
        return;
    }
    let has_ltr = pad_points(ltr) != Some(0.0);
    let has_rtl = pad_points(rtl) != Some(0.0);
    let has_ex = ex > 0.0;
    if !has_ltr && !has_rtl && !has_ex {
        if emit_zero {
            out.push_str(prop);
            out.push_str("0;");
        }
        return;
    }
    out.push_str(prop);
    out.push_str("calc(");
    let mut need_plus = false;
    if has_ltr {
        write_pad_len(ltr, out);
        out.push_str(" * (1 - var(--nv-rtl,0))");
        need_plus = true;
    }
    if has_rtl {
        if need_plus {
            out.push_str(" + ");
        }
        write_pad_len(rtl, out);
        out.push_str(" * var(--nv-rtl,0)");
        need_plus = true;
    }
    if has_ex {
        if need_plus {
            out.push_str(" + ");
        }
        crate::css::write_px(ex, out);
    }
    out.push_str(");");
}

/// Emits physical CSS `padding-left` / `padding-right` combining logical inline padding
/// (`pad_left` = start, `pad_right` = end when `logical`) with additive physical
/// `PaddingInsets` (`extra_left`, `extra_right`), honoring inherited RTL via `--nv-rtl` and
/// preserving non-point [`Length`] units (such as `%` and `cq*`) via CSS `calc()`.
pub fn write_directional_padding_css(
    dir: Direction,
    logical: bool,
    pad_left: Length,
    pad_right: Length,
    extra_left: f32,
    extra_right: f32,
    out: &mut String,
) {
    write_directional_padding_css_opts(
        dir,
        logical,
        pad_left,
        pad_right,
        extra_left,
        extra_right,
        true,
        true,
        false,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn write_directional_padding_css_opts(
    dir: Direction,
    logical: bool,
    pad_left: Length,
    pad_right: Length,
    extra_left: f32,
    extra_right: f32,
    emit_left: bool,
    emit_right: bool,
    emit_zero: bool,
    out: &mut String,
) {
    let ex_l = if extra_left.is_finite() { extra_left.max(0.0) } else { 0.0 };
    let ex_r = if extra_right.is_finite() { extra_right.max(0.0) } else { 0.0 };
    if !logical {
        if emit_left {
            emit_single_pad("padding-left:", pad_left, ex_l, emit_zero, out);
        }
        if emit_right {
            emit_single_pad("padding-right:", pad_right, ex_r, emit_zero, out);
        }
        return;
    }
    match dir {
        Direction::Ltr => {
            if emit_left {
                emit_single_pad("padding-left:", pad_left, ex_l, emit_zero, out);
            }
            if emit_right {
                emit_single_pad("padding-right:", pad_right, ex_r, emit_zero, out);
            }
        }
        Direction::Rtl => {
            if emit_left {
                emit_single_pad("padding-left:", pad_right, ex_l, emit_zero, out);
            }
            if emit_right {
                emit_single_pad("padding-right:", pad_left, ex_r, emit_zero, out);
            }
        }
        Direction::Inherit => {
            if emit_left {
                emit_dir_calc_pad("padding-left:", pad_left, pad_right, ex_l, emit_zero, out);
            }
            if emit_right {
                emit_dir_calc_pad("padding-right:", pad_right, pad_left, ex_r, emit_zero, out);
            }
        }
    }
}



