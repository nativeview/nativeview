//! Visual, scroll, typography, and compositor CSS emission for `NodeStore` word tables.

mod compositor;
mod concentric;
pub(crate) mod fading_edge;
mod scroll;

pub(crate) use compositor::{blend_mode_css, write_hit_outset_vars, HIT_OUTSET_CLASS};
pub use compositor::{write_compositor_css, write_interaction_css, write_transform_css};
pub use fading_edge::{compute_fading_edge_alphas, pointer_near_scrollbar_edge};
pub(crate) use concentric::{
    concentric_needs_shape_chrome, push_concentric_supports_rule, write_concentric_radius_decl,
};
pub(super) use scroll::{write_patch_mask_css, write_patch_scroll_css};

use compositor::write_visual_compositor_decls;

use crate::css::{Keyword, WriteCss};
use nativeview_abi::num::write_u64;
use nativeview_abi::ColorRgba;
use nativeview_tables::BoxShapeRes;
use nativeview_tables::font_settings::{Axes, Features};
use nativeview_tables::tables::{
    BackgroundFillRes, BorderStyle, ColorSchemeHint, CornerCurve, CornerRadiusMode,
    CornerShapeKind, GridAutoFlow, GridItem, GridLayout, GridLine, GridTracks, Interaction,
    Overflow, OverflowWrap, Scroll, TextContent, Transform, Typography, Visibility, Visual,
    WhiteSpace, WordBreak, resolve_inherited_text_overflow,
};
use nativeview_store::{NodeId, NodeStore, Rgba};

use crate::css::borders::{
    border_style_keyword, corner_shape_keyword, has_custom_dash_border, load_box_borders,
    write_border_shape_patch_decls, write_box_borders_sides_css, write_combined_box_shadow_css,
    write_custom_border_decls, ShapePatchCtx,
};
use crate::css::box_shape::{
    BoxShapeWebTier, active_box_shape, apple_continuous_css_corner, classify_box_shape_web,
    fixed_layout_dims, node_border_shape_for, push_num, write_border_color,
    write_border_shape_node_decls, write_clip_path_decl, write_custom_bg_and_state_var_decls,
};
use crate::css::tokens::write_semantic_color_var;
use super::write_compact_num;
use super::text::{
    write_font_family_css, write_font_style_css, write_line_clamp_css, write_text_decoration_css,
    write_text_decoration_style_css, write_font_settings_css, write_text_overflow_css,
    write_text_transform_css, write_user_select_css, write_vertical_align_css,
};

pub(super) fn write_grid_layout_and_item_css(store: &NodeStore, id: NodeId, out: &mut String) {
    if !nativeview_tables::usage::grid_used() {
        return;
    }
    if let Some(gl) = store.try_row::<GridLayout>(id) {
        if !gl.template_columns().is_none()
            && let Some(tracks) = store.resource::<GridTracks>(gl.template_columns())
            && !tracks.is_empty()
        {
            out.push_str("grid-template-columns:");
            tracks.write_css(out);
            out.push(';');
        }
        if !gl.template_rows().is_none()
            && let Some(tracks) = store.resource::<GridTracks>(gl.template_rows())
            && !tracks.is_empty()
        {
            out.push_str("grid-template-rows:");
            tracks.write_css(out);
            out.push(';');
        }
        if !gl.auto_columns().is_none()
            && let Some(tracks) = store.resource::<GridTracks>(gl.auto_columns())
            && !tracks.is_subgrid()
            && !tracks.is_empty()
        {
            out.push_str("grid-auto-columns:");
            tracks.write_css(out);
            out.push(';');
        }
        if !gl.auto_rows().is_none()
            && let Some(tracks) = store.resource::<GridTracks>(gl.auto_rows())
            && !tracks.is_subgrid()
            && !tracks.is_empty()
        {
            out.push_str("grid-auto-rows:");
            tracks.write_css(out);
            out.push(';');
        }
        let flow = gl.auto_flow();
        if flow != GridAutoFlow::Row {
            out.push_str("grid-auto-flow:");
            out.push_str(flow.keyword());
            out.push(';');
        }
    }
    if let Some(gi) = store.try_row::<GridItem>(id) {
        if gi.column_start() != GridLine::Auto || gi.column_end() != GridLine::Auto {
            out.push_str("grid-column:");
            gi.column_start().write_css(out);
            if gi.column_end() != GridLine::Auto {
                out.push('/');
                gi.column_end().write_css(out);
            }
            out.push(';');
        }
        if gi.row_start() != GridLine::Auto || gi.row_end() != GridLine::Auto {
            out.push_str("grid-row:");
            gi.row_start().write_css(out);
            if gi.row_end() != GridLine::Auto {
                out.push('/');
                gi.row_end().write_css(out);
            }
            out.push(';');
        }
    }
}

struct EffectivePatchCorners {
    eff_shape: CornerShapeKind,
    eff_curve: CornerCurve,
    eff_mode: CornerRadiusMode,
    eff_r: f32,
    lw: Option<f32>,
    lh: Option<f32>,
    wrote_cs: bool,
    wrote_curve: bool,
    wrote_radius: bool,
    wrote_mode: bool,
    base_continuous_scaled: bool,
    base_continuous_r: Option<f32>,
}

fn effective_patch_corners(
    vw: &[nativeview_store::Word],
    vm: &[u32],
    store: Option<&NodeStore>,
    node: crate::patch_css::PatchNodeCtx<'_>,
) -> EffectivePatchCorners {
    use nativeview_store::prop_written;
    let base_v = store.and_then(|s| node.node_id.and_then(|id| s.try_row::<Visual>(id)));
    let (lw, lh) = store.and_then(|s| node.node_id.map(|id| fixed_layout_dims(s, id))).unwrap_or((None, None));
    let (wrote_cs, wrote_curve, wrote_radius, wrote_mode) = (
        prop_written(vm, Visual::CORNER_SHAPE),
        prop_written(vm, Visual::CORNER_CURVE),
        prop_written(vm, Visual::BORDER_RADIUS),
        prop_written(vm, Visual::CORNER_RADIUS_MODE),
    );
    let eff_shape = if wrote_cs { Visual::CORNER_SHAPE.get(vw) } else { base_v.map_or(CornerShapeKind::Round, |v| v.corner_shape()) };
    let eff_curve = if wrote_curve { Visual::CORNER_CURVE.get(vw) } else { base_v.map_or(CornerCurve::Circular, |v| v.corner_curve()) };
    let eff_mode = if wrote_mode { Visual::CORNER_RADIUS_MODE.get(vw) } else { base_v.map_or(CornerRadiusMode::Explicit, |v| v.corner_radius_mode()) };
    let eff_r = if wrote_radius {
        crate::css::canonical_f32(Visual::BORDER_RADIUS.get(vw)).max(0.0)
    } else {
        base_v.map_or(0.0, |v| crate::css::canonical_f32(v.border_radius()).max(0.0))
    };
    let base_continuous_r = base_v.and_then(|v| {
        let r = crate::css::canonical_f32(v.border_radius());
        (v.corner_shape() == CornerShapeKind::Round
            && v.corner_curve() == CornerCurve::Continuous
            && v.corner_radius_mode() != CornerRadiusMode::Concentric
            && r > 0.0)
            .then_some(r)
    });
    let base_continuous_scaled = base_continuous_r.is_some_and(|r| apple_continuous_css_corner(r, lw, lh).is_some());
    EffectivePatchCorners {
        eff_shape, eff_curve, eff_mode, eff_r, lw, lh,
        wrote_cs, wrote_curve, wrote_radius, wrote_mode, base_continuous_scaled, base_continuous_r,
    }
}

/// Returns `true` when [`write_patch_corner_and_clip_css`] owns `border-radius:` emission for this
/// patch (scalar `CornerCurve::Continuous` scaling or pill collapse) so `emit_visual_decls` avoids
/// emitting a duplicate unscaled `border-radius:`.
pub(crate) fn patch_owns_continuous_radius(
    vw: &[nativeview_store::Word],
    vm: &[u32],
    has_border_shape_patch: bool,
    shape_owns_radius: bool,
    store: Option<&NodeStore>,
    node: crate::patch_css::PatchNodeCtx<'_>,
) -> bool {
    if shape_owns_radius || has_border_shape_patch { return false; }
    let c = effective_patch_corners(vw, vm, store, node);
    !c.wrote_cs
        && c.eff_shape == CornerShapeKind::Round
        && c.eff_mode != CornerRadiusMode::Concentric
        && c.eff_curve == CornerCurve::Continuous
        && c.wrote_radius
        && c.eff_r > 0.0
}

/// `visual` is the patched Visual `(words, write mask)` when the patch touches the table.
pub(super) fn write_patch_corner_and_clip_css(
    visual: Option<(&[nativeview_store::Word], &[u32])>,
    clip_id: Option<nativeview_store::ResourceId>,
    border_shape_id: Option<nativeview_store::ResourceId>,
    store: Option<&NodeStore>,
    node: crate::patch_css::PatchNodeCtx<'_>,
    out: &mut String,
) {
    let has_border_shape_patch = border_shape_id.is_some();
    if let Some((vw, vm)) = visual {
        let c = effective_patch_corners(vw, vm, store, node);
        if c.wrote_cs {
            let cs = Visual::CORNER_SHAPE.get(vw);
            if cs == CornerShapeKind::Square {
                out.push_str("border-radius:0px;corner-shape:square;");
            } else {
                if !c.wrote_radius && c.base_continuous_scaled && let Some(base_r) = c.base_continuous_r {
                    out.push_str("border-radius:"); crate::css::write_px(base_r, out); out.push(';');
                }
                out.push_str("corner-shape:"); out.push_str(corner_shape_keyword(cs)); out.push(';');
            }
        } else if !has_border_shape_patch && !node.shape_owns_radius && c.eff_shape == CornerShapeKind::Round {
            if c.eff_mode == CornerRadiusMode::Concentric {
                if c.wrote_curve || (c.wrote_mode && c.eff_curve == CornerCurve::Continuous) {
                    out.push_str(if c.eff_curve == CornerCurve::Continuous { "corner-shape:superellipse(1.7);" } else { "corner-shape:round;" });
                }
            } else if c.wrote_curve || c.wrote_radius || c.wrote_mode {
                match c.eff_curve {
                    CornerCurve::Continuous => {
                        if c.eff_r <= 0.0 {
                            if c.wrote_curve { out.push_str("corner-shape:superellipse(1.25);"); }
                        } else if let Some((css_r, css_k)) = apple_continuous_css_corner(c.eff_r, c.lw, c.lh) {
                            out.push_str("border-radius:"); push_num(out, css_r);
                            out.push_str("px;corner-shape:superellipse("); push_num(out, css_k); out.push_str(");");
                        } else {
                            if c.wrote_radius || c.base_continuous_scaled || c.wrote_mode {
                                out.push_str("border-radius:"); crate::css::write_px(c.eff_r, out); out.push(';');
                            }
                            out.push_str("corner-shape:round;");
                        }
                    }
                    CornerCurve::Circular if c.wrote_curve => {
                        out.push_str("corner-shape:round;");
                        if !c.wrote_radius && let Some(base_r) = c.base_continuous_r {
                            out.push_str("border-radius:"); crate::css::write_px(base_r, out); out.push(';');
                        }
                    }
                    CornerCurve::Circular => {}
                }
            }
        }
        if nativeview_store::prop_written(vm, Visual::COLOR_SCHEME) {
            out.push_str(match Visual::COLOR_SCHEME.get(vw) {
                ColorSchemeHint::Auto => "color-scheme:inherit;",
                ColorSchemeHint::Light => "color-scheme:light;",
                ColorSchemeHint::Dark => "color-scheme:dark;",
            });
        }
    }
    if nativeview_tables::usage::box_shape_used() {
        if let (Some(store), Some(rid)) = (store, border_shape_id) {
            let shape = (!rid.is_none()).then(|| store.resource::<BoxShapeRes>(rid)).flatten();
            write_border_shape_patch_decls(shape, ShapePatchCtx::new(visual, clip_id.is_some(), node), out);
        }
        if let (Some(store), Some(rid)) = (store, clip_id) {
            if rid.is_none() {
                out.push_str("clip-path:none;");
            } else if let Some(shape) = store.resource::<BoxShapeRes>(rid) {
                write_clip_path_decl(shape, out);
            }
        }
    }
}

pub(super) fn write_visual_and_typography_css(
    store: &NodeStore,
    id: NodeId,
    include_compositor: bool,
    write_plugin_decls: impl FnOnce(&mut String),
    out: &mut String,
) {
    let sem = if nativeview_tables::usage::token_palette_used() {
        store
            .tokens()
            .has_any_palette()
            .then(|| store.semantic_color_bindings(id))
            .flatten()
    } else {
        None
    };
    if let Some(v) = store.try_row::<Visual>(id) {
        if nativeview_tables::usage::background_fill_used()
            && !v.background_fill().is_none()
            && let Some(fill) = store.resource::<BackgroundFillRes>(v.background_fill())
        {
            out.push_str("background:");
            fill.write_css(out);
            out.push(';');
        } else if nativeview_tables::usage::token_palette_used()
            && let Some(bg_slot) = sem.map(|b| b.background).filter(|s| s.is_some())
        {
            out.push_str("background:");
            write_semantic_color_var(bg_slot, out);
            out.push(';');
        } else if v.background() != Rgba::TRANSPARENT {
            out.push_str("background:");
            ColorRgba::from(v.background()).write_css(out);
            out.push(';');
        }
        let (bs, tier, has_clip) = if nativeview_tables::usage::box_shape_used() {
            let bs = node_border_shape_for(store, Some(id), v);
            let tier = bs.map_or(BoxShapeWebTier::None, classify_box_shape_web);
            let has_clip = active_box_shape(store, v.clip_path()).is_some();
            (bs, tier, has_clip)
        } else {
            (None, BoxShapeWebTier::None, false)
        };
        let bb = if nativeview_tables::usage::box_borders_used() {
            load_box_borders(store, v.box_borders())
        } else {
            None
        };
        if nativeview_tables::usage::box_shape_used() && tier == BoxShapeWebTier::CustomHybrid {
            write_custom_bg_and_state_var_decls(store, id, v, out);
        }
        let b_style = v.border_style();
        let has_custom_dash = has_custom_dash_border(v, bb.as_ref());
        let use_svg_border = tier == BoxShapeWebTier::CustomHybrid || has_custom_dash;
        let concentric_chrome = nativeview_tables::usage::concentric_corners_used()
            && concentric::concentric_needs_shape_chrome(v);
        if v.border_width() > 0.0 && b_style != BorderStyle::None {
            out.push_str("border:");
            crate::css::write_px(v.border_width(), out);
            out.push(' ');
            out.push_str(border_style_keyword(b_style));
            if use_svg_border {
                out.push_str(" transparent;");
            } else if concentric_chrome {
                out.push_str(" var(--nv-bs-bc);");
            } else {
                out.push(' ');
                write_border_color(store, id, v, out);
                out.push(';');
            }
        } else if b_style != BorderStyle::Solid {
            out.push_str("border-style:");
            out.push_str(border_style_keyword(b_style));
            out.push(';');
        }
        let border_shorthand_emitted = v.border_width() > 0.0
            && b_style != BorderStyle::None
            && !use_svg_border
            && !concentric_chrome;
        if nativeview_tables::usage::box_borders_used() && let Some(ref borders) = bb {
            if borders.has_sides() && !border_shorthand_emitted {
                if use_svg_border {
                    out.push_str("border-color:transparent;");
                } else if concentric_chrome
                    && (sem.is_some_and(|b| b.border_color.is_some())
                        || v.border_color() != Rgba::TRANSPARENT)
                {
                    out.push_str("border-color:var(--nv-bs-bc);");
                } else if sem.is_some_and(|b| b.border_color.is_some())
                    || v.border_color() != Rgba::TRANSPARENT
                {
                    out.push_str("border-color:");
                    write_border_color(store, id, v, out);
                    out.push(';');
                }
            }
            write_box_borders_sides_css(
                borders,
                b_style,
                store.tokens().has_any_palette(),
                has_custom_dash,
                out,
            );
        }
        if use_svg_border || concentric_chrome {
            write_custom_border_decls(store, id, v, bb.as_ref(), has_custom_dash, out);
        }
        if nativeview_tables::usage::box_shape_used() && let Some(shape) = bs && tier != BoxShapeWebTier::None {
            write_border_shape_node_decls(shape, !has_clip, v.corners_logical(), out);
        } else if v.corner_shape() == CornerShapeKind::Square {
            out.push_str("border-radius:0px;corner-shape:square;");
        } else {
            if nativeview_tables::usage::concentric_corners_used()
                && v.corner_radius_mode() == CornerRadiusMode::Concentric
            {
                concentric::write_concentric_radius_decl(Some(store), Some(id), v.border_radius(), out);
            } else if v.border_radius() > 0.0 {
                out.push_str("border-radius:");
                crate::css::write_px(v.border_radius(), out);
                out.push(';');
            }
            if v.corner_shape() != CornerShapeKind::Round {
                out.push_str("corner-shape:");
                out.push_str(corner_shape_keyword(v.corner_shape()));
                out.push(';');
            } else if v.corner_curve() == CornerCurve::Continuous {
                if v.corner_radius_mode() == CornerRadiusMode::Concentric {
                    out.push_str("corner-shape:superellipse(1.7);");
                } else if v.border_radius() <= 0.0 {
                    out.push_str("corner-shape:superellipse(1.25);");
                }
            }
        }
        if nativeview_tables::usage::concentric_corners_used() {
            concentric::write_concentric_vars(store, id, v, out);
        }
        match v.color_scheme() {
            ColorSchemeHint::Auto => {}
            ColorSchemeHint::Light => out.push_str("color-scheme:light;"),
            ColorSchemeHint::Dark => out.push_str("color-scheme:dark;"),
        }
        let o_style = v.outline_style();
        let has_ow = v.outline_width().is_finite() && v.outline_width() > 0.0 && o_style != BorderStyle::None;
        let oc_slot = sem.map(|b| b.outline_color).filter(|s| s.is_some());
        let has_oc = oc_slot.is_some() || v.outline_color().a() > 0;
        let o_kw = border_style_keyword(o_style);
        match (has_ow, has_oc) {
            (true, true) => {
                out.push_str("outline:");
                crate::css::write_px(v.outline_width(), out);
                out.push(' ');
                out.push_str(o_kw);
                out.push(' ');
                if let Some(slot) = oc_slot {
                    write_semantic_color_var(slot, out);
                } else {
                    ColorRgba::from(v.outline_color()).write_css(out);
                }
                out.push(';');
            }
            (true, false) => {
                out.push_str("outline:");
                crate::css::write_px(v.outline_width(), out);
                out.push(' ');
                out.push_str(o_kw);
                out.push_str(" transparent;");
            }
            (false, true) => {
                out.push_str("outline-color:");
                if let Some(slot) = oc_slot {
                    write_semantic_color_var(slot, out);
                } else {
                    ColorRgba::from(v.outline_color()).write_css(out);
                }
                out.push(';');
            }
            (false, false) => {}
        }
        if v.outline_offset().is_finite() && v.outline_offset() != 0.0 {
            out.push_str("outline-offset:");
            crate::css::write_px(v.outline_offset(), out);
            out.push(';');
        }
        match v.visibility() {
            Visibility::Inherit => {}
            Visibility::Visible => out.push_str("visibility:visible;"),
            Visibility::Hidden => out.push_str("visibility:hidden;"),
        }
        let (ox, oy) = (v.overflow_x(), v.overflow_y());
        if ox == Overflow::Clip && oy == Overflow::Clip {
            out.push_str("overflow:clip;");
        } else {
            if ox != Overflow::Visible {
                out.push_str("overflow-x:");
                out.push_str(ox.keyword());
                out.push(';');
            }
            if oy != Overflow::Visible {
                out.push_str("overflow-y:");
                out.push_str(oy.keyword());
                out.push(';');
            }
        }
        if nativeview_tables::usage::box_shape_used()
            && let Some(shape) = active_box_shape(store, v.clip_path())
        {
            write_clip_path_decl(shape, out);
        }
        if nativeview_tables::usage::box_borders_used() || nativeview_tables::usage::box_shadows_used() {
            write_combined_box_shadow_css(
                bb.as_ref(),
                (!v.box_shadows().is_none()).then_some(v.box_shadows()),
                Some(store),
                false,
                out,
            );
        }
        if nativeview_tables::usage::filter_used() {
            use crate::css::filter::{write_filter_res_decl, FilterProperty};
            if !v.filter().is_none() {
                write_filter_res_decl(store, FilterProperty::Filter, v.filter(), false, out);
            }
            if !v.backdrop_filter().is_none() {
                write_filter_res_decl(store, FilterProperty::Backdrop, v.backdrop_filter(), false, out);
            }
        }
        let scroll_has_fade = nativeview_tables::usage::scroll_used()
            && store.try_row::<Scroll>(id).is_some_and(|sc| {
                sc.axes() != nativeview_tables::tables::ScrollAxes::None
                    && sc.fading_edge_length().is_finite()
                    && sc.fading_edge_length() > 0.0
            });
        if nativeview_tables::usage::mask_image_used() && !v.mask_image().is_none() && !scroll_has_fade {
            crate::css::values::write_mask_res_decls(store, v.mask_image(), false, out);
        }
        if include_compositor {
            write_visual_compositor_decls(v, out);
        }
    }

    // With the background and border colors, so a plugin can replace all three.
    let text = store.try_row::<Typography>(id);
    if let Some(t) = &text {
        if let Some(tc_slot) = sem.map(|b| b.text_color).filter(|s| s.is_some()) {
            out.push_str("color:");
            write_semantic_color_var(tc_slot, out);
            out.push(';');
        } else if t.is_color_explicit() {
            out.push_str("color:");
            ColorRgba::from(t.color()).write_css(out);
            out.push(';');
        }
    }

    write_plugin_decls(out);

    if nativeview_tables::usage::scroll_used()
        && let Some(sc) = store.try_row::<Scroll>(id)
    {
        let visual_mask = nativeview_tables::usage::mask_image_used()
            .then(|| store.try_row::<Visual>(id).map(|v| v.mask_image()))
            .flatten()
            .filter(|rid| !rid.is_none());
        scroll::write_scroll_node_css(store, sc, visual_mask, out);
    }

    if let Some(inter) = store.try_row::<Interaction>(id) {
        write_interaction_css(inter, out);
    }

    if let Some(t) = text {
        if t.is_font_size_explicit() {
            out.push_str("font-size:");
            crate::css::write_px(t.font_size(), out);
            out.push(';');
        }
        if t.is_font_weight_explicit() {
            out.push_str("font-weight:");
            write_u64(out, u64::from(t.font_weight()));
            out.push(';');
        }
        if t.is_line_height_explicit() {
            out.push_str("line-height:");
            if t.line_height().is_auto() {
                out.push_str("normal");
            } else if t.line_height().is_points() {
                crate::css::write_px(t.line_height().value(), out);
            } else {
                write_compact_num(t.line_height().value() / 100.0, out);
            }
            out.push(';');
        }
        if t.is_letter_spacing_explicit() {
            out.push_str("letter-spacing:");
            crate::css::write_px(t.letter_spacing(), out);
            out.push(';');
        }
        if t.is_overflow_wrap_explicit() {
            match t.overflow_wrap() {
                OverflowWrap::Normal => out.push_str("overflow-wrap:normal;"),
                OverflowWrap::BreakWord => out.push_str("overflow-wrap:break-word;"),
                OverflowWrap::Anywhere => out.push_str("overflow-wrap:anywhere;"),
            }
        }
        if t.is_word_break_explicit() {
            match t.word_break() {
                WordBreak::Normal => out.push_str("word-break:normal;"),
                WordBreak::BreakAll => out.push_str("word-break:break-all;"),
                WordBreak::KeepAll => out.push_str("word-break:keep-all;"),
                WordBreak::BreakWord => out.push_str("word-break:break-word;"),
            }
        }
        if t.is_white_space_explicit() {
            match t.white_space() {
                WhiteSpace::Normal => out.push_str("white-space:normal;"),
                WhiteSpace::NoWrap => out.push_str("white-space:nowrap;"),
                WhiteSpace::Pre => out.push_str("white-space:pre;"),
                WhiteSpace::PreWrap => out.push_str("white-space:pre-wrap;"),
                WhiteSpace::PreLine => out.push_str("white-space:pre-line;"),
                WhiteSpace::BreakSpaces => out.push_str("white-space:break-spaces;"),
            }
        }
        if t.is_font_family_explicit() {
            write_font_family_css(store.text_res(t.font_family()), out);
        }
        if t.is_font_style_explicit() {
            write_font_style_css(t.font_style(), out);
        }
        if t.is_text_align_explicit() {
            out.push_str("text-align:");
            out.push_str(t.text_align().keyword());
            out.push(';');
        }
        if t.is_text_decoration_explicit() {
            write_text_decoration_css(t.text_decoration(), out);
        }
        if t.is_text_decoration_style_explicit() {
            write_text_decoration_style_css(t.text_decoration_style(), out);
        }
        if t.is_text_transform_explicit() {
            write_text_transform_css(t.text_transform(), out);
        }
        let clamp = t.max_lines().filter(|_| t.is_max_lines_explicit());
        if let Some(max_lines) = clamp {
            let nowrap = t.is_white_space_explicit() && t.white_space() == WhiteSpace::NoWrap;
            let (overflow, token) = resolve_inherited_text_overflow(store, id);
            write_line_clamp_css(max_lines, nowrap, overflow, token, out);
        } else if t.is_text_overflow_explicit() || t.is_text_overflow_token_explicit() {
            let (overflow, token) = resolve_inherited_text_overflow(store, id);
            write_text_overflow_css(overflow, token, out);
        }
        if t.is_user_select_explicit() {
            write_user_select_css(t.user_select(), out);
        }
        if nativeview_tables::usage::list_style_used() {
            crate::css::list::write_list_style_css(store, &t, out);
        }
        if nativeview_tables::usage::font_settings_used() {
            if t.is_font_variations_explicit() {
                write_font_settings_css::<Axes>("font-variation-settings", t.font_variations(), Some(store), out);
            }
            if t.is_font_features_explicit() {
                write_font_settings_css::<Features>("font-feature-settings", t.font_features(), Some(store), out);
            }
        }
        if t.is_vertical_align_explicit() {
            let parent = store.parent(id).filter(|&p| p != id);
            let parent_size = parent.map(|p| nativeview_tables::tables::resolve_inherited_font(store, p, 16.0, 400).0);
            write_vertical_align_css(t.vertical_align(), t.is_font_size_explicit(), parent_size, out);
        }
    }

    if include_compositor
        && nativeview_tables::usage::transform_used()
        && let Some(tf) = store.try_row::<Transform>(id)
    {
        write_transform_css(tf, out);
    }

    let _ = TextContent::KEY;
}
