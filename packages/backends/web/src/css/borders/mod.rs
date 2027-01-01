//! Web CSS emission for [`BorderStyle`], [`CornerShapeKind`], per-side [`BoxBorders`] (including
//! RTL-aware logical `border-inline-start/end-*` and semantic `var(--nv-*)` colors), flat-clipped
//! isolated rounded borders, layout-neutral [`EdgeStripe`]s, and decoupled focus rings via
//! multi-layer CSS `box-shadow` (never colliding with `outline`).

mod flat_clip;
mod patch;

#[cfg(target_arch = "wasm32")]
pub(crate) use flat_clip::has_rounded_or_shaped_corners;
pub(crate) use flat_clip::{
    FlatClipPlan, active_base_stripe, compute_flat_clip_plan, flat_side_css_prop, has_non_flat_border_side,
    is_stripe_clear_or_invisible, node_uses_layered_bg, resolve_node_borders_for_css,
    write_visual_bg_and_borders_css,
};
pub(crate) use patch::{
    evaluate_patch_border_plan, write_layered_bg_fill_patch, write_patch_borders_and_stripe,
};

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, NodeStore, ResourceId, Rgba, RowPatchView, SemanticColorSlot};
use nativeview_tables::tables::{
    BorderStyle, BoxBorders, BoxBordersView, BoxShadows, CornerShapeKind, Layout, Position, Visual,
    VisualRef, SEM_SLOT_RING, SEM_SLOT_RING_OFFSET,
};

use crate::caps::WebCap;
use crate::css::box_shape::{
    native_border_supports_condition, node_border_shape_for, write_border_color, BORDER_COLOR_VAR,
};
use crate::css::resolved_style::ResolvedNodeStyle;
use crate::css::tokens::write_semantic_color_var;
use crate::css::{format_plugin_class, CssClassNaming, WriteCss};
use crate::patch_css::sink;

/// CSS keyword for [`BorderStyle`].
#[inline]
pub(crate) const fn border_style_keyword(style: BorderStyle) -> &'static str {
    match style {
        BorderStyle::Solid => "solid",
        BorderStyle::Dashed => "dashed",
        BorderStyle::Dotted => "dotted",
        BorderStyle::Double => "double",
        BorderStyle::None => "none",
    }
}

/// CSS `corner-shape` keyword for [`CornerShapeKind`].
#[inline]
pub(crate) const fn corner_shape_keyword(kind: CornerShapeKind) -> &'static str {
    match kind {
        CornerShapeKind::Round => "round",
        CornerShapeKind::Squircle => "squircle",
        CornerShapeKind::Bevel => "bevel",
        CornerShapeKind::Scoop => "scoop",
        CornerShapeKind::Notch => "notch",
        CornerShapeKind::Square => "square",
    }
}

#[inline]
pub(crate) fn write_slot_or_rgba(
    slot: SemanticColorSlot,
    rgba: nativeview_store::Rgba,
    has_palette: bool,
    out: &mut String,
) {
    if has_palette && slot.is_some() {
        let _ = write_semantic_color_var(slot, out);
    } else {
        ColorRgba::from(rgba).write_css(out);
    }
}

/// Emits per-side `border-{top,right,bottom,left,inline-start,inline-end}-{width,style,color}`
/// declarations for a [`BoxBorders`] payload. Sides set in `skip_sides_mask` are omitted (owned by
/// flat-clipped border emission). When `suppress_colors` is `true` (custom SVG `DashPattern`
/// border), concrete `border-*-color:` declarations are omitted so native CSS dashes never
/// double-stroke under the SVG overlay.
pub(crate) fn write_box_borders_sides_css(
    bb: &BoxBorders,
    inherited_style: BorderStyle,
    has_palette: bool,
    suppress_colors: bool,
    skip_sides_mask: u8,
    out: &mut String,
) {
    if !bb.has_sides() {
        return;
    }
    let names = if bb.logical_inline {
        ["border-top", "border-inline-end", "border-bottom", "border-inline-start"]
    } else {
        ["border-top", "border-right", "border-bottom", "border-left"]
    };
    for (idx, prop) in names.iter().enumerate() {
        if (skip_sides_mask & (1u8 << idx)) != 0 {
            continue;
        }
        let has_w = bb.side_width_mask.has_side(idx);
        let has_c = bb.side_color_mask.has_side(idx);
        let has_s = bb.side_style_mask.has_side(idx);
        if !has_w && !has_c && !has_s {
            continue;
        }
        if has_w {
            out.push_str(prop);
            out.push_str("-width:");
            crate::css::write_px(bb.widths[idx].max(0.0), out);
            out.push(';');
            // CSS initial `border-*-style` is `none`, so an explicit positive width needs a
            // non-none style declaration unless `side_style_mask` sets one right below.
            if !has_s && bb.widths[idx] > 0.0 && inherited_style != BorderStyle::None {
                out.push_str(prop);
                out.push_str("-style:");
                out.push_str(border_style_keyword(inherited_style));
                out.push(';');
            }
        }
        if has_s {
            out.push_str(prop);
            out.push_str("-style:");
            out.push_str(border_style_keyword(bb.styles[idx]));
            out.push(';');
        }
        if has_c && !suppress_colors {
            out.push_str(prop);
            out.push_str("-color:");
            write_slot_or_rgba(bb.semantic_slots[idx], bb.colors[idx], has_palette, out);
            out.push(';');
        }
    }
}

/// Emits multi-layer CSS `box-shadow` layers representing a decoupled focus ring (plus optional
/// `ring-offset` band and `ring-inset`), returning `true` if at least one shadow layer was written.
pub(crate) fn write_ring_box_shadow_layers(
    bb: &BoxBorders,
    has_palette: bool,
    out: &mut String,
) -> bool {
    if !bb.has_ring() || !bb.ring_width.is_finite() || bb.ring_width <= 0.0 {
        return false;
    }
    let inset_prefix = if bb.ring_inset { "inset " } else { "" };
    let offset = if bb.ring_offset_width.is_finite() && bb.ring_offset_width > 0.0 {
        bb.ring_offset_width
    } else {
        0.0
    };
    let mut wrote = false;
    if offset > 0.0 {
        out.push_str(inset_prefix);
        out.push_str("0 0 0 ");
        crate::css::write_px(offset, out);
        out.push(' ');
        let off_slot = bb.semantic_slots[SEM_SLOT_RING_OFFSET];
        if has_palette && off_slot.is_some() {
            let _ = write_semantic_color_var(off_slot, out);
        } else if bb.ring_offset_color.a() > 0 {
            ColorRgba::from(bb.ring_offset_color).write_css(out);
        } else if has_palette {
            out.push_str("var(--nv-background,#fff)");
        } else {
            out.push_str("#fff");
        }
        wrote = true;
    }
    if wrote {
        out.push(',');
    }
    out.push_str(inset_prefix);
    out.push_str("0 0 0 ");
    crate::css::write_px(offset + bb.ring_width, out);
    out.push(' ');
    let ring_slot = bb.semantic_slots[SEM_SLOT_RING];
    let ring_color = if bb.ring_flags.intersects_bits(nativeview_abi::NV_BOX_BORDERS_FLAG_RING_COLOR)
        || ring_slot.is_some()
    {
        bb.ring_color
    } else {
        BoxBorders::DEFAULT_RING_COLOR
    };
    write_slot_or_rgba(ring_slot, ring_color, has_palette, out);
    true
}

/// Emits combined `box-shadow:<ring_layers>,<shadows>;` declaration when either a decoupled focus
/// ring or regular `Visual::box_shadows` is present.
pub(crate) fn write_combined_box_shadow_css(
    ring_bb: Option<&BoxBorders>,
    shadows_rid: Option<ResourceId>,
    store: Option<&NodeStore>,
    explicit_clear: bool,
    out: &mut String,
) {
    let has_palette = store.is_some_and(|s| s.tokens().has_any_palette());
    let shadows = shadows_rid
        .filter(|r| !r.is_none())
        .and_then(|r| store.and_then(|s| s.resource::<BoxShadows>(r)))
        .filter(|s| !s.is_empty());
    let has_ring = ring_bb.is_some_and(|bb| bb.has_ring() && bb.ring_width > 0.0);

    if !has_ring && shadows.is_none() {
        if explicit_clear {
            out.push_str("box-shadow:none;");
        }
        return;
    }
    out.push_str("box-shadow:");
    let mut need_comma = false;
    if let Some(bb) = ring_bb
        && write_ring_box_shadow_layers(bb, has_palette, out)
    {
        need_comma = true;
    }
    if let Some(sh) = shadows {
        if need_comma {
            out.push(',');
        }
        crate::css::write_box_shadows(sh.iter(), out);
    }
    out.push(';');
}

/// Resolves the effective `(width, style)` of a custom [`nativeview_tables::tables::DashPattern`]
/// border stroke from either scalar `Visual::border_width` or per-side [`BoxBorders`], returning
/// `None` when no dashed/dotted stroke with custom dash is active.
#[inline]
pub(crate) fn effective_dash_border(
    v: VisualRef<'_>,
    bb: Option<&BoxBorders>,
) -> Option<(f32, BorderStyle)> {
    let b = bb.filter(|b| b.dash.is_some())?;
    let scalar_w = v.border_width();
    let scalar_s = v.border_style();
    if scalar_w.is_finite()
        && scalar_w > 0.0
        && matches!(scalar_s, BorderStyle::Dashed | BorderStyle::Dotted)
    {
        return Some((scalar_w, scalar_s));
    }
    if !b.has_sides() {
        return None;
    }
    for idx in 0..4 {
        let sw = if b.side_width_mask.has_side(idx) { b.widths[idx] } else { scalar_w };
        let ss = if b.side_style_mask.has_side(idx) { b.styles[idx] } else { scalar_s };
        if sw.is_finite() && sw > 0.0 && matches!(ss, BorderStyle::Dashed | BorderStyle::Dotted) {
            return Some((sw, ss));
        }
    }
    None
}

/// Returns `true` when `v` + `bb` configure a custom [`nativeview_tables::tables::DashPattern`]
/// border stroke (scalar or per-side `BoxBorders`) that cannot be expressed by native CSS
/// `border-style: dashed|dotted`.
#[inline]
pub(crate) fn has_custom_dash_border(v: VisualRef<'_>, bb: Option<&BoxBorders>) -> bool {
    effective_dash_border(v, bb).is_some()
}

/// Returns `true` when `rid` resolves to a [`BoxShadows`] list containing at least one visible
/// `inset` shadow layer.
#[inline]
pub(crate) fn has_inset_box_shadow(store: &NodeStore, rid: ResourceId) -> bool {
    !rid.is_none()
        && store
            .resource::<BoxShadows>(rid)
            .is_some_and(|sh| sh.iter().any(|s| s.inset && s.color.a() > 0))
}

/// Emits `box-shadow:...;` containing only focus-ring layers and non-inset shadows (`none` when
/// every shadow layer was inset), used under `@supports not (corner-shape: ...)` on Safari/Firefox
/// while `BoxShapeOverlayManager` paints curved SVG `<filter>` inset shadows.
pub(crate) fn write_non_inset_box_shadow_css(
    ring_bb: Option<&BoxBorders>,
    shadows_rid: ResourceId,
    store: &NodeStore,
    out: &mut String,
) {
    let has_palette = store.tokens().has_any_palette();
    let has_ring = ring_bb.is_some_and(|bb| bb.has_ring() && bb.ring_width > 0.0);
    let shadows = (!shadows_rid.is_none())
        .then(|| store.resource::<BoxShadows>(shadows_rid))
        .flatten();
    let has_outer = shadows.is_some_and(|sh| sh.iter().any(|s| !s.inset));
    if !has_ring && !has_outer {
        out.push_str("box-shadow:none;");
        return;
    }
    out.push_str("box-shadow:");
    let mut need_comma = false;
    if let Some(bb) = ring_bb
        && write_ring_box_shadow_layers(bb, has_palette, out)
    {
        need_comma = true;
    }
    if let Some(sh) = shadows {
        for s in sh.iter().filter(|s| !s.inset) {
            if need_comma {
                out.push_str(", ");
            }
            s.write_css(out);
            need_comma = true;
        }
    }
    out.push(';');
}

/// Decodes a `Visual::box_borders` [`ResourceId`] from `store` into an owned stack [`BoxBorders`].
#[inline]
pub(crate) fn load_box_borders(store: &NodeStore, rid: ResourceId) -> Option<BoxBorders> {
    if rid.is_none() {
        return None;
    }
    store
        .resource::<BoxBorders>(rid)
        .map(|v: BoxBordersView<'_>| v.to_owned())
}

/// What a state/conditional patch staging `Visual::border_shape` must leave to other decls.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShapePatchCtx {
    pub(crate) owns_clip_path: bool,
    pub(crate) radius_patched: bool,
    pub(crate) corner_shape_patched: bool,
    pub(crate) corners_logical: bool,
    /// The radius of the node without a shape.
    pub(crate) own_radius: f32,
    pub(crate) restore_border_color: bool,
}

impl ShapePatchCtx {
    pub(crate) fn new(
        visual: Option<(&[nativeview_store::Word], &[u32])>,
        clip_patched: bool,
        corners_logical: bool,
        own_radius: f32,
        node: crate::patch_css::PatchNodeCtx<'_>,
    ) -> Self {
        use nativeview_tables::tables::Visual;
        let vm = visual.map(|(_, m)| m);
        let written = |f: fn(&[u32]) -> bool| vm.is_some_and(f);
        Self {
            owns_clip_path: !clip_patched && !node.clip_path,
            radius_patched: written(|m| nativeview_store::prop_written(m, Visual::BORDER_RADIUS)),
            corner_shape_patched: written(|m| nativeview_store::prop_written(m, Visual::CORNER_SHAPE)),
            corners_logical,
            own_radius,
            restore_border_color: node.var_border_color
                && !node.custom_dash
                && !node.flat_clip.is_active()
                && !written(|m| nativeview_store::prop_written(m, Visual::BORDER_COLOR)),
        }
    }
}

pub(crate) fn write_border_shape_patch_decls(
    shape: Option<nativeview_tables::BoxShapeView<'_>>,
    ctx: ShapePatchCtx,
    any_rule: impl Fn(&dyn Fn(RowPatchView<'_>) -> bool) -> bool,
    out: &mut String,
    restored: &mut String,
) {
    // What comes from the node stays below the rules that say something about it.
    let round = |out: &mut String, restored: &mut String| {
        if !ctx.corner_shape_patched {
            let said = any_rule(&|rule| {
                rule.get_prop(Visual::CORNER_SHAPE).is_some() || rule.get_prop(Visual::CORNER_CURVE).is_some()
            });
            sink(said, out, restored).push_str("corner-shape:round;");
        }
    };
    use crate::css::box_shape::{
        classify_box_shape_web, write_border_shape_node_decls, write_css_border_shape_opts,
        BoxShapeWebTier,
    };
    let clipped = any_rule(&|rule| rule.get_res_id(Visual::CLIP_PATH).is_some());
    let tier = shape.map_or(BoxShapeWebTier::None, classify_box_shape_web);
    match (shape, tier) {
        (Some(s), BoxShapeWebTier::CustomHybrid) => {
            write_border_shape_node_decls(s, ctx.owns_clip_path && !clipped, ctx.corners_logical, false, out);
            if ctx.owns_clip_path && clipped {
                crate::css::box_shape::write_clip_path_decl(s, restored);
            }
            return;
        }
        (Some(s), BoxShapeWebTier::NativeCssOnly) => {
            write_css_border_shape_opts(s, ctx.corners_logical, out);
            out.push_str("border-shape:none;");
            round(out, restored);
        }
        _ => {
            out.push_str("border-shape:none;");
            round(out, restored);
            if !ctx.radius_patched {
                let said = any_rule(&|rule| {
                    rule.get_prop(Visual::BORDER_RADIUS).is_some()
                        || rule.get_prop(Visual::CORNER_SHAPE) == Some(CornerShapeKind::Square)
                });
                let out = sink(said, out, restored);
                out.push_str("border-radius:");
                crate::css::write_calc_px(ctx.own_radius, out);
                out.push(';');
            }
        }
    }
    if ctx.owns_clip_path {
        sink(clipped, out, restored).push_str("clip-path:none;");
    }
    if ctx.restore_border_color {
        let said = any_rule(&|rule| rule.get_prop(Visual::BORDER_COLOR).is_some());
        sink(said, out, restored).push_str("border-color:var(--nv-bs-bc);");
    }
}

/// Declarations of a custom-shaped node in browsers without native shape support.
const FALLBACK_DECLS: &str = "border-radius:0px;";

/// Pushes the `@supports` native upgrade rule (and its `@supports not` fallback rule) in
/// `@layer nv-s` for a [`crate::css::box_shape::BoxShapeWebTier::CustomHybrid`] node.
///
/// Uses non-inheriting custom properties (`--nv-bs-eff-bc` and `--nv-bs-eff-clip`) so native
/// border and clip-path upgrades continue to win even when a churning node's structural CSS falls
/// back to inline `style="..."` in WASM. Never enables `--nv-bs-eff-bc` when every visible border
/// side is flat-clipped (so native Chrome squircle paints only the flat gradient).
pub(crate) fn push_border_shape_supports_rule(
    store: &NodeStore,
    id: NodeId,
    naming: CssClassNaming,
    allow_new: bool,
    has_rule: &impl Fn(&str) -> bool,
    out: &mut ResolvedNodeStyle,
) {
    let Some(vis) = store.try_row::<Visual>(id) else { return };
    let bs = node_border_shape_for(store, Some(id), vis);
    let Some(cond) = bs
        .and_then(native_border_supports_condition)
        .and_then(WebCap::css_condition)
    else {
        return;
    };
    let bb = load_box_borders(store, vis.box_borders());
    let has_custom_dash = has_custom_dash_border(vis, bb.as_ref());
    let has_inset_shadow = has_inset_box_shadow(store, vis.box_shadows());
    let resolved_ltr = resolve_node_borders_for_css(store, id, vis, bb.as_ref(), false);
    let flat_clip = compute_flat_clip_plan(vis, bs, bb.as_ref(), &resolved_ltr);
    let has_non_flat = has_non_flat_border_side(&resolved_ltr, flat_clip);
    let side_color_mask = bb.as_ref().map_or(0, |b| b.side_color_mask.bits());
    let has_sem_bc = store.tokens().has_any_palette()
        && store
            .semantic_color_bindings(id)
            .is_some_and(|b| b.border_color.is_some());
    let has_base_bc = vis.border_color() != Rgba::TRANSPARENT || has_sem_bc;

    let mut decls = String::new();
    if !has_custom_dash
        && (!flat_clip.is_active() || has_non_flat)
        && (side_color_mask == 0 || vis.border_width() > 0.0 || has_base_bc)
    {
        decls.push_str("--nv-bs-eff-bc:var(--nv-bs-bc);");
    }
    if vis.clip_path().is_none() {
        decls.push_str("--nv-bs-eff-clip:none;");
    }
    if !decls.is_empty() {
        let cls = format_plugin_class(naming, "nv-bs-", &[cond.as_bytes(), b"\0", decls.as_bytes()]);
        if allow_new || has_rule(&cls) {
            out.push_supports_class_rule(cls, cond, decls);
        }
    }
    let mut fb_decls = String::new();
    if vis.clip_path().is_none() {
        fb_decls.push_str(FALLBACK_DECLS);
    }
    if has_inset_shadow {
        write_non_inset_box_shadow_css(bb.as_ref(), vis.box_shadows(), store, &mut fb_decls);
    }
    if !fb_decls.is_empty() {
        let fallback = format!("not {cond}");
        let cls =
            format_plugin_class(naming, "nv-bsf-", &[fallback.as_bytes(), b"\0", fb_decls.as_bytes()]);
        if allow_new || has_rule(&cls) {
            out.push_supports_class_rule(cls, &fallback, fb_decls);
        }
    }
}

/// Writes `--nv-bs-bc:<color>;` and, for a `position: static` node needing an SVG chrome overlay
/// (border, custom dash, edge stripe, or inset shadow), the `position:relative;` it anchors to.
pub(crate) fn write_custom_border_decls(
    store: &NodeStore,
    id: NodeId,
    v: VisualRef<'_>,
    bb: Option<&BoxBorders>,
    has_custom_dash: bool,
    out: &mut String,
) {
    out.push_str(BORDER_COLOR_VAR);
    out.push(':');
    let has_sem_bc = store.tokens().has_any_palette()
        && store
            .semantic_color_bindings(id)
            .is_some_and(|b| b.border_color.is_some());
    if !has_sem_bc
        && v.border_color() == Rgba::TRANSPARENT
        && let Some(b) = bb.filter(|b| !b.side_color_mask.is_empty())
    {
        let idx = (0..4).find(|&i| b.side_color_mask.has_side(i)).unwrap_or(0);
        write_slot_or_rgba(
            b.semantic_slots[idx],
            b.colors[idx],
            store.tokens().has_any_palette(),
            out,
        );
    } else {
        write_border_color(store, id, v, out);
    }
    out.push(';');
    let is_static = store
        .try_row::<Layout>(id)
        .is_none_or(|l| l.position() == Position::Static);
    let has_side_width = bb.is_some_and(|b| (0..4).any(|i| b.side_width_mask.has_side(i) && b.widths[i] > 0.0));
    let has_stripe = bb.is_some_and(|b| {
        b.stripe
            .is_some_and(|s| !is_stripe_clear_or_invisible(s, store.tokens().has_any_palette()))
    });
    if is_static
        && (v.border_width() > 0.0
            || has_custom_dash
            || has_side_width
            || has_stripe
            || has_inset_box_shadow(store, v.box_shadows()))
    {
        out.push_str("position:relative;");
    }
}
