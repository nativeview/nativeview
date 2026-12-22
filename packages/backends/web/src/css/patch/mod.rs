//! CSS declaration emission for zero-copy table-generic [`RowPatchView`]s.

mod layout;

use crate::css::{Keyword, WriteCss};
use nativeview_abi::num::{write_i64, write_u64};
use nativeview_abi::ColorRgba;
use nativeview_store::{
    prop_written, GridLine, NodeStore, NvTable, ResourceId, RowPatchView, SemanticColorSlot, Word,
};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadows, GridItem, GridLayout, GridTracks,
    Interaction, Isolation, Layout, Scroll, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::css::box_shape::{BORDER_COLOR_VAR, BoxShapeWebTier, classify_box_shape_web, node_border_shape, scalar_squircle};
use crate::css::tokens::write_semantic_color_var;
use crate::css::{canonical_f32, write_compact_num};
use nativeview_tables::BoxShapeRes;

#[derive(Clone, Copy)]
enum PatchColor {
    Concrete(ColorRgba),
    Semantic(SemanticColorSlot),
}

impl PatchColor {
    #[inline]
    fn write_css(self, out: &mut String) {
        match self {
            Self::Concrete(c) => c.write_css(out),
            Self::Semantic(slot) => {
                let _ = write_semantic_color_var(slot, out);
            }
        }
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

/// Base-style facts of the node a state/conditional patch applies to.
#[derive(Clone, Copy, Default)]
pub(crate) struct PatchNodeCtx<'a> {
    pub(crate) systems: Option<&'a crate::WebTableRegistry>,
    pub(crate) node_id: Option<nativeview_store::NodeId>,
    pub(crate) naming: crate::css::CssClassNaming,
    /// Horizontal padding composes with the inline-start inset (see `layout::emit_layout_decls`).
    pub(crate) composed_hpad: bool,
    /// The base `Visual::border_shape` is [`BoxShapeWebTier::CustomHybrid`]: its border color
    /// lives in [`BORDER_COLOR_VAR`] behind a transparent rectangular border.
    pub(crate) custom_border_shape: bool,
    /// The base has an explicit `Visual::clip_path`, which a patched shape never clears.
    pub(crate) clip_path: bool,
    /// The base's custom shape is the squircle of a scalar `CornerCurve::Continuous` radius, so
    /// a patched `border_radius` still writes `border-radius`.
    pub(crate) scalar_squircle: bool,
}

impl<'a> PatchNodeCtx<'a> {
    pub(crate) fn of(store: &NodeStore, id: nativeview_store::NodeId, composed_hpad: bool, naming: crate::css::CssClassNaming, systems: &'a crate::WebTableRegistry) -> Self {
        let vis = store.try_row::<Visual>(id);
        Self {
            systems: Some(systems),
            node_id: Some(id),
            naming,
            composed_hpad,
            custom_border_shape: vis
                .and_then(|v| node_border_shape(store, v))
                .is_some_and(|s| classify_box_shape_web(s) == BoxShapeWebTier::CustomHybrid),
            clip_path: vis.is_some_and(|v| !v.clip_path().is_none()),
            scalar_squircle: vis.and_then(scalar_squircle).is_some(),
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
    tfm: &'a [u32],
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
    box_shadows_id: Option<ResourceId>,
    filter_id: Option<ResourceId>,
    backdrop_filter_id: Option<ResourceId>,
    clip_path_id: Option<ResourceId>,
    border_shape_id: Option<ResourceId>,
    font_family_id: Option<ResourceId>,
    font_variations_id: Option<ResourceId>,
    font_features_id: Option<ResourceId>,
    list_marker_id: Option<ResourceId>,
    text_overflow_token_id: Option<ResourceId>,
    cols_id: Option<ResourceId>,
    rows_id: Option<ResourceId>,
    auto_cols_id: Option<ResourceId>,
    auto_rows_id: Option<ResourceId>,
    auto_flow: Option<nativeview_tables::tables::GridAutoFlow>,
    calc_exprs_id: Option<ResourceId>,
    bg_sem: Option<SemanticColorSlot>,
    border_sem: Option<SemanticColorSlot>,
    outline_sem: Option<SemanticColorSlot>,
    text_sem: Option<SemanticColorSlot>,
}

/// Emits patched border width/color. While the base's [`BoxShapeWebTier::CustomHybrid`] shape
/// stays in effect (`var_color`), the rectangular border stays transparent and the color goes to
/// [`BORDER_COLOR_VAR`], which the native `border-shape` upgrade and the vector overlay read. A
/// custom shape only the patch stages has neither, so its border is a plain CSS border (painted
/// along the shape by native `border-shape`, clipped by the fallback `clip-path`).
fn emit_border_decls(
    vw: &[Word],
    vm: &[u32],
    border_sem: Option<SemanticColorSlot>,
    var_color: bool,
    out: &mut String,
) {
    let width = prop_written(vm, Visual::BORDER_WIDTH).then(|| canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0));
    let color = border_sem.map(PatchColor::Semantic).or_else(|| {
        prop_written(vm, Visual::BORDER_COLOR)
            .then(|| PatchColor::Concrete(ColorRgba::from(Visual::BORDER_COLOR.get(vw))))
    });
    if var_color {
        if let Some(w) = width {
            out.push_str("border-style:solid;border-width:");
            crate::css::write_px(w, out);
            out.push(';');
        }
        if let Some(c) = color {
            out.push_str(BORDER_COLOR_VAR);
            out.push(':');
            c.write_css(out);
            out.push(';');
        }
        return;
    }
    match (width, color) {
        (Some(w), Some(c)) => {
            out.push_str("border:");
            crate::css::write_px(w, out);
            out.push_str(" solid ");
            c.write_css(out);
            out.push(';');
        }
        (Some(w), None) => {
            out.push_str("border-width:");
            crate::css::write_px(w, out);
            out.push(';');
        }
        (None, Some(c)) => {
            out.push_str("border-color:");
            c.write_css(out);
            out.push(';');
        }
        (None, None) => {}
    }
}

fn emit_visual_decls(
    vw: &[Word],
    vm: &[u32],
    bg_sem: Option<SemanticColorSlot>,
    outline_sem: Option<SemanticColorSlot>,
    custom_border_shape: bool,
    out: &mut String,
) {
    if let Some(slot) = bg_sem {
        out.push_str("background-color:");
        let _ = write_semantic_color_var(slot, out);
        out.push(';');
    } else if prop_written(vm, Visual::BACKGROUND) {
        out.push_str("background-color:");
        ColorRgba::from(Visual::BACKGROUND.get(vw)).write_css(out);
        out.push(';');
    }
    if !custom_border_shape && prop_written(vm, Visual::BORDER_RADIUS) {
        out.push_str("border-radius:");
        crate::css::write_px(canonical_f32(Visual::BORDER_RADIUS.get(vw)).max(0.0), out);
        out.push(';');
    }
    let has_ow = prop_written(vm, Visual::OUTLINE_WIDTH);
    let outline_color = outline_sem.map(PatchColor::Semantic).or_else(|| {
        prop_written(vm, Visual::OUTLINE_COLOR)
            .then(|| PatchColor::Concrete(ColorRgba::from(Visual::OUTLINE_COLOR.get(vw))))
    });
    match (has_ow, outline_color) {
        (true, Some(oc)) => {
            let w = canonical_f32(Visual::OUTLINE_WIDTH.get(vw)).max(0.0);
            if w == 0.0 {
                out.push_str("outline:0;");
            } else {
                out.push_str("outline:");
                crate::css::write_px(w, out);
                out.push_str(" solid ");
                oc.write_css(out);
                out.push(';');
            }
        }
        (true, None) => {
            let w = canonical_f32(Visual::OUTLINE_WIDTH.get(vw)).max(0.0);
            if w == 0.0 {
                out.push_str("outline:0;");
            } else {
                out.push_str("outline-style:solid;outline-width:");
                crate::css::write_px(w, out);
                out.push(';');
            }
        }
        (false, Some(oc)) => {
            out.push_str("outline-color:");
            oc.write_css(out);
            out.push(';');
        }
        (false, None) => {}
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
    node: PatchNodeCtx<'_>,
    out: &mut String,
) {
    if t.has_l {
        let calc_tables = store.map_or(crate::css::CalcTables::EMPTY, |s| {
            let primary = t
                .calc_exprs_id
                .filter(|id| !id.is_none())
                .and_then(|id| s.resource::<nativeview_tables::tables::CalcTable>(id));
            let fallback = node
                .node_id
                .and_then(|nid| s.try_row::<Layout>(nid))
                .map(|l| l.calc_exprs())
                .filter(|rid| !rid.is_none())
                .and_then(|rid| s.resource::<nativeview_tables::tables::CalcTable>(rid));
            crate::css::CalcTables { primary, fallback }
        });
        layout::emit_layout_decls(t.lw, t.lm, node.composed_hpad, calc_tables, out);
    }
    // The shape in effect while the patch applies: the patched one, else the base's.
    // The shape in effect while the patch applies: the patched one, else the base's. A scalar
    // squircle follows the patched radius, an authored shape owns its corner radii.
    let (custom_border_shape, shape_owns_radius) = match t.border_shape_id {
        Some(rid) => {
            let custom = store
                .filter(|_| !rid.is_none())
                .and_then(|s| s.resource::<BoxShapeRes>(rid))
                .is_some_and(|shape| classify_box_shape_web(shape) == BoxShapeWebTier::CustomHybrid);
            (custom, custom)
        }
        None => (node.custom_border_shape, node.custom_border_shape && !node.scalar_squircle),
    };
    if t.has_v || t.bg_sem.is_some() || t.border_sem.is_some() || t.outline_sem.is_some() {
        emit_border_decls(
            t.vw,
            t.vm,
            t.border_sem,
            custom_border_shape && node.custom_border_shape,
            out,
        );
        emit_visual_decls(t.vw, t.vm, t.bg_sem, t.outline_sem, shape_owns_radius, out);
    }

    if let (Some(store), Some(bg_id)) = (store, t.bg_fill_id)
        && !bg_id.is_none()
        && let Some(fill) = store.resource::<BackgroundFillRes>(bg_id)
    {
        crate::css::write_background_decl(&fill, true, out);
    }
    super::paint::write_patch_corner_and_clip_css(
        t.has_v.then_some((t.vw, t.vm)),
        t.clip_path_id,
        t.border_shape_id,
        store,
        node,
        out,
    );
    super::paint::write_patch_scroll_css(t.scw, t.scm, t.has_sc, out);

    if t.has_t
        || t.text_sem.is_some()
        || t.font_family_id.is_some()
        || t.font_variations_id.is_some()
        || t.font_features_id.is_some()
        || t.list_marker_id.is_some()
        || t.text_overflow_token_id.is_some()
    {
        super::text::write_patch_typography_css(
            t.tw,
            t.tm,
            t.text_sem,
            t.font_family_id,
            t.font_variations_id,
            t.font_features_id,
            t.list_marker_id,
            t.text_overflow_token_id,
            node.node_id,
            store,
            out,
        );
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
    if let (Some(store), Some(acid)) = (store, t.auto_cols_id)
        && !acid.is_none()
        && let Some(tracks) = store.resource::<GridTracks>(acid)
        && !tracks.is_subgrid()
        && !tracks.is_empty()
    {
        out.push_str("grid-auto-columns:");
        tracks.write_css(out);
        out.push(';');
    }
    if let (Some(store), Some(arid)) = (store, t.auto_rows_id)
        && !arid.is_none()
        && let Some(tracks) = store.resource::<GridTracks>(arid)
        && !tracks.is_subgrid()
        && !tracks.is_empty()
    {
        out.push_str("grid-auto-rows:");
        tracks.write_css(out);
        out.push(';');
    }
    if let Some(flow) = t.auto_flow {
        out.push_str("grid-auto-flow:");
        out.push_str(flow.keyword());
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
        let tf = Transform2D::from_words(t.tfw);
        crate::css::write_transform_patch_decls(&tf, t.tfm, out);
    }

    if let (Some(store), Some(rid)) = (store, t.box_shadows_id) {
        if rid.is_none() {
            out.push_str("box-shadow:none;");
        } else if let Some(shadows) = store.resource::<BoxShadows>(rid) {
            if shadows.is_empty() {
                out.push_str("box-shadow:none;");
            } else {
                out.push_str("box-shadow:");
                crate::css::write_box_shadows(shadows.iter(), out);
                out.push(';');
            }
        }
    }

    if let Some(store) = store {
        use crate::css::filter::{write_filter_res_decl, FilterProperty};
        if let Some(id) = t.filter_id {
            write_filter_res_decl(store, FilterProperty::Filter, id, true, out);
        }
        if let Some(id) = t.backdrop_filter_id {
            write_filter_res_decl(store, FilterProperty::Backdrop, id, true, out);
        }
    }

    if t.has_i {
        if prop_written(t.im, Interaction::CURSOR) {
            out.push_str("cursor:");
            out.push_str(Interaction::CURSOR.get(t.iw).keyword());
            out.push(';');
        }
        crate::css::paint::write_hit_outset_vars(
            prop_written(t.im, Interaction::HIT_OUTSET_TOP)
                .then(|| Interaction::HIT_OUTSET_TOP.get(t.iw)),
            prop_written(t.im, Interaction::HIT_OUTSET_RIGHT)
                .then(|| Interaction::HIT_OUTSET_RIGHT.get(t.iw)),
            prop_written(t.im, Interaction::HIT_OUTSET_BOTTOM)
                .then(|| Interaction::HIT_OUTSET_BOTTOM.get(t.iw)),
            prop_written(t.im, Interaction::HIT_OUTSET_LEFT)
                .then(|| Interaction::HIT_OUTSET_LEFT.get(t.iw)),
            out,
        );
    }
}

const TYPO_WORDS: usize = nativeview_engine::snapshots::TYPOGRAPHY_WORDS_MAX;

const _: () = {
    assert!(Layout::DESC.words() <= 32);
    assert!(Visual::DESC.words() <= nativeview_engine::snapshots::VISUAL_WORDS_MAX);
    assert!(Typography::DESC.words() <= nativeview_engine::snapshots::TYPOGRAPHY_WORDS_MAX);
    assert!(Transform::DESC.words() <= 16);
    assert!(GridItem::DESC.words() <= 8);
    assert!(Interaction::DESC.words() <= 8);
    assert!(Scroll::DESC.words() <= 16);
};

/// Emits compact CSS declarations for patched core fields in a zero-copy [`RowPatchView`],
/// resolving embedded child resources (`BackgroundFillRes`, `GridTracks`) from `store` when given.
pub fn write_row_patch_view_decls(patch: RowPatchView<'_>, store: Option<&NodeStore>, out: &mut String) {
    write_patch_decls_opts(patch, store, false, PatchNodeCtx::default(), out);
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
    write_patch_decls_opts(patch, store, node_is_contents, PatchNodeCtx::default(), out);
}

pub(crate) fn write_patch_decls_opts(
    patch: RowPatchView<'_>,
    store: Option<&NodeStore>,
    omit_display: bool,
    node: PatchNodeCtx<'_>,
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

    let (mut vw, mut vm) = ([0u32; nativeview_engine::snapshots::VISUAL_WORDS_MAX], [0u32; nativeview_engine::snapshots::VISUAL_WORDS_MAX]);
    vw[..vn].copy_from_slice(Visual::DESC.defaults);
    let has_v = patch.apply_table_with_mask::<Visual>(&mut vw[..vn], &mut vm[..vn]);

    let (mut tw, mut tm) = ([0u32; TYPO_WORDS], [0u32; TYPO_WORDS]);
    tw[..tn].copy_from_slice(Typography::DESC.defaults);
    let has_t = patch.apply_table_with_mask::<Typography>(&mut tw[..tn], &mut tm[..tn]);

    let (mut tfw, mut tfm) = ([0u32; 16], [0u32; 16]);
    tfw[..tfn].copy_from_slice(Transform::DESC.defaults);
    let has_tf = patch.apply_table_with_mask::<Transform>(&mut tfw[..tfn], &mut tfm[..tfn]);

    let (mut giw, mut gim) = ([0u32; 8], [0u32; 8]);
    giw[..gin].copy_from_slice(GridItem::DESC.defaults);
    let has_gi = patch.apply_table_with_mask::<GridItem>(&mut giw[..gin], &mut gim[..gin]);

    let (mut iw, mut im) = ([0u32; 8], [0u32; 8]);
    iw[..inn].copy_from_slice(Interaction::DESC.defaults);
    let has_i = patch.apply_table_with_mask::<Interaction>(&mut iw[..inn], &mut im[..inn]);

    let (mut scw, mut scm) = ([0u32; 16], [0u32; 16]);
    scw[..scn].copy_from_slice(Scroll::DESC.defaults);
    let has_sc = patch.apply_table_with_mask::<Scroll>(&mut scw[..scn], &mut scm[..scn]);

    let has_palette = store.is_some_and(|s| s.tokens().has_any_palette());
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
            tfm: &tfm[..tfn],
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
            box_shadows_id: patch.get_res_id(Visual::BOX_SHADOWS),
            filter_id: patch.get_res_id(Visual::FILTER),
            backdrop_filter_id: patch.get_res_id(Visual::BACKDROP_FILTER),
            clip_path_id: patch.get_res_id(Visual::CLIP_PATH),
            border_shape_id: patch.get_res_id(Visual::BORDER_SHAPE),
            font_family_id: patch.get_res_id(Typography::FONT_FAMILY),
            font_variations_id: patch.get_res_id(Typography::FONT_VARIATIONS),
            font_features_id: patch.get_res_id(Typography::FONT_FEATURES),
            list_marker_id: patch.get_res_id(Typography::LIST_MARKER),
            text_overflow_token_id: patch.get_res_id(Typography::TEXT_OVERFLOW_TOKEN),
            cols_id: patch.get_res_id(GridLayout::TEMPLATE_COLUMNS),
            rows_id: patch.get_res_id(GridLayout::TEMPLATE_ROWS),
            auto_cols_id: patch.get_res_id(GridLayout::AUTO_COLUMNS),
            auto_rows_id: patch.get_res_id(GridLayout::AUTO_ROWS),
            auto_flow: patch.get_prop(GridLayout::AUTO_FLOW),
            calc_exprs_id: patch.get_res_id(Layout::CALC_EXPRS),
            bg_sem: has_palette.then(|| patch.get_semantic_color(Visual::BACKGROUND)).flatten(),
            border_sem: has_palette.then(|| patch.get_semantic_color(Visual::BORDER_COLOR)).flatten(),
            outline_sem: has_palette.then(|| patch.get_semantic_color(Visual::OUTLINE_COLOR)).flatten(),
            text_sem: has_palette.then(|| patch.get_semantic_color(Typography::COLOR)).flatten(),
        },
        store,
        node,
        out,
    );
    if let (Some(store), Some(systems)) = (store, node.systems) {
        systems.write_patch_css(store, node.node_id, node.naming, patch, out);
    }
}
