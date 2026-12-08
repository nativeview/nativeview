//! CSS declaration emission for zero-copy table-generic [`RowPatchView`]s.

use crate::css::{Keyword, WriteCss};
use nativeview_abi::num::{write_i64, write_u64};
use nativeview_abi::{ColorRgba, EdgeInsets};
use nativeview_tables::tables::{
    AlignItems, BackgroundFillRes, Direction, FlexDirection, FlexWrap, GridItem, GridLayout,
    GridTracks, Interaction, Isolation, JustifyContent, Layout, Scroll, Transform, Typography,
    Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_store::{
    prop_written, GridLine, NodeStore, NvTable, ResourceId, RowPatchView, Word,
};

use crate::css::{
    canonical_f32, write_compact_edges, write_compact_length, write_compact_num,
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

fn write_grid_line_css(g: GridLine, out: &mut String) {
    match g {
        GridLine::Auto => out.push_str("auto"),
        GridLine::Line(n) => write_i64(out, i64::from(n)),
        GridLine::Span(n) => {
            out.push_str("span ");
            write_u64(out, u64::from(n.max(1)));
        }
    }
}

struct PatchedTables<'a> {
    lw: &'a [Word],
    lm: &'a [u32],
    has_l: bool,
    vw: &'a [Word],
    vm: &'a [u32],
    has_v: bool,
    tw: &'a [Word],
    tm: &'a [u32],
    has_t: bool,
    tfw: &'a [Word],
    has_tf: bool,
    giw: &'a [Word],
    gim: &'a [u32],
    has_gi: bool,
    iw: &'a [Word],
    im: &'a [u32],
    has_i: bool,
    scw: &'a [Word],
    scm: &'a [u32],
    has_sc: bool,
    bg_fill_id: Option<ResourceId>,
    clip_path_id: Option<ResourceId>,
    font_variations_id: Option<ResourceId>,
    cols_id: Option<ResourceId>,
    rows_id: Option<ResourceId>,
}

fn emit_layout_decls(lw: &[Word], lm: &[u32], out: &mut String) {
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
        write_compact_length(Layout::ROW_GAP.get(lw), out);
        out.push(';');
    } else {
        if has_cg {
            out.push_str("column-gap:");
            write_compact_length(Layout::COLUMN_GAP.get(lw), out);
            out.push(';');
        }
        if has_rg {
            out.push_str("row-gap:");
            write_compact_length(Layout::ROW_GAP.get(lw), out);
            out.push(';');
        }
    }
    for (prop_name, prop) in [
        ("width:", Layout::WIDTH),
        ("height:", Layout::HEIGHT),
        ("min-width:", Layout::MIN_WIDTH),
        ("max-width:", Layout::MAX_WIDTH),
        ("min-height:", Layout::MIN_HEIGHT),
        ("max-height:", Layout::MAX_HEIGHT),
    ] {
        if prop_written(lm, prop) {
            out.push_str(prop_name);
            write_compact_length(prop.get(lw), out);
            out.push(';');
        }
    }
    let emit_patch_edge = |name: &str, len: nativeview_store::Length, clamp_non_neg: bool, out: &mut String| {
        out.push_str(name);
        if len.is_points() {
            let v = canonical_f32(len.value());
            crate::css::write_px(if clamp_non_neg { v.max(0.0) } else { v }, out);
        } else {
            write_compact_length(len, out);
        }
        out.push(';');
    };
    let (has_pt, has_pr, has_pb, has_pl) = (
        prop_written(lm, Layout::PADDING_TOP),
        prop_written(lm, Layout::PADDING_RIGHT),
        prop_written(lm, Layout::PADDING_BOTTOM),
        prop_written(lm, Layout::PADDING_LEFT),
    );
    let has_ex_l = prop_written(lm, Layout::PADDING_PHYS_LEFT);
    let has_ex_r = prop_written(lm, Layout::PADDING_PHYS_RIGHT);
    let pad_logical =
        prop_written(lm, Layout::PADDING_INLINE_LOGICAL) && Layout::PADDING_INLINE_LOGICAL.get(lw);
    let (pt, pr, pb, pl) = (
        Layout::PADDING_TOP.get(lw),
        Layout::PADDING_RIGHT.get(lw),
        Layout::PADDING_BOTTOM.get(lw),
        Layout::PADDING_LEFT.get(lw),
    );
    if has_ex_l || has_ex_r {
        if has_pt {
            emit_patch_edge("padding-top:", pt, true, out);
        }
        if has_pb {
            emit_patch_edge("padding-bottom:", pb, true, out);
        }
        let san = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let ex_l = if has_ex_l { san(Layout::PADDING_PHYS_LEFT.get(lw)) } else { 0.0 };
        let ex_r = if has_ex_r { san(Layout::PADDING_PHYS_RIGHT.get(lw)) } else { 0.0 };
        let dir = if prop_written(lm, Layout::DIRECTION) {
            Layout::DIRECTION.get(lw)
        } else {
            Direction::Inherit
        };
        crate::css::layout_ext::write_directional_padding_css_opts(
            dir,
            pad_logical,
            if has_pl { pl } else { nativeview_store::Length::ZERO },
            if has_pr { pr } else { nativeview_store::Length::ZERO },
            ex_l,
            ex_r,
            pad_logical || has_pl || has_ex_l,
            pad_logical || has_pr || has_ex_r,
            true,
            out,
        );
    } else if !pad_logical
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
            EdgeInsets { top: pt.value(), right: pr.value(), bottom: pb.value(), left: pl.value() },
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
                emit_patch_edge(name, len, true, out);
            }
        }
    }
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
            (
                if mar_logical { "margin-inline-end:" } else { "margin-right:" },
                has_mr,
                mr,
            ),
            ("margin-bottom:", has_mb, mb),
            (
                if mar_logical { "margin-inline-start:" } else { "margin-left:" },
                has_ml,
                ml,
            ),
        ] {
            if written {
                emit_patch_edge(name, len, false, out);
            }
        }
    }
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
        write_compact_length(Layout::FLEX_BASIS.get(lw), out);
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
            write_compact_length(prop.get(lw), out);
            out.push(';');
        }
    }
    if prop_written(lm, Layout::DIRECTION) {
        match Layout::DIRECTION.get(lw) {
            Direction::Ltr => out.push_str("direction:ltr;--nv-rtl:0;"),
            Direction::Rtl => out.push_str("direction:rtl;--nv-rtl:1;"),
            Direction::Inherit => {}
        }
    }
}

fn emit_row_patch_decls(t: PatchedTables<'_>, store: Option<&NodeStore>, out: &mut String) {
    if t.has_l {
        emit_layout_decls(t.lw, t.lm, out);
    }
    if t.has_v {
        if prop_written(t.vm, Visual::BACKGROUND) {
            out.push_str("background-color:");
            ColorRgba::from(Visual::BACKGROUND.get(t.vw)).write_css(out);
            out.push(';');
        }
        let has_bw = prop_written(t.vm, Visual::BORDER_WIDTH);
        let has_bc = prop_written(t.vm, Visual::BORDER_COLOR);
        match (has_bw, has_bc) {
            (true, true) => {
                out.push_str("border:");
                crate::css::write_px(canonical_f32(Visual::BORDER_WIDTH.get(t.vw)).max(0.0), out);
                out.push_str(" solid ");
                ColorRgba::from(Visual::BORDER_COLOR.get(t.vw)).write_css(out);
                out.push(';');
            }
            (true, false) => {
                out.push_str("border-width:");
                crate::css::write_px(canonical_f32(Visual::BORDER_WIDTH.get(t.vw)).max(0.0), out);
                out.push(';');
            }
            (false, true) => {
                out.push_str("border-color:");
                ColorRgba::from(Visual::BORDER_COLOR.get(t.vw)).write_css(out);
                out.push(';');
            }
            (false, false) => {}
        }
        if prop_written(t.vm, Visual::BORDER_RADIUS) {
            out.push_str("border-radius:");
            crate::css::write_px(canonical_f32(Visual::BORDER_RADIUS.get(t.vw)).max(0.0), out);
            out.push(';');
        }
        let has_ow = prop_written(t.vm, Visual::OUTLINE_WIDTH);
        let has_oc = prop_written(t.vm, Visual::OUTLINE_COLOR);
        match (has_ow, has_oc) {
            (true, true) => {
                let w = canonical_f32(Visual::OUTLINE_WIDTH.get(t.vw)).max(0.0);
                if w == 0.0 {
                    out.push_str("outline:0;");
                } else {
                    out.push_str("outline:");
                    crate::css::write_px(w, out);
                    out.push_str(" solid ");
                    ColorRgba::from(Visual::OUTLINE_COLOR.get(t.vw)).write_css(out);
                    out.push(';');
                }
            }
            (true, false) => {
                let w = canonical_f32(Visual::OUTLINE_WIDTH.get(t.vw)).max(0.0);
                if w == 0.0 {
                    out.push_str("outline:0;");
                } else {
                    out.push_str("outline-style:solid;outline-width:");
                    crate::css::write_px(w, out);
                    out.push(';');
                }
            }
            (false, true) => {
                out.push_str("outline-color:");
                ColorRgba::from(Visual::OUTLINE_COLOR.get(t.vw)).write_css(out);
                out.push(';');
            }
            (false, false) => {}
        }
        if prop_written(t.vm, Visual::OUTLINE_OFFSET) {
            out.push_str("outline-offset:");
            crate::css::write_px(canonical_f32(Visual::OUTLINE_OFFSET.get(t.vw)), out);
            out.push(';');
        }
        if prop_written(t.vm, Visual::OPACITY) {
            out.push_str("opacity:");
            write_compact_num(canonical_f32(Visual::OPACITY.get(t.vw)).clamp(0.0, 1.0), out);
            out.push(';');
        }
        if prop_written(t.vm, Visual::Z_INDEX) {
            out.push_str("z-index:");
            match Visual::Z_INDEX.get(t.vw) {
                Some(z) => write_i64(out, i64::from(z)),
                None => out.push_str("auto"),
            }
            out.push(';');
        }
        if prop_written(t.vm, Visual::ISOLATION) {
            out.push_str(match Visual::ISOLATION.get(t.vw) {
                Isolation::Auto => "isolation:auto;",
                Isolation::Isolate => "isolation:isolate;",
            });
        }
        let has_ox = prop_written(t.vm, Visual::OVERFLOW_X);
        let has_oy = prop_written(t.vm, Visual::OVERFLOW_Y);
        match (has_ox, has_oy) {
            (true, true) => {
                let ox = Visual::OVERFLOW_X.get(t.vw);
                let oy = Visual::OVERFLOW_Y.get(t.vw);
                if ox == oy {
                    out.push_str("overflow:");
                    out.push_str(ox.keyword());
                    out.push(';');
                } else {
                    out.push_str("overflow-x:");
                    out.push_str(ox.keyword());
                    out.push_str(";overflow-y:");
                    out.push_str(oy.keyword());
                    out.push(';');
                }
            }
            (true, false) => {
                out.push_str("overflow-x:");
                out.push_str(Visual::OVERFLOW_X.get(t.vw).keyword());
                out.push(';');
            }
            (false, true) => {
                out.push_str("overflow-y:");
                out.push_str(Visual::OVERFLOW_Y.get(t.vw).keyword());
                out.push(';');
            }
            (false, false) => {}
        }
    }

    if let (Some(store), Some(bg_id)) = (store, t.bg_fill_id)
        && !bg_id.is_none()
        && let Some(fill) = store.resource::<BackgroundFillRes>(bg_id)
    {
        crate::css::write_background_decl(&fill, true, out);
    }
    super::paint::write_patch_corner_and_clip_css(t.vw, t.vm, t.has_v, t.clip_path_id, store, out);
    super::paint::write_patch_scroll_css(t.scw, t.scm, t.has_sc, out);

    if t.has_t || t.font_variations_id.is_some() {
        super::paint::write_patch_typography_css(t.tw, t.tm, t.font_variations_id, store, out);
    }

    if let (Some(store), Some(cid)) = (store, t.cols_id)
        && !cid.is_none()
        && let Some(tracks) = store.resource::<GridTracks>(cid)
        && !tracks.is_empty()
    {
        out.push_str("grid-template-columns:");
        tracks.write_css(out);
        out.push(';');
    }
    if let (Some(store), Some(rid)) = (store, t.rows_id)
        && !rid.is_none()
        && let Some(tracks) = store.resource::<GridTracks>(rid)
        && !tracks.is_empty()
    {
        out.push_str("grid-template-rows:");
        tracks.write_css(out);
        out.push(';');
    }

    if t.has_gi {
        if prop_written(t.gim, GridItem::COLUMN_START) || prop_written(t.gim, GridItem::COLUMN_END) {
            let s = GridItem::COLUMN_START.get(t.giw);
            let e = GridItem::COLUMN_END.get(t.giw);
            out.push_str("grid-column:");
            write_grid_line_css(s, out);
            if e != GridLine::Auto {
                out.push('/');
                write_grid_line_css(e, out);
            }
            out.push(';');
        }
        if prop_written(t.gim, GridItem::ROW_START) || prop_written(t.gim, GridItem::ROW_END) {
            let s = GridItem::ROW_START.get(t.giw);
            let e = GridItem::ROW_END.get(t.giw);
            out.push_str("grid-row:");
            write_grid_line_css(s, out);
            if e != GridLine::Auto {
                out.push('/');
                write_grid_line_css(e, out);
            }
            out.push(';');
        }
    }

    if t.has_tf {
        let tf = Transform2D {
            translate_x: Transform::TRANSLATE_X.get(t.tfw),
            translate_y: Transform::TRANSLATE_Y.get(t.tfw),
            scale_x: Transform::SCALE_X.get(t.tfw),
            scale_y: Transform::SCALE_Y.get(t.tfw),
            rotate_deg: Transform::ROTATE_DEG.get(t.tfw),
            origin_x: Transform::ORIGIN_X.get(t.tfw),
            origin_y: Transform::ORIGIN_Y.get(t.tfw),
        };
        crate::css::write_transform_decls(&tf, true, out);
    }

    if t.has_i && prop_written(t.im, Interaction::CURSOR) {
        out.push_str("cursor:");
        out.push_str(Interaction::CURSOR.get(t.iw).keyword());
        out.push(';');
    }
}

const _: () = {
    assert!(Layout::DESC.words() <= 32);
    assert!(Visual::DESC.words() <= 16);
    assert!(Typography::DESC.words() <= 16);
    assert!(Transform::DESC.words() <= 8);
    assert!(GridItem::DESC.words() <= 8);
    assert!(Interaction::DESC.words() <= 8);
    assert!(Scroll::DESC.words() <= 16);
};

/// Emits compact CSS declarations for every patched field in a zero-copy [`RowPatchView`],
/// resolving embedded child resources (`BackgroundFillRes`, `GridTracks`) from `store` when given.
pub fn write_row_patch_view_decls(patch: RowPatchView<'_>, store: Option<&NodeStore>, out: &mut String) {
    write_patch_decls(patch, store, false, out);
}

/// [`write_row_patch_view_decls`] for an `@container` rule on a node whose own `display` is
/// `contents`: the `display` declaration is dropped, matching native layout, which never switches
/// a node out of `contents` from a container query (box children precede container sizes).
pub fn write_container_rule_decls(
    patch: RowPatchView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    out: &mut String,
) {
    write_patch_decls(patch, store, node_is_contents, out);
}

fn write_patch_decls(
    patch: RowPatchView<'_>,
    store: Option<&NodeStore>,
    omit_display: bool,
    out: &mut String,
) {
        let ln = Layout::DESC.words();
        let vn = Visual::DESC.words();
        let tn = Typography::DESC.words();
        let tfn = Transform::DESC.words();
        let gin = GridItem::DESC.words();
        let inn = Interaction::DESC.words();
        let scn = Scroll::DESC.words();

        let (mut lw, mut lm) = ([0u32; 32], [0u32; 32]);
        lw[..ln].copy_from_slice(Layout::DESC.defaults);
        let has_l = patch.apply_table_with_mask::<Layout>(&mut lw[..ln], &mut lm[..ln]);
        if omit_display {
            lm[Layout::DISPLAY.word() as usize] &= !Layout::DISPLAY.mask();
        }

        let (mut vw, mut vm) = ([0u32; 16], [0u32; 16]);
        vw[..vn].copy_from_slice(Visual::DESC.defaults);
        let has_v = patch.apply_table_with_mask::<Visual>(&mut vw[..vn], &mut vm[..vn]);

        let (mut tw, mut tm) = ([0u32; 16], [0u32; 16]);
        tw[..tn].copy_from_slice(Typography::DESC.defaults);
        let has_t = patch.apply_table_with_mask::<Typography>(&mut tw[..tn], &mut tm[..tn]);

        let mut tfw = [0u32; 8];
        tfw[..tfn].copy_from_slice(Transform::DESC.defaults);
        let has_tf = patch.apply_table::<Transform>(&mut tfw[..tfn]);

        let (mut giw, mut gim) = ([0u32; 8], [0u32; 8]);
        giw[..gin].copy_from_slice(GridItem::DESC.defaults);
        let has_gi = patch.apply_table_with_mask::<GridItem>(&mut giw[..gin], &mut gim[..gin]);

        let (mut iw, mut im) = ([0u32; 8], [0u32; 8]);
        iw[..inn].copy_from_slice(Interaction::DESC.defaults);
        let has_i = patch.apply_table_with_mask::<Interaction>(&mut iw[..inn], &mut im[..inn]);

        let (mut scw, mut scm) = ([0u32; 16], [0u32; 16]);
        scw[..scn].copy_from_slice(Scroll::DESC.defaults);
        let has_sc = patch.apply_table_with_mask::<Scroll>(&mut scw[..scn], &mut scm[..scn]);

        emit_row_patch_decls(
            PatchedTables {
                lw: &lw[..ln],
                lm: &lm[..ln],
                has_l,
                vw: &vw[..vn],
                vm: &vm[..vn],
                has_v,
                tw: &tw[..tn],
                tm: &tm[..tn],
                has_t,
                tfw: &tfw[..tfn],
                has_tf,
                giw: &giw[..gin],
                gim: &gim[..gin],
                has_gi,
                iw: &iw[..inn],
                im: &im[..inn],
                has_i,
                scw: &scw[..scn],
                scm: &scm[..scn],
                has_sc,
                bg_fill_id: patch.get_res_id(Visual::BACKGROUND_FILL),
                clip_path_id: patch.get_res_id(Visual::CLIP_PATH),
                font_variations_id: patch.get_res_id(Typography::FONT_VARIATIONS),
                cols_id: patch.get_res_id(GridLayout::TEMPLATE_COLUMNS),
                rows_id: patch.get_res_id(GridLayout::TEMPLATE_ROWS),
            },
            store,
            out,
        );
}
