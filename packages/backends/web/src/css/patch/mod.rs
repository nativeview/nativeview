//! CSS declaration emission for zero-copy table-generic [`RowPatchView`]s.

mod layout;

use crate::css::{Keyword, WriteCss};
use nativeview_abi::num::{write_i64, write_u64};
use nativeview_abi::ColorRgba;
use nativeview_store::{
    prop_written, GridLine, NodeStore, NvTable, ResourceId, RowPatchView, Word,
};
use nativeview_tables::tables::{
    BackgroundFillRes, GridItem, GridLayout, GridTracks, Interaction, Isolation, Layout, Scroll,
    Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::css::{canonical_f32, write_compact_num};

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
    border_shape_id: Option<ResourceId>,
    font_variations_id: Option<ResourceId>,
    cols_id: Option<ResourceId>,
    rows_id: Option<ResourceId>,
}

fn emit_visual_decls(vw: &[Word], vm: &[u32], custom_border_shape: bool, out: &mut String) {
    if prop_written(vm, Visual::BACKGROUND) {
        out.push_str("background-color:");
        ColorRgba::from(Visual::BACKGROUND.get(vw)).write_css(out);
        out.push(';');
    }
    let has_bw = prop_written(vm, Visual::BORDER_WIDTH);
    let has_bc = prop_written(vm, Visual::BORDER_COLOR);
    match (has_bw, has_bc) {
        (true, true) => {
            out.push_str("border:");
            crate::css::write_px(canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0), out);
            out.push_str(" solid ");
            if custom_border_shape {
                out.push_str("transparent");
            } else {
                ColorRgba::from(Visual::BORDER_COLOR.get(vw)).write_css(out);
            }
            out.push(';');
        }
        (true, false) => {
            if custom_border_shape {
                out.push_str("border:");
                crate::css::write_px(canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0), out);
                out.push_str(" solid transparent;");
            } else {
                out.push_str("border-width:");
                crate::css::write_px(canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0), out);
                out.push(';');
            }
        }
        (false, true) if !custom_border_shape => {
            out.push_str("border-color:");
            ColorRgba::from(Visual::BORDER_COLOR.get(vw)).write_css(out);
            out.push(';');
        }
        _ => {}
    }
    if !custom_border_shape && prop_written(vm, Visual::BORDER_RADIUS) {
        out.push_str("border-radius:");
        crate::css::write_px(canonical_f32(Visual::BORDER_RADIUS.get(vw)).max(0.0), out);
        out.push(';');
    }
    let has_ow = prop_written(vm, Visual::OUTLINE_WIDTH);
    let has_oc = prop_written(vm, Visual::OUTLINE_COLOR);
    match (has_ow, has_oc) {
        (true, true) => {
            let w = canonical_f32(Visual::OUTLINE_WIDTH.get(vw)).max(0.0);
            if w == 0.0 {
                out.push_str("outline:0;");
            } else {
                out.push_str("outline:");
                crate::css::write_px(w, out);
                out.push_str(" solid ");
                ColorRgba::from(Visual::OUTLINE_COLOR.get(vw)).write_css(out);
                out.push(';');
            }
        }
        (true, false) => {
            let w = canonical_f32(Visual::OUTLINE_WIDTH.get(vw)).max(0.0);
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
            ColorRgba::from(Visual::OUTLINE_COLOR.get(vw)).write_css(out);
            out.push(';');
        }
        (false, false) => {}
    }
    if prop_written(vm, Visual::OUTLINE_OFFSET) {
        out.push_str("outline-offset:");
        crate::css::write_px(canonical_f32(Visual::OUTLINE_OFFSET.get(vw)), out);
        out.push(';');
    }
    if prop_written(vm, Visual::OPACITY) {
        out.push_str("opacity:");
        write_compact_num(canonical_f32(Visual::OPACITY.get(vw)).clamp(0.0, 1.0), out);
        out.push(';');
    }
    if prop_written(vm, Visual::Z_INDEX) {
        out.push_str("z-index:");
        match Visual::Z_INDEX.get(vw) {
            Some(z) => write_i64(out, i64::from(z)),
            None => out.push_str("auto"),
        }
        out.push(';');
    }
    if prop_written(vm, Visual::ISOLATION) {
        out.push_str(match Visual::ISOLATION.get(vw) {
            Isolation::Auto => "isolation:auto;",
            Isolation::Isolate => "isolation:isolate;",
        });
    }
    let has_ox = prop_written(vm, Visual::OVERFLOW_X);
    let has_oy = prop_written(vm, Visual::OVERFLOW_Y);
    match (has_ox, has_oy) {
        (true, true) => {
            let ox = Visual::OVERFLOW_X.get(vw);
            let oy = Visual::OVERFLOW_Y.get(vw);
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
            out.push_str(Visual::OVERFLOW_X.get(vw).keyword());
            out.push(';');
        }
        (false, true) => {
            out.push_str("overflow-y:");
            out.push_str(Visual::OVERFLOW_Y.get(vw).keyword());
            out.push(';');
        }
        (false, false) => {}
    }
}

fn emit_row_patch_decls(
    t: PatchedTables<'_>,
    store: Option<&NodeStore>,
    composed_hpad: bool,
    out: &mut String,
) {
    if t.has_l {
        layout::emit_layout_decls(t.lw, t.lm, composed_hpad, out);
    }
    let custom_border_shape = store
        .zip(t.border_shape_id)
        .filter(|(_, rid)| !rid.is_none())
        .and_then(|(s, rid)| s.resource::<nativeview_tables::BoxShapeRes>(rid))
        .is_some_and(|shape| {
            crate::css::box_shape::classify_box_shape_web(shape)
                == crate::css::box_shape::BoxShapeWebTier::CustomHybrid
        });
    if t.has_v {
        emit_visual_decls(t.vw, t.vm, custom_border_shape, out);
    }

    if let (Some(store), Some(bg_id)) = (store, t.bg_fill_id)
        && !bg_id.is_none()
        && let Some(fill) = store.resource::<BackgroundFillRes>(bg_id)
    {
        crate::css::write_background_decl(&fill, true, out);
    }
    super::paint::write_patch_corner_and_clip_css(
        t.vw,
        t.vm,
        t.has_v,
        t.clip_path_id,
        t.border_shape_id,
        store,
        out,
    );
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
    write_patch_decls_opts(patch, store, false, false, out);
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
    write_patch_decls_opts(patch, store, node_is_contents, false, out);
}

pub(crate) fn write_patch_decls_opts(
    patch: RowPatchView<'_>,
    store: Option<&NodeStore>,
    omit_display: bool,
    composed_hpad: bool,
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
            border_shape_id: patch.get_res_id(Visual::BORDER_SHAPE),
            font_variations_id: patch.get_res_id(Typography::FONT_VARIATIONS),
            cols_id: patch.get_res_id(GridLayout::TEMPLATE_COLUMNS),
            rows_id: patch.get_res_id(GridLayout::TEMPLATE_ROWS),
        },
        store,
        composed_hpad,
        out,
    );
}
