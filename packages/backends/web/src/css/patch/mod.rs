//! CSS declaration emission for zero-copy table-generic [`RowPatchView`]s.

mod fields;
mod grid;
mod layout;
mod typography;
mod visual;

use crate::css::{write_decl, Keyword, WriteCss};
use nativeview_store::{
    prop_written, NodeStore, NvTable, ResourceId, RowPatchView, SemanticColorSlot, Word,
};
use nativeview_tables::interaction::conditional_patches;
use nativeview_tables::tables::{
    BackgroundFillRes, BackgroundFillView, BorderStyle, GridItem, GridLayout,
    Interaction, Layout, Scroll, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::css::borders::{
    FlatClipPlan, active_base_stripe, compute_flat_clip_plan, evaluate_patch_border_plan,
    has_custom_dash_border, load_box_borders, node_uses_layered_bg, resolve_node_borders_for_css,
    write_combined_box_shadow_css, write_layered_bg_fill_patch, write_patch_borders_and_stripe,
};
use crate::css::box_shape::{
    BoxShapeWebTier, classify_box_shape_web, node_border_shape_for, scalar_squircle_for,
    write_background_color,
};
use crate::css::paint::concentric_needs_shape_chrome;
use nativeview_tables::BoxShapeRes;
pub(crate) use fields::Patched;
use visual::{emit_border_decls, emit_visual_decls};

/// Base-style facts of the node a state/conditional patch applies to.
#[derive(Clone, Copy, Default)]
pub(crate) struct PatchNodeCtx<'a> {
    pub(crate) systems: Option<&'a crate::WebTableRegistry>,
    pub(crate) node_id: Option<nativeview_store::NodeId>,
    pub(crate) naming: crate::css::CssClassNaming,
    /// Horizontal padding composes with the inline-start inset (see `layout::emit_layout_decls`).
    pub(crate) composed_hpad: bool,
    /// The base border color lives in [`BORDER_COLOR_VAR`] (`CustomHybrid` shape, concentric
    /// continuous/shaped corners, or custom `DashPattern` border), so patches recolor the var
    /// instead of emitting concrete `border-color:` that would double-stroke SVG chrome.
    pub(crate) var_border_color: bool,
    /// The base has an authored [`BoxShapeWebTier::CustomHybrid`] `Visual::border_shape` that owns
    /// its corner geometry (never `true` for scalar squircles, concentric corners, or plain custom
    /// dash borders), so scalar `border_radius` patches are suppressed.
    pub(crate) shape_owns_radius: bool,
    /// The base has a [`BoxShapeWebTier::CustomHybrid`] `node_border_shape` (authored or scalar
    /// squircle) whose SVG chrome tracks `--nv-bs-bg` and `--nv-bs-vx`/`--nv-bs-vy`.
    pub(crate) custom_border_shape: bool,
    /// The base node has a custom `DashPattern` border stroked by SVG chrome.
    pub(crate) custom_dash: bool,
    /// The base has an explicit `Visual::clip_path`, which a patched shape never clears.
    pub(crate) clip_path: bool,
    /// The rule applies while the node itself has focus: a ring it draws replaces the browser's.
    pub(crate) focused: bool,
    /// Base flat-clipped isolated solid border plan (`mask == 0` when inactive).
    pub(crate) flat_clip: FlatClipPlan,
    /// `true` when base emits an active layout-neutral `EdgeStripe`.
    pub(crate) has_edge_stripe: bool,
    /// `true` when base uses layered `--nv-bg-img` (flat-clip, edge stripe, or rule introduces one).
    pub(crate) bg_layered: bool,
}

impl<'a> PatchNodeCtx<'a> {
    pub(crate) fn of(store: &NodeStore, id: nativeview_store::NodeId, composed_hpad: bool, naming: crate::css::CssClassNaming, systems: &'a crate::WebTableRegistry) -> Self {
        let vis = store.try_row::<Visual>(id);
        let box_shape_used = nativeview_tables::usage::box_shape_used();
        let bs = vis.and_then(|v| {
            box_shape_used.then(|| node_border_shape_for(store, Some(id), v)).flatten()
        });
        let authored_custom = box_shape_used
            && vis.is_some_and(|v| {
                !v.border_shape().is_none()
                    && bs.is_some_and(|s| classify_box_shape_web(s) == BoxShapeWebTier::CustomHybrid)
            });
        let scalar_custom =
            box_shape_used && vis.and_then(|v| scalar_squircle_for(store, Some(id), v)).is_some();
        let concentric_custom = nativeview_tables::usage::concentric_corners_used()
            && vis.is_some_and(concentric_needs_shape_chrome);
        let bb = nativeview_tables::usage::box_borders_used()
            .then(|| vis.and_then(|v| load_box_borders(store, v.box_borders())))
            .flatten();
        let custom_dash = vis.is_some_and(|v| has_custom_dash_border(v, bb.as_ref()));
        let flat_clip = vis.map_or(FlatClipPlan::default(), |v| {
            let resolved_ltr = resolve_node_borders_for_css(store, id, v, bb.as_ref(), false);
            compute_flat_clip_plan(v, bs, bb.as_ref(), &resolved_ltr)
        });
        let has_edge_stripe =
            active_base_stripe(bb.as_ref(), store.tokens().has_any_palette()).is_some();
        let bg_layered = node_uses_layered_bg(store, id, flat_clip, has_edge_stripe);
        Self {
            systems: Some(systems),
            node_id: Some(id),
            naming,
            composed_hpad,
            var_border_color: authored_custom || scalar_custom || concentric_custom || custom_dash,
            shape_owns_radius: authored_custom,
            custom_border_shape: authored_custom || scalar_custom,
            custom_dash,
            clip_path: box_shape_used && vis.is_some_and(|v| !v.clip_path().is_none()),
            focused: false,
            flat_clip,
            has_edge_stripe,
            bg_layered,
        }
    }
}

impl PatchNodeCtx<'_> {
    /// `true` if one of the rules of the node has a patch for which `says` holds.
    pub(crate) fn any_rule(&self, store: Option<&NodeStore>, says: impl Fn(RowPatchView<'_>) -> bool) -> bool {
        store.zip(self.node_id).is_some_and(|(s, id)| conditional_patches(s, id).any(says))
    }
}

/// `restored` if `below`, else `out` (see [`write_patch_decls_opts`]).
pub(crate) fn sink<'o>(below: bool, out: &'o mut String, restored: &'o mut String) -> &'o mut String {
    if below { restored } else { out }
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
    mask_image_id: Option<ResourceId>,
    clip_path_id: Option<ResourceId>,
    border_shape_id: Option<ResourceId>,
    box_borders_id: Option<ResourceId>,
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

fn emit_row_patch_decls(
    t: PatchedTables<'_>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
    restored: &mut String,
) {
    if t.has_l {
        let calc_tables = if nativeview_tables::usage::calc_exprs_used() {
            store.map_or(crate::css::CalcTables::EMPTY, |s| {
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
            })
        } else {
            crate::css::CalcTables::EMPTY
        };
        layout::emit_layout_decls(t.lw, t.lm, node.composed_hpad, calc_tables, out);
    }
    // Border-color routing and corner-radius ownership while the patch applies. Scalar squircles,
    // concentric corners, and plain custom-dash borders keep `border-radius` patchable while
    // routing `border-color` through `--nv-bs-bc`; only authored `CustomHybrid` `border_shape`
    // owns corner radii.
    let (var_color, shape_owns_radius, custom_border_shape) = if nativeview_tables::usage::box_shape_used()
        || nativeview_tables::usage::box_borders_used()
        || nativeview_tables::usage::concentric_corners_used()
    {
        match t.border_shape_id {
            Some(rid) if nativeview_tables::usage::box_shape_used() => {
                let custom = store
                    .filter(|_| !rid.is_none())
                    .and_then(|s| s.resource::<BoxShapeRes>(rid))
                    .is_some_and(|shape| classify_box_shape_web(shape) == BoxShapeWebTier::CustomHybrid);
                ((custom && node.var_border_color) || node.custom_dash, custom, custom)
            }
            _ => (node.var_border_color, node.shape_owns_radius, node.custom_border_shape),
        }
    } else {
        (false, false, false)
    };
    let base_vis = store.zip(node.node_id).and_then(|(s, nid)| s.try_row::<Visual>(nid));
    let patch_bb = if nativeview_tables::usage::box_borders_used() {
        store
            .zip(t.box_borders_id)
            .and_then(|(s, rid)| load_box_borders(s, rid))
    } else {
        None
    };
    let base_bb = store
        .zip(base_vis)
        .filter(|_| nativeview_tables::usage::box_borders_used())
        .and_then(|(s, v)| load_box_borders(s, v.box_borders()));
    let borders_cleared = patch_bb.is_none() && t.box_borders_id.is_some();
    let sides_cleared = borders_cleared && base_bb.is_some_and(|b| b.has_sides());
    let border_plan = evaluate_patch_border_plan(
        t.vw,
        t.vm,
        t.has_v,
        t.border_sem,
        t.border_shape_id,
        patch_bb.as_ref(),
        sides_cleared,
        store,
        node,
    );
    let patch_bg_fill = if nativeview_tables::usage::background_fill_used()
        && let (Some(store), Some(bg_id)) = (store, t.bg_fill_id)
        && !bg_id.is_none()
    {
        store.resource::<BackgroundFillRes>(bg_id)
    } else {
        None
    };
    let patch_has_gradient_fill = patch_bg_fill.as_ref().is_some_and(|f| {
        !matches!(f, BackgroundFillView::Solid(_) | BackgroundFillView::WideSolid(_))
    });
    if t.has_v || t.bg_sem.is_some() || t.border_sem.is_some() || t.outline_sem.is_some() {
        emit_border_decls(
            t.vw,
            t.vm,
            t.border_sem,
            var_color,
            border_plan.next_flat.is_active(),
            base_vis,
            base_bb.as_ref(),
            store,
            node,
            out,
            restored,
        );
        let defer_radius = t.has_v
            && super::paint::patch_owns_continuous_radius(
                t.vw,
                t.vm,
                t.border_shape_id.is_some(),
                shape_owns_radius,
                store,
                node,
            );
        emit_visual_decls(
            t.vw,
            t.vm,
            t.bg_sem,
            t.outline_sem,
            shape_owns_radius || defer_radius,
            custom_border_shape,
            node.bg_layered && !patch_has_gradient_fill,
            store,
            node,
            base_vis,
            out,
            restored,
        );
    }

    if let Some(ref fill) = patch_bg_fill {
        if node.bg_layered {
            write_layered_bg_fill_patch(fill, out);
        } else {
            crate::css::write_background_decl(fill, out);
        }
        if custom_border_shape {
            out.push_str(crate::css::box_shape::BG_COLOR_VAR);
            out.push(':');
            fill.write_css(out);
            out.push(';');
        }
    } else if nativeview_tables::usage::background_fill_used() && t.bg_fill_id.is_some_and(|id| id.is_none()) {
        out.push_str(if node.bg_layered { "--nv-bg-img:none;" } else { "background-image:none;" });
        // A fill is a `background` shorthand, which leaves no color below it.
        let under_fill = base_vis.is_some_and(|v| !v.background_fill().is_none())
            || node.any_rule(store, |rule| rule.get_res_id(Visual::BACKGROUND_FILL).is_some_and(|id| !id.is_none()));
        if t.bg_sem.is_none()
            && !prop_written(t.vm, Visual::BACKGROUND)
            && under_fill
            && let (Some(store), Some(id), Some(vis)) = (store, node.node_id, base_vis)
        {
            let colored = node.any_rule(Some(store), |rule| {
                rule.get_prop(Visual::BACKGROUND).is_some() || rule.get_semantic_color(Visual::BACKGROUND).is_some()
            });
            let out = sink(colored, out, restored);
            out.push_str("background-color:");
            write_background_color(store, id, vis, out);
            out.push(';');
            if custom_border_shape {
                out.push_str(crate::css::box_shape::BG_COLOR_VAR);
                out.push(':');
                write_background_color(store, id, vis, out);
                out.push(';');
            }
        }
    }
    super::paint::write_patch_corner_and_clip_css(
        t.has_v.then_some((t.vw, t.vm)),
        t.clip_path_id,
        t.border_shape_id,
        store,
        node,
        out,
        restored,
    );
    let scroll_wrote_mask = super::paint::write_patch_scroll_css(
        t.scw,
        t.scm,
        t.has_sc,
        t.has_v.then_some((t.vw, t.vm)),
        store,
        node.node_id,
        t.mask_image_id,
        out,
    );

    if t.has_t
        || t.text_sem.is_some()
        || t.font_family_id.is_some()
        || t.font_variations_id.is_some()
        || t.font_features_id.is_some()
        || t.list_marker_id.is_some()
        || t.text_overflow_token_id.is_some()
    {
        typography::emit_typography_decls(&t, store, node, out, restored);
    } else {
        typography::emit_line_clamp_decls(&t, store, node, out, restored);
    }

    if nativeview_tables::usage::grid_used() {
        grid::emit_grid_decls(&t, store, out);
    }

    if t.has_tf && nativeview_tables::usage::transform_used() {
        let tf = Transform2D::from_words(t.tfw);
        crate::css::write_transform_patch_decls(&tf, t.tfm, out);
    }

    if patch_bb.is_some()
        || sides_cleared
        || border_plan.prev_flat.is_active()
        || border_plan.next_flat.is_active()
    {
        write_patch_borders_and_stripe(
            &border_plan,
            t.vw,
            t.vm,
            t.has_v,
            t.border_sem,
            patch_bb.as_ref(),
            store,
            node,
            out,
            restored,
        );
    }
    if nativeview_tables::usage::box_borders_used() || nativeview_tables::usage::box_shadows_used() {
        let patch_has_ring = patch_bb.as_ref().is_some_and(|b| b.has_ring());
        let draws_ring = patch_bb.as_ref().is_some_and(|b| b.has_ring() && b.ring_width > 0.0);
        let ring_cleared = borders_cleared && base_bb.is_some_and(|b| b.has_ring());
        if t.box_shadows_id.is_some() || patch_has_ring || ring_cleared {
            let eff_bb = if patch_has_ring {
                let mut merged = base_bb.unwrap_or_default();
                if let Some(pb) = patch_bb {
                    merged.merge_from(&pb, false);
                }
                Some(merged)
            } else {
                base_bb.filter(|_| !borders_cleared)
            };
            let eff_shadows = t
                .box_shadows_id
                .or_else(|| base_vis.map(|v| v.box_shadows()).filter(|r| !r.is_none()));
            write_combined_box_shadow_css(eff_bb.as_ref(), eff_shadows, store, true, out);
            // Browsers outline a focused element by themselves, so it would have two rings. Forced
            // colors drop box shadows and set the outline again (`!important`).
            let outlined = t.outline_sem.is_some()
                || prop_written(t.vm, Visual::OUTLINE_WIDTH)
                || prop_written(t.vm, Visual::OUTLINE_STYLE)
                || prop_written(t.vm, Visual::OUTLINE_COLOR)
                || base_vis.is_some_and(|v| v.outline_width() > 0.0 && v.outline_style() != BorderStyle::None);
            if node.focused && draws_ring && !outlined {
                out.push_str("outline:none;");
            }
        }
    }

    if let Some(store) = store {
        if nativeview_tables::usage::filter_used() {
            use crate::css::filter::{write_filter_res_decl, FilterProperty};
            if let Some(id) = t.filter_id {
                write_filter_res_decl(store, FilterProperty::Filter, id, true, out);
            }
            if let Some(id) = t.backdrop_filter_id {
                write_filter_res_decl(store, FilterProperty::Backdrop, id, true, out);
            }
        }
        if nativeview_tables::usage::mask_image_used()
            && let Some(id) = t.mask_image_id
        {
            super::paint::write_patch_mask_css(
                store,
                node.node_id,
                id,
                scroll_wrote_mask,
                out,
            );
        }
    }

    if t.has_i {
        let interaction = Patched::<Interaction>::over(t.iw, t.im, store, node.node_id);
        if let Some(cursor) = interaction.written(Interaction::CURSOR) {
            write_decl("cursor:", cursor.keyword(), out);
        }
        crate::css::paint::write_patch_pointer_css(&interaction, out);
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
    write_patch_decls_opts(patch, store, false, PatchNodeCtx::default(), out, &mut String::new());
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
    write_patch_decls_opts(patch, store, node_is_contents, PatchNodeCtx::default(), out, &mut String::new());
}

/// The declarations of `patch` in a rule of `node`.
///
/// Some say what the patch sets, others give back what the node itself has or complete a line
/// clamp. Where another rule of the node says something else about the latter, they go to
/// `restored`, for a rule below all the others, so they never stand above what somebody wrote.
/// Without a node that stays empty.
pub(crate) fn write_patch_decls_opts(
    patch: RowPatchView<'_>,
    store: Option<&NodeStore>,
    omit_display: bool,
    node: PatchNodeCtx<'_>,
    out: &mut String,
    restored: &mut String,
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

    let has_palette = nativeview_tables::usage::token_palette_used()
        && store.is_some_and(|s| s.tokens().has_any_palette());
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
            mask_image_id: patch.get_res_id(Visual::MASK_IMAGE),
            clip_path_id: patch.get_res_id(Visual::CLIP_PATH),
            border_shape_id: patch.get_res_id(Visual::BORDER_SHAPE),
            box_borders_id: patch.get_res_id(Visual::BOX_BORDERS),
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
        restored,
    );
    if let (Some(store), Some(systems)) = (store, node.systems) {
        systems.write_patch_css(store, node.node_id, node.naming, patch, out);
    }
}
