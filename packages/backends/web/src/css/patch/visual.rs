//! Patched `Visual` scalar, border, and outline CSS declaration emission.

use nativeview_abi::num::write_i64;
use nativeview_abi::ColorRgba;
use nativeview_store::{prop_written, NodeId, NodeStore, SemanticColorSlot, Word};
use nativeview_tables::interaction::conditional_patches;
use nativeview_tables::tables::{
    BorderStyle, BoxBorders, CornerRadiusMode, CornerShapeKind, Isolation, Overflow, Visual, VisualRef,
};

use super::{sink, PatchNodeCtx, Patched};
use crate::css::borders::{border_style_keyword, flat_side_css_prop};
use crate::css::box_shape::{BG_COLOR_VAR, BORDER_COLOR_VAR};
use crate::css::tokens::write_semantic_color_var;
use crate::css::{canonical_f32, write_compact_num, write_decl, Keyword, WriteCss};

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

/// `true` if a patch gives an outline a style and neither the node nor one of its rules gives it a
/// width. CSS would take `medium`. (A border has no width in the base layer, but an outline
/// there would take away the focus ring of the browser.)
fn outline_has_no_width(store: Option<&NodeStore>, node: Option<NodeId>, base: Option<VisualRef<'_>>) -> bool {
    base.is_none_or(|v| v.outline_width() <= 0.0)
        && store.zip(node).is_some_and(|(s, id)| {
            !conditional_patches(s, id).any(|patch| patch.get_prop(Visual::OUTLINE_WIDTH).is_some())
        })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_border_decls(
    vw: &[Word],
    vm: &[u32],
    border_sem: Option<SemanticColorSlot>,
    var_color: bool,
    suppress_color: bool,
    base: Option<VisualRef<'_>>,
    base_sides: Option<&BoxBorders>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
    restored: &mut String,
) {
    let mut style = prop_written(vm, Visual::BORDER_STYLE).then(|| Visual::BORDER_STYLE.get(vw));
    let width = prop_written(vm, Visual::BORDER_WIDTH)
        .then(|| canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0));
    let color = if suppress_color {
        None
    } else {
        border_sem.map(PatchColor::Semantic).or_else(|| {
            prop_written(vm, Visual::BORDER_COLOR)
                .then(|| PatchColor::Concrete(ColorRgba::from(Visual::BORDER_COLOR.get(vw))))
        })
    };
    // A solid line is the default, so a node without a border does not declare it, and its element
    // can have another style in the base layer (`table`) or in the browser (`hr`, a slider).
    if width.is_some()
        && style.is_none()
        && base.is_none_or(|v| v.border_width() <= 0.0 && v.border_style() == BorderStyle::Solid)
    {
        let styled = base_sides.filter(|sides| !sides.side_style_mask.is_empty());
        let said = node.any_rule(store, |rule| {
            rule.get_prop(Visual::BORDER_STYLE).is_some()
                || rule.get_res_id(Visual::BOX_BORDERS).is_some_and(|id| !id.is_none())
        });
        if let (None, false) = (styled, said) {
            style = Some(BorderStyle::Solid);
        } else {
            let out = sink(said, out, restored);
            for side in (0..4).filter(|&side| !styled.is_some_and(|sides| sides.side_style_mask.has_side(side))) {
                out.push_str(flat_side_css_prop(side, styled.is_some_and(|sides| sides.logical_inline)));
                out.push_str("-style:solid;");
            }
        }
    }
    // Only what the patch says: the rest stays with the node and its other rules.
    if let (false, Some(w), Some(s), Some(c)) = (var_color, width, style, color) {
        out.push_str("border:");
        crate::css::write_px(w, out);
        out.push(' ');
        out.push_str(border_style_keyword(s));
        out.push(' ');
        c.write_css(out);
        out.push(';');
        return;
    }
    if let Some(s) = style {
        out.push_str("border-style:");
        out.push_str(border_style_keyword(s));
        out.push(';');
    }
    if let Some(w) = width {
        out.push_str("border-width:");
        crate::css::write_px(w, out);
        out.push(';');
    }
    if let Some(c) = color {
        out.push_str(if var_color { BORDER_COLOR_VAR } else { "border-color" });
        out.push(':');
        c.write_css(out);
        out.push(';');
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_visual_decls(
    vw: &[Word],
    vm: &[u32],
    bg_sem: Option<SemanticColorSlot>,
    outline_sem: Option<SemanticColorSlot>,
    shape_owns_radius: bool,
    custom_border_shape: bool,
    clear_layered_bg_img: bool,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    base: Option<VisualRef<'_>>,
    out: &mut String,
    restored: &mut String,
) {
    if let Some(slot) = bg_sem {
        if clear_layered_bg_img {
            out.push_str("--nv-bg-img:none;");
        }
        out.push_str("background-color:");
        let _ = write_semantic_color_var(slot, out);
        out.push(';');
        if custom_border_shape {
            out.push_str(BG_COLOR_VAR);
            out.push(':');
            let _ = write_semantic_color_var(slot, out);
            out.push(';');
        }
    } else if prop_written(vm, Visual::BACKGROUND) {
        if clear_layered_bg_img {
            out.push_str("--nv-bg-img:none;");
        }
        let color = ColorRgba::from(Visual::BACKGROUND.get(vw));
        out.push_str("background-color:");
        color.write_css(out);
        out.push(';');
        if custom_border_shape {
            out.push_str(BG_COLOR_VAR);
            out.push(':');
            color.write_css(out);
            out.push(';');
        }
    }
    if !shape_owns_radius {
        let corners = Patched::<Visual>::over(vw, vm, store, node.node_id);
        let radius_written = prop_written(vm, Visual::BORDER_RADIUS);
        let square = CornerShapeKind::Square;
        // A node stays square unless a rule rounds it. That can be another one than this.
        let shows = if prop_written(vm, Visual::CORNER_SHAPE) {
            Visual::CORNER_SHAPE.get(vw) != square
        } else {
            !crate::css::paint::stays_square(vm, store, node)
        };
        let rounds = prop_written(vm, Visual::CORNER_SHAPE) && corners.base(Visual::CORNER_SHAPE) == Some(square);
        let concentric = nativeview_tables::usage::concentric_corners_used()
            && (radius_written || rounds || prop_written(vm, Visual::CORNER_RADIUS_MODE))
            && corners.effective(Visual::CORNER_RADIUS_MODE) == CornerRadiusMode::Concentric
            && shows;
        if radius_written {
            let radius = Visual::BORDER_RADIUS.get(vw);
            crate::css::paint::write_rule_radius_var(store, node, radius, out);
        }
        let below = crate::css::paint::radius_goes_below(vw, vm, store, node);
        if concentric {
            let radius = corners.effective(Visual::BORDER_RADIUS).max(0.0);
            let least = |out: &mut String| {
                if radius_written {
                    crate::css::write_calc_px(radius, out);
                } else {
                    crate::css::paint::write_own_radius(store, node, radius, out);
                }
            };
            let out = sink(below, out, restored);
            crate::css::paint::write_concentric_radius_decl(store, node.node_id, least, out);
        } else if radius_written && shows {
            let out = sink(below, out, restored);
            out.push_str("border-radius:");
            crate::css::write_px(canonical_f32(Visual::BORDER_RADIUS.get(vw)).max(0.0), out);
            out.push(';');
        }
    }
    let o_style = prop_written(vm, Visual::OUTLINE_STYLE).then(|| Visual::OUTLINE_STYLE.get(vw));
    let o_width = prop_written(vm, Visual::OUTLINE_WIDTH)
        .then(|| canonical_f32(Visual::OUTLINE_WIDTH.get(vw)).max(0.0))
        .or_else(|| (o_style.is_some() && outline_has_no_width(store, node.node_id, base)).then_some(0.0));
    let outline_color = outline_sem.map(PatchColor::Semantic).or_else(|| {
        prop_written(vm, Visual::OUTLINE_COLOR)
            .then(|| PatchColor::Concrete(ColorRgba::from(Visual::OUTLINE_COLOR.get(vw))))
    });
    if o_style == Some(BorderStyle::None) {
        out.push_str("outline:none;");
    } else if o_width == Some(0.0) {
        out.push_str("outline:0;");
        if let Some(c) = outline_color {
            out.push_str("outline-color:");
            c.write_css(out);
            out.push(';');
        }
    } else {
        let mut style = o_style;
        // As with a border, a node without an outline does not declare its style.
        if o_width.is_some() && style.is_none() && base.is_none_or(|v| v.outline_width() <= 0.0) {
            let own = base.map_or(BorderStyle::Solid, |v| v.outline_style());
            if node.any_rule(store, |rule| rule.get_prop(Visual::OUTLINE_STYLE).is_some()) {
                restored.push_str("outline-style:");
                restored.push_str(border_style_keyword(own));
                restored.push(';');
            } else {
                style = Some(own);
            }
        }
        if let (Some(w), Some(s), Some(c)) = (o_width, style, outline_color) {
            out.push_str("outline:");
            crate::css::write_px(w, out);
            out.push(' ');
            out.push_str(border_style_keyword(s));
            out.push(' ');
            c.write_css(out);
            out.push(';');
        } else {
            if let Some(s) = style {
                out.push_str("outline-style:");
                out.push_str(border_style_keyword(s));
                out.push(';');
            }
            if let Some(w) = o_width {
                out.push_str("outline-width:");
                crate::css::write_px(w, out);
                out.push(';');
            }
            if let Some(c) = outline_color {
                out.push_str("outline-color:");
                c.write_css(out);
                out.push(';');
            }
        }
    }
    if prop_written(vm, Visual::OUTLINE_OFFSET) {
        out.push_str("outline-offset:");
        crate::css::write_px(canonical_f32(Visual::OUTLINE_OFFSET.get(vw)), out);
        out.push(';');
    }
    if prop_written(vm, Visual::VISIBILITY) {
        write_decl("visibility:", Visual::VISIBILITY.get(vw).keyword(), out);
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
    if prop_written(vm, Visual::MIX_BLEND_MODE) {
        out.push_str("mix-blend-mode:");
        out.push_str(crate::css::paint::blend_mode_css(Visual::MIX_BLEND_MODE.get(vw)));
        out.push(';');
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
    if custom_border_shape {
        if has_ox {
            out.push_str(if Visual::OVERFLOW_X.get(vw) == Overflow::Visible {
                "--nv-bs-vx: ;"
            } else {
                "--nv-bs-vx:initial;"
            });
        }
        if has_oy {
            out.push_str(if Visual::OVERFLOW_Y.get(vw) == Overflow::Visible {
                "--nv-bs-vy: ;"
            } else {
                "--nv-bs-vy:initial;"
            });
        }
    }
}
