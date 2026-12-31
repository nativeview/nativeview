//! Layout-table CSS declaration emission for [`RowPatchView`].

use nativeview_abi::num::write_i64;
use nativeview_abi::EdgeInsets;
use nativeview_store::{prop_written, Length, Word};
use nativeview_tables::tables::{
    AlignItems, AlignSelf, Direction, FlexDirection, FlexWrap, JustifyContent, Layout,
    ScrollSnapAlign, ScrollSnapStop,
};

use crate::css::layout_ext::{
    snap_non_neg_px, write_composed_pad_len, COMPOSED_HPAD_LEFT_DECL, COMPOSED_HPAD_RIGHT_DECL,
};
use crate::css::{
    canonical_f32, write_calc_px, write_compact_edges, write_compact_length_with_calc,
    write_compact_num, write_px, CalcTables, Keyword,
};

fn write_override_edges(prop: &str, e: EdgeInsets, out: &mut String) {
    let t = canonical_f32(e.top);
    let r = canonical_f32(e.right);
    let b = canonical_f32(e.bottom);
    let l = canonical_f32(e.left);
    if t == 0.0 && r == 0.0 && b == 0.0 && l == 0.0 {
        out.push_str(prop);
        out.push_str(":0;");
    } else {
        out.push_str(prop);
        out.push(':');
        write_compact_edges(e, out);
        out.push(';');
    }
}

#[inline]
fn emit_patch_edge(
    name: &str,
    len: Length,
    clamp_non_neg: bool,
    calc_table: CalcTables<'_>,
    out: &mut String,
) {
    out.push_str(name);
    if len.is_points() {
        let v = canonical_f32(len.value());
        write_px(if clamp_non_neg { v.max(0.0) } else { v }, out);
    } else if clamp_non_neg
        && !len.is_auto()
        && !len.is_calc()
        && !len.is_intrinsic_keyword()
        && canonical_f32(len.value()) <= 0.0
    {
        out.push('0');
    } else {
        write_compact_length_with_calc(len, calc_table, out);
    }
    out.push(';');
}

fn emit_patch_padding(
    lw: &[Word],
    lm: &[u32],
    composed_hpad: bool,
    calc_table: CalcTables<'_>,
    out: &mut String,
) {
    let (has_pt, has_pr, has_pb, has_pl) = (
        prop_written(lm, Layout::PADDING_TOP),
        prop_written(lm, Layout::PADDING_RIGHT),
        prop_written(lm, Layout::PADDING_BOTTOM),
        prop_written(lm, Layout::PADDING_LEFT),
    );
    let has_ex_l = prop_written(lm, Layout::PADDING_PHYS_LEFT);
    let has_ex_r = prop_written(lm, Layout::PADDING_PHYS_RIGHT);
    let has_logical = prop_written(lm, Layout::PADDING_INLINE_LOGICAL);
    let pad_logical = has_logical && Layout::PADDING_INLINE_LOGICAL.get(lw);
    let (pt, pr, pb, pl) = (
        Layout::PADDING_TOP.get(lw),
        Layout::PADDING_RIGHT.get(lw),
        Layout::PADDING_BOTTOM.get(lw),
        Layout::PADDING_LEFT.get(lw),
    );

    if composed_hpad || has_ex_l || has_ex_r {
        if has_pt {
            emit_patch_edge("padding-top:", pt, true, calc_table, out);
        }
        if has_pb {
            emit_patch_edge("padding-bottom:", pb, true, calc_table, out);
        }
        if has_pl {
            out.push_str("--nv-pl:");
            write_composed_pad_len(pl, calc_table, out);
            out.push(';');
        }
        if has_pr {
            out.push_str("--nv-pr:");
            write_composed_pad_len(pr, calc_table, out);
            out.push(';');
        }
        if has_logical {
            out.push_str(if pad_logical { "--nv-pil:1;" } else { "--nv-pil:0;" });
        }
        if has_ex_l {
            out.push_str("--nv-pxl:");
            write_calc_px(snap_non_neg_px(Layout::PADDING_PHYS_LEFT.get(lw)), out);
            out.push(';');
        }
        if has_ex_r {
            out.push_str("--nv-pxr:");
            write_calc_px(snap_non_neg_px(Layout::PADDING_PHYS_RIGHT.get(lw)), out);
            out.push(';');
        }
        if !composed_hpad {
            if has_logical || has_pl || has_ex_l {
                out.push_str(COMPOSED_HPAD_LEFT_DECL);
            }
            if has_logical || has_pr || has_ex_r {
                out.push_str(COMPOSED_HPAD_RIGHT_DECL);
            }
        }
        return;
    }

    if !pad_logical
        && has_pt
        && has_pr
        && has_pb
        && has_pl
        && pt.is_points()
        && pr.is_points()
        && pb.is_points()
        && pl.is_points()
    {
        write_override_edges(
            "padding",
            EdgeInsets {
                top: canonical_f32(pt.value()).max(0.0),
                right: canonical_f32(pr.value()).max(0.0),
                bottom: canonical_f32(pb.value()).max(0.0),
                left: canonical_f32(pl.value()).max(0.0),
            },
            out,
        );
    } else {
        for (name, written, len) in [
            ("padding-top:", has_pt, pt),
            (if pad_logical { "padding-inline-end:" } else { "padding-right:" }, has_pr, pr),
            ("padding-bottom:", has_pb, pb),
            (if pad_logical { "padding-inline-start:" } else { "padding-left:" }, has_pl, pl),
        ] {
            if written {
                emit_patch_edge(name, len, true, calc_table, out);
            }
        }
    }
}

fn emit_patch_margin(
    lw: &[Word],
    lm: &[u32],
    calc_table: CalcTables<'_>,
    out: &mut String,
) {
    let has_mt = prop_written(lm, Layout::MARGIN_TOP);
    let has_mr = prop_written(lm, Layout::MARGIN_RIGHT);
    let has_mb = prop_written(lm, Layout::MARGIN_BOTTOM);
    let has_ml = prop_written(lm, Layout::MARGIN_LEFT);
    let mar_logical =
        prop_written(lm, Layout::MARGIN_INLINE_LOGICAL) && Layout::MARGIN_INLINE_LOGICAL.get(lw);
    let (mt, mr, mb, ml) = (
        Layout::MARGIN_TOP.get(lw),
        Layout::MARGIN_RIGHT.get(lw),
        Layout::MARGIN_BOTTOM.get(lw),
        Layout::MARGIN_LEFT.get(lw),
    );
    if !mar_logical
        && has_mt
        && has_mr
        && has_mb
        && has_ml
        && mt.is_points()
        && mr.is_points()
        && mb.is_points()
        && ml.is_points()
    {
        write_override_edges(
            "margin",
            EdgeInsets {
                top: mt.value(),
                right: mr.value(),
                bottom: mb.value(),
                left: ml.value(),
            },
            out,
        );
    } else {
        for (name, written, len) in [
            ("margin-top:", has_mt, mt),
            (if mar_logical { "margin-inline-end:" } else { "margin-right:" }, has_mr, mr),
            ("margin-bottom:", has_mb, mb),
            (if mar_logical { "margin-inline-start:" } else { "margin-left:" }, has_ml, ml),
        ] {
            if written {
                emit_patch_edge(name, len, false, calc_table, out);
            }
        }
    }
}

pub(super) fn emit_layout_decls(
    lw: &[Word],
    lm: &[u32],
    composed_hpad: bool,
    calc_table: CalcTables<'_>,
    out: &mut String,
) {
    if prop_written(lm, Layout::FLEX_DIRECTION) {
        out.push_str("flex-direction:");
        out.push_str(match Layout::FLEX_DIRECTION.get(lw) {
            FlexDirection::Column => "column",
            FlexDirection::Row => "row",
            FlexDirection::ColumnReverse => "column-reverse",
            FlexDirection::RowReverse => "row-reverse",
        });
        out.push(';');
    }
    if prop_written(lm, Layout::JUSTIFY_CONTENT) {
        out.push_str("justify-content:");
        out.push_str(match Layout::JUSTIFY_CONTENT.get(lw) {
            JustifyContent::FlexStart => "flex-start",
            JustifyContent::Center => "center",
            JustifyContent::FlexEnd => "flex-end",
            JustifyContent::SpaceBetween => "space-between",
            JustifyContent::SpaceAround => "space-around",
            JustifyContent::SpaceEvenly => "space-evenly",
        });
        out.push(';');
    }
    if prop_written(lm, Layout::ALIGN_ITEMS) {
        out.push_str("align-items:");
        out.push_str(match Layout::ALIGN_ITEMS.get(lw) {
            AlignItems::Stretch => "stretch",
            AlignItems::FlexStart => "flex-start",
            AlignItems::Center => "center",
            AlignItems::FlexEnd => "flex-end",
            AlignItems::Baseline => "baseline",
        });
        out.push(';');
    }
    if prop_written(lm, Layout::ALIGN_SELF) {
        out.push_str("align-self:");
        out.push_str(match Layout::ALIGN_SELF.get(lw) {
            AlignSelf::Auto => "auto",
            AlignSelf::Stretch => "stretch",
            AlignSelf::FlexStart => "flex-start",
            AlignSelf::Center => "center",
            AlignSelf::FlexEnd => "flex-end",
            AlignSelf::Baseline => "baseline",
        });
        out.push(';');
    }
    if prop_written(lm, Layout::FLEX_GROW) {
        out.push_str("flex-grow:");
        write_compact_num(canonical_f32(Layout::FLEX_GROW.get(lw)).max(0.0), out);
        out.push(';');
    }
    if prop_written(lm, Layout::FLEX_SHRINK) {
        out.push_str("flex-shrink:");
        write_compact_num(canonical_f32(Layout::FLEX_SHRINK.get(lw)).max(0.0), out);
        out.push(';');
    }
    let has_rg = prop_written(lm, Layout::ROW_GAP);
    let has_cg = prop_written(lm, Layout::COLUMN_GAP);
    if has_rg && has_cg && Layout::ROW_GAP.get(lw) == Layout::COLUMN_GAP.get(lw) {
        out.push_str("gap:");
        write_compact_length_with_calc(Layout::ROW_GAP.get(lw), calc_table, out);
        out.push(';');
    } else {
        if has_cg {
            out.push_str("column-gap:");
            write_compact_length_with_calc(Layout::COLUMN_GAP.get(lw), calc_table, out);
            out.push(';');
        }
        if has_rg {
            out.push_str("row-gap:");
            write_compact_length_with_calc(Layout::ROW_GAP.get(lw), calc_table, out);
            out.push(';');
        }
    }
    for (prop_name, prop, auto_is_none) in [
        ("width:", Layout::WIDTH, false),
        ("height:", Layout::HEIGHT, false),
        ("min-width:", Layout::MIN_WIDTH, false),
        ("max-width:", Layout::MAX_WIDTH, true),
        ("min-height:", Layout::MIN_HEIGHT, false),
        ("max-height:", Layout::MAX_HEIGHT, true),
    ] {
        if prop_written(lm, prop) {
            out.push_str(prop_name);
            let len = prop.get(lw);
            if auto_is_none && len.is_auto() {
                out.push_str("none");
            } else {
                write_compact_length_with_calc(len, calc_table, out);
            }
            out.push(';');
        }
    }
    emit_patch_padding(lw, lm, composed_hpad, calc_table, out);
    emit_patch_margin(lw, lm, calc_table, out);
    if prop_written(lm, Layout::FLEX_WRAP) {
        out.push_str("flex-wrap:");
        out.push_str(match Layout::FLEX_WRAP.get(lw) {
            FlexWrap::NoWrap => "nowrap",
            FlexWrap::Wrap => "wrap",
            FlexWrap::WrapReverse => "wrap-reverse",
        });
        out.push(';');
    }
    if prop_written(lm, Layout::DISPLAY) {
        out.push_str("display:");
        out.push_str(Layout::DISPLAY.get(lw).keyword());
        out.push(';');
    }
    if prop_written(lm, Layout::CONTAINER_TYPE) {
        out.push_str("container-type:");
        out.push_str(Layout::CONTAINER_TYPE.get(lw).keyword());
        out.push(';');
    }
    if prop_written(lm, Layout::FLEX_BASIS) {
        out.push_str("flex-basis:");
        write_compact_length_with_calc(Layout::FLEX_BASIS.get(lw), calc_table, out);
        out.push(';');
    }
    if prop_written(lm, Layout::ORDER) {
        out.push_str("order:");
        write_i64(out, i64::from(Layout::ORDER.get(lw)));
        out.push(';');
    }
    if prop_written(lm, Layout::ASPECT_RATIO)
        && let Some(ratio) = Layout::ASPECT_RATIO.get(lw)
        && ratio.is_finite()
        && ratio > 0.0
    {
        out.push_str("aspect-ratio:");
        write_compact_num(ratio, out);
        out.push(';');
    }
    if prop_written(lm, Layout::POSITION) {
        out.push_str("position:");
        out.push_str(Layout::POSITION.get(lw).keyword());
        out.push(';');
    }
    for (prop_name, prop) in [
        ("top:", Layout::INSET_TOP),
        ("right:", Layout::INSET_RIGHT),
        ("bottom:", Layout::INSET_BOTTOM),
        ("left:", Layout::INSET_LEFT),
    ] {
        if prop_written(lm, prop) {
            out.push_str(prop_name);
            write_compact_length_with_calc(prop.get(lw), calc_table, out);
            out.push(';');
        }
    }
    if prop_written(lm, Layout::DIRECTION) {
        match Layout::DIRECTION.get(lw) {
            Direction::Ltr => out.push_str("direction:ltr;--nv-rtl:0;"),
            Direction::Rtl => out.push_str("direction:rtl;--nv-rtl:1;"),
            Direction::Inherit => out.push_str("direction:inherit;--nv-rtl:inherit;"),
        }
    }
    if prop_written(lm, Layout::SCROLL_SNAP_ALIGN) {
        out.push_str(match Layout::SCROLL_SNAP_ALIGN.get(lw) {
            ScrollSnapAlign::None => "scroll-snap-align:none;",
            ScrollSnapAlign::Start => "scroll-snap-align:start;",
            ScrollSnapAlign::Center => "scroll-snap-align:center;",
            ScrollSnapAlign::End => "scroll-snap-align:end;",
        });
    }
    if prop_written(lm, Layout::SCROLL_SNAP_STOP) {
        out.push_str(match Layout::SCROLL_SNAP_STOP.get(lw) {
            ScrollSnapStop::Normal => "scroll-snap-stop:normal;",
            ScrollSnapStop::Always => "scroll-snap-stop:always;",
        });
    }
}
