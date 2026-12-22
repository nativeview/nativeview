//! Web CSS emission for [`BorderStyle`], [`CornerShapeKind`], per-side [`BoxBorders`] (including
//! RTL-aware logical `border-inline-start/end-*` and semantic `var(--nv-*)` colors), and
//! decoupled focus rings via multi-layer CSS `box-shadow` (never colliding with `outline`).

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeStore, ResourceId, SemanticColorSlot};
use nativeview_tables::tables::{
    BorderStyle, BoxBorders, BoxBordersView, BoxShadows, CornerShapeKind, SEM_SLOT_RING,
    SEM_SLOT_RING_OFFSET,
};

use crate::css::tokens::write_semantic_color_var;
use crate::css::WriteCss;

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
fn write_slot_or_rgba(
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
/// declarations for a [`BoxBorders`] payload.
pub(crate) fn write_box_borders_sides_css(
    bb: &BoxBorders,
    inherited_style: BorderStyle,
    has_palette: bool,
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
        let bit = 1u8 << idx;
        let has_w = (bb.side_width_mask & bit) != 0;
        let has_c = (bb.side_color_mask & bit) != 0;
        let has_s = (bb.side_style_mask & bit) != 0;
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
        if has_c {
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
    let ring_color = if (bb.ring_flags & nativeview_abi::NV_BOX_BORDERS_FLAG_RING_COLOR) != 0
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
    pub(crate) restore_border_color: bool,
}

impl ShapePatchCtx {
    pub(crate) fn new(
        visual: Option<(&[nativeview_store::Word], &[u32])>,
        clip_patched: bool,
        node: crate::patch_css::PatchNodeCtx<'_>,
    ) -> Self {
        use nativeview_tables::tables::Visual;
        let vm = visual.map(|(_, m)| m);
        let written = |f: fn(&[u32]) -> bool| vm.is_some_and(f);
        let corners_logical = visual.is_some_and(|(w, m)| {
            nativeview_store::prop_written(m, Visual::CORNERS_LOGICAL)
                && Visual::CORNERS_LOGICAL.get(w)
        });
        Self {
            owns_clip_path: !clip_patched && !node.clip_path,
            radius_patched: written(|m| nativeview_store::prop_written(m, Visual::BORDER_RADIUS)),
            corner_shape_patched: written(|m| nativeview_store::prop_written(m, Visual::CORNER_SHAPE)),
            corners_logical,
            restore_border_color: node.custom_border_shape
                && !written(|m| nativeview_store::prop_written(m, Visual::BORDER_COLOR)),
        }
    }
}

pub(crate) fn write_border_shape_patch_decls(
    shape: Option<nativeview_tables::BoxShapeView<'_>>,
    ctx: ShapePatchCtx,
    out: &mut String,
) {
    use crate::css::box_shape::{
        classify_box_shape_web, write_border_shape_node_decls, write_css_border_shape_opts,
        BoxShapeWebTier,
    };
    let tier = shape.map_or(BoxShapeWebTier::None, classify_box_shape_web);
    match (shape, tier) {
        (Some(s), BoxShapeWebTier::CustomHybrid) => {
            write_border_shape_node_decls(s, ctx.owns_clip_path, ctx.corners_logical, out);
            return;
        }
        (Some(s), BoxShapeWebTier::NativeCssOnly) => {
            write_css_border_shape_opts(s, ctx.corners_logical, out);
            out.push_str("border-shape:none;");
            if !ctx.corner_shape_patched {
                out.push_str("corner-shape:round;");
            }
        }
        _ => {
            out.push_str("border-shape:none;");
            if !ctx.corner_shape_patched {
                out.push_str("corner-shape:round;");
            }
            if !ctx.radius_patched {
                out.push_str("border-radius:0px;");
            }
        }
    }
    if ctx.owns_clip_path {
        out.push_str("clip-path:none;");
    }
    if ctx.restore_border_color {
        out.push_str("border-color:var(--nv-bs-bc);");
    }
}
