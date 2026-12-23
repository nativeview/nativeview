//! Visual, scroll, typography, and compositor CSS emission for `NodeStore` word tables.

use crate::css::{Keyword, WriteCss};
use nativeview_abi::num::{write_i64, write_u64};
use nativeview_abi::ColorRgba;
use nativeview_tables::BoxShapeRes;
use nativeview_tables::font_settings::{Axes, Features};
use nativeview_tables::tables::{
    is_translucent_opacity, BackgroundFillRes, BorderStyle, ColorSchemeHint, CornerCurve,
    CornerShapeKind, HitOutset, Interaction, InteractionRef, Isolation, Overflow, OverflowAnchor,
    OverflowWrap, OverscrollBehavior, PointerEvents, Scroll, ScrollAxes, ScrollSnapAxis,
    ScrollSnapStrictness, Scrollbars, TextContent, Transform, Typography, Visibility, Visual,
    WhiteSpace, WordBreak, resolve_inherited_text_overflow,
};
use nativeview_store::{NodeId, NodeStore, Rgba};

use crate::css::borders::{
    border_style_keyword, corner_shape_keyword, load_box_borders, write_border_shape_patch_decls,
    write_box_borders_sides_css, write_combined_box_shadow_css, ShapePatchCtx,
};
use crate::css::box_shape::{
    BoxShapeWebTier, active_box_shape, classify_box_shape_web, node_border_shape, write_border_color,
    write_border_shape_node_decls, write_clip_path_decl, write_custom_border_decls,
};
use crate::css::tokens::write_semantic_color_var;
use super::write_compact_num;
use super::text::{
    write_font_family_css, write_font_style_css, write_line_clamp_css, write_text_decoration_css,
    write_text_decoration_style_css, write_font_settings_css, write_text_overflow_css,
    write_text_transform_css, write_user_select_css, write_vertical_align_css,
};

pub(super) fn write_scroll_fading_edge_css(axes: ScrollAxes, len_dp: f32, out: &mut String) {
    if !len_dp.is_finite() || len_dp <= 0.0 || axes == ScrollAxes::None {
        return;
    }
    out.push_str("--nv-fe:");
    crate::css::write_px(len_dp, out);
    out.push(';');
    let write_grad = |dir: &str, start_var: &str, end_var: &str, buf: &mut String| {
        buf.push_str("linear-gradient(to ");
        buf.push_str(dir);
        buf.push_str(",rgb(0 0 0 / var(");
        buf.push_str(start_var);
        buf.push_str(",1)) 0,#000 min(var(--nv-fe,0px),50%),#000 calc(100% - min(var(--nv-fe,0px),50%)),rgb(0 0 0 / var(");
        buf.push_str(end_var);
        buf.push_str(",1)) 100%)");
    };
    for prop in ["mask-image:", "-webkit-mask-image:"] {
        out.push_str(prop);
        match axes {
            ScrollAxes::Vertical => write_grad("bottom", "--nv-ft", "--nv-fb", out),
            ScrollAxes::Horizontal => write_grad("right", "--nv-fl", "--nv-fr", out),
            ScrollAxes::Both => {
                write_grad("bottom", "--nv-ft", "--nv-fb", out);
                out.push(',');
                write_grad("right", "--nv-fl", "--nv-fr", out);
            }
            ScrollAxes::None => {}
        }
        out.push(';');
    }
    if axes == ScrollAxes::Both {
        out.push_str("mask-composite:intersect;-webkit-mask-composite:source-in;");
    }
}

fn write_scroll_snap_type_css(axis: ScrollSnapAxis, strictness: ScrollSnapStrictness, out: &mut String) {
    match axis {
        ScrollSnapAxis::None => out.push_str("scroll-snap-type:none;"),
        axis => {
            out.push_str("scroll-snap-type:");
            out.push_str(match axis {
                ScrollSnapAxis::X => "x ",
                ScrollSnapAxis::Y => "y ",
                ScrollSnapAxis::Both => "both ",
                ScrollSnapAxis::None => unreachable!(),
            });
            out.push_str(match strictness {
                ScrollSnapStrictness::Proximity => "proximity;",
                ScrollSnapStrictness::Mandatory => "mandatory;",
            });
        }
    }
}

fn write_scroll_padding_css(top: u16, right: u16, bottom: u16, left: u16, out: &mut String) {
    if top == 0 && right == 0 && bottom == 0 && left == 0 {
        return;
    }
    if top == right && right == bottom && bottom == left {
        out.push_str("scroll-padding:");
        write_u64(out, u64::from(top));
        out.push_str("px;");
        return;
    }
    for (prop, val) in [
        ("scroll-padding-top:", top),
        ("scroll-padding-right:", right),
        ("scroll-padding-bottom:", bottom),
        ("scroll-padding-left:", left),
    ] {
        if val > 0 {
            out.push_str(prop);
            write_u64(out, u64::from(val));
            out.push_str("px;");
        }
    }
}

pub(super) fn write_patch_scroll_css(
    scw: &[nativeview_store::Word],
    scm: &[u32],
    has_sc: bool,
    out: &mut String,
) {
    if !has_sc {
        return;
    }
    if nativeview_store::prop_written(scm, Scroll::SCROLL_SNAP_AXIS)
        || nativeview_store::prop_written(scm, Scroll::SCROLL_SNAP_STRICTNESS)
    {
        write_scroll_snap_type_css(
            Scroll::SCROLL_SNAP_AXIS.get(scw),
            Scroll::SCROLL_SNAP_STRICTNESS.get(scw),
            out,
        );
    }
    for (prop_name, field) in [
        ("scroll-padding-top:", Scroll::SCROLL_PADDING_TOP),
        ("scroll-padding-right:", Scroll::SCROLL_PADDING_RIGHT),
        ("scroll-padding-bottom:", Scroll::SCROLL_PADDING_BOTTOM),
        ("scroll-padding-left:", Scroll::SCROLL_PADDING_LEFT),
    ] {
        if nativeview_store::prop_written(scm, field) {
            out.push_str(prop_name);
            let v = field.get(scw);
            write_u64(out, u64::from(v));
            if v > 0 {
                out.push_str("px");
            }
            out.push(';');
        }
    }
    if !nativeview_store::prop_written(scm, Scroll::FADING_EDGE_LENGTH) {
        return;
    }
    let raw = Scroll::FADING_EDGE_LENGTH.get(scw);
    let len = if raw.is_finite() { raw.max(0.0) } else { 0.0 };
    if len > 0.0 {
        let axes = if nativeview_store::prop_written(scm, Scroll::AXES) {
            Scroll::AXES.get(scw)
        } else {
            ScrollAxes::Both
        };
        write_scroll_fading_edge_css(axes, len, out);
    } else {
        out.push_str("--nv-fe:0px;mask-image:none;-webkit-mask-image:none;");
    }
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
    let (vw, vm) = visual.unwrap_or_default();
    if nativeview_store::prop_written(vm, Visual::CORNER_SHAPE) {
        let cs = Visual::CORNER_SHAPE.get(vw);
        if cs == CornerShapeKind::Square {
            out.push_str("border-radius:0px;corner-shape:square;");
        } else {
            out.push_str("corner-shape:");
            out.push_str(corner_shape_keyword(cs));
            out.push(';');
        }
    } else if !has_border_shape_patch && nativeview_store::prop_written(vm, Visual::CORNER_CURVE) {
        out.push_str(match Visual::CORNER_CURVE.get(vw) {
            CornerCurve::Continuous => "corner-shape:squircle;",
            CornerCurve::Circular => "corner-shape:round;",
        });
    }
    if nativeview_store::prop_written(vm, Visual::COLOR_SCHEME) {
        out.push_str(match Visual::COLOR_SCHEME.get(vw) {
            ColorSchemeHint::Auto => "color-scheme:inherit;",
            ColorSchemeHint::Light => "color-scheme:light;",
            ColorSchemeHint::Dark => "color-scheme:dark;",
        });
    }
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

pub(super) fn write_visual_and_typography_css(
    store: &NodeStore,
    id: NodeId,
    include_compositor: bool,
    write_plugin_decls: impl FnOnce(&mut String),
    out: &mut String,
) {
    let sem = store
        .tokens()
        .has_any_palette()
        .then(|| store.semantic_color_bindings(id))
        .flatten();
    if let Some(v) = store.try_row::<Visual>(id) {
        if !v.background_fill().is_none()
            && let Some(fill) = store.resource::<BackgroundFillRes>(v.background_fill())
        {
            out.push_str("background:");
            fill.write_css(out);
            out.push(';');
        } else if let Some(bg_slot) = sem.map(|b| b.background).filter(|s| s.is_some()) {
            out.push_str("background:");
            write_semantic_color_var(bg_slot, out);
            out.push(';');
        } else if v.background() != Rgba::TRANSPARENT {
            out.push_str("background:");
            ColorRgba::from(v.background()).write_css(out);
            out.push(';');
        }
        let bs = node_border_shape(store, v);
        let tier = bs.map_or(BoxShapeWebTier::None, classify_box_shape_web);
        let has_clip = active_box_shape(store, v.clip_path()).is_some();
        let b_style = v.border_style();
        if v.border_width() > 0.0 && b_style != BorderStyle::None {
            out.push_str("border:");
            crate::css::write_px(v.border_width(), out);
            out.push(' ');
            out.push_str(border_style_keyword(b_style));
            if tier == BoxShapeWebTier::CustomHybrid {
                out.push_str(" transparent;");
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
        let bb = load_box_borders(store, v.box_borders());
        let border_shorthand_emitted =
            v.border_width() > 0.0 && b_style != BorderStyle::None && tier != BoxShapeWebTier::CustomHybrid;
        if let Some(ref borders) = bb {
            if borders.has_sides()
                && !border_shorthand_emitted
                && (sem.is_some_and(|b| b.border_color.is_some())
                    || v.border_color() != Rgba::TRANSPARENT)
            {
                out.push_str("border-color:");
                write_border_color(store, id, v, out);
                out.push(';');
            }
            write_box_borders_sides_css(borders, b_style, store.tokens().has_any_palette(), out);
        }
        if tier == BoxShapeWebTier::CustomHybrid { write_custom_border_decls(store, id, v, out); }
        if let Some(shape) = bs && tier != BoxShapeWebTier::None {
            write_border_shape_node_decls(shape, !has_clip, v.corners_logical(), out);
        } else {
            if v.corner_shape() == CornerShapeKind::Square {
                out.push_str("border-radius:0px;corner-shape:square;");
            } else {
                if v.border_radius() > 0.0 {
                    out.push_str("border-radius:");
                    crate::css::write_px(v.border_radius(), out);
                    out.push(';');
                }
                if v.corner_shape() != CornerShapeKind::Round {
                    out.push_str("corner-shape:");
                    out.push_str(corner_shape_keyword(v.corner_shape()));
                    out.push(';');
                } else if v.corner_curve() == CornerCurve::Continuous {
                    out.push_str("corner-shape:squircle;");
                }
            }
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
        if let Some(shape) = active_box_shape(store, v.clip_path()) {
            write_clip_path_decl(shape, out);
        }
        write_combined_box_shadow_css(
            bb.as_ref(),
            (!v.box_shadows().is_none()).then_some(v.box_shadows()),
            Some(store),
            false,
            out,
        );
        {
            use crate::css::filter::{write_filter_res_decl, FilterProperty};
            if !v.filter().is_none() {
                write_filter_res_decl(store, FilterProperty::Filter, v.filter(), false, out);
            }
            if !v.backdrop_filter().is_none() {
                write_filter_res_decl(store, FilterProperty::Backdrop, v.backdrop_filter(), false, out);
            }
        }
        if !v.mask_image().is_none() {
            crate::css::values::write_mask_res_decls(store, v.mask_image(), false, out);
        }
        if include_compositor {
            write_visual_compositor_decls(v, out);
        }
    }

    write_plugin_decls(out);

    if let Some(sc) = store.try_row::<Scroll>(id) {
        match sc.axes() {
            ScrollAxes::Vertical => out.push_str("overflow-y:auto;overflow-x:clip;"),
            ScrollAxes::Horizontal => out.push_str("overflow-x:auto;overflow-y:clip;"),
            ScrollAxes::Both => out.push_str("overflow:auto;"),
            ScrollAxes::None => out.push_str("overflow:hidden;"),
        }
        if sc.scroll_snap_axis() != ScrollSnapAxis::None {
            write_scroll_snap_type_css(sc.scroll_snap_axis(), sc.scroll_snap_strictness(), out);
        } else if sc.paging() {
            match sc.axes() {
                ScrollAxes::Horizontal => out.push_str("scroll-snap-type:x mandatory;"),
                ScrollAxes::Vertical => out.push_str("scroll-snap-type:y mandatory;"),
                ScrollAxes::Both => out.push_str("scroll-snap-type:both mandatory;"),
                ScrollAxes::None => {}
            }
        }
        write_scroll_padding_css(
            sc.scroll_padding_top(),
            sc.scroll_padding_right(),
            sc.scroll_padding_bottom(),
            sc.scroll_padding_left(),
            out,
        );
        if sc.scrollbars() == Scrollbars::Never {
            out.push_str("scrollbar-width:none;");
        }
        match sc.overscroll_behavior_x() {
            OverscrollBehavior::Auto => {}
            OverscrollBehavior::Contain => out.push_str("overscroll-behavior-x:contain;"),
            OverscrollBehavior::None => out.push_str("overscroll-behavior-x:none;"),
        }
        match sc.overscroll_behavior_y() {
            OverscrollBehavior::Auto => {}
            OverscrollBehavior::Contain => out.push_str("overscroll-behavior-y:contain;"),
            OverscrollBehavior::None => out.push_str("overscroll-behavior-y:none;"),
        }
        if sc.maintain_visible_content_position() {
            out.push_str("overflow-anchor:auto;");
        } else if sc.overflow_anchor() == OverflowAnchor::None {
            out.push_str("overflow-anchor:none;");
        }
        write_scroll_fading_edge_css(sc.axes(), sc.fading_edge_length(), out);
    }

    if let Some(inter) = store.try_row::<Interaction>(id) {
        write_interaction_css(inter, out);
    }

    if let Some(t) = store.try_row::<Typography>(id) {
        if let Some(tc_slot) = sem.map(|b| b.text_color).filter(|s| s.is_some()) {
            out.push_str("color:");
            write_semantic_color_var(tc_slot, out);
            out.push(';');
        } else if t.is_color_explicit() {
            out.push_str("color:");
            ColorRgba::from(t.color()).write_css(out);
            out.push(';');
        }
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
        crate::css::list::write_list_style_css(store, id, &t, out);
        if t.is_font_variations_explicit() {
            write_font_settings_css::<Axes>("font-variation-settings", t.font_variations(), Some(store), out);
        }
        if t.is_font_features_explicit() {
            write_font_settings_css::<Features>("font-feature-settings", t.font_features(), Some(store), out);
        }
        if t.is_vertical_align_explicit() {
            let parent = store.parent(id).filter(|&p| p != id);
            let parent_size = parent.map(|p| nativeview_tables::tables::resolve_inherited_font(store, p, 16.0, 400).0);
            write_vertical_align_css(t.vertical_align(), t.is_font_size_explicit(), parent_size, out);
        }
    }

    if include_compositor
        && let Some(tf) = store.try_row::<Transform>(id)
    {
        write_transform_css(tf, out);
    }

    let _ = TextContent::KEY;
}

#[inline]
fn write_visual_compositor_decls(v: nativeview_tables::tables::VisualRef<'_>, out: &mut String) {
    if is_translucent_opacity(v.opacity()) {
        out.push_str("opacity:");
        write_compact_num(v.opacity().clamp(0.0, 1.0), out);
        out.push(';');
    }
    if let Some(z) = v.z_index() {
        out.push_str("z-index:");
        write_i64(out, i64::from(z));
        out.push(';');
    }
    if v.isolation() == Isolation::Isolate {
        out.push_str("isolation:isolate;");
    }
    let bm = v.mix_blend_mode();
    if !bm.is_normal() {
        out.push_str("mix-blend-mode:");
        out.push_str(blend_mode_css(bm));
        out.push(';');
    }
}

/// CSS kebab-case keywords for `mix-blend-mode` indexed by [`BlendMode`] discriminant (`0..=16`).
const BLEND_MODE_CSS: [&str; 17] = [
    "normal",
    "multiply",
    "screen",
    "overlay",
    "darken",
    "lighten",
    "color-dodge",
    "color-burn",
    "hard-light",
    "soft-light",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
    "plus-lighter",
];

#[inline(always)]
pub(crate) const fn blend_mode_css(mode: nativeview_tables::tables::BlendMode) -> &'static str {
    BLEND_MODE_CSS[mode as usize]
}

/// Emits compositor-only inline CSS (`opacity`, `z-index`, `isolation`, `transform`) for the 120 Hz
/// fast lane.
pub fn write_compositor_css(store: &NodeStore, id: NodeId, out: &mut String) {
    if let Some(v) = store.try_row::<Visual>(id) {
        write_visual_compositor_decls(v, out);
    }
    if let Some(tf) = store.try_row::<Transform>(id) {
        write_transform_css(tf, out);
    }
}

/// Class of a node with a hit outset: the base layer ([`super::NV_BASE_RESET_CSS`]) draws its
/// invisible `::before` hit ring from the `--nv-ho*` sides.
pub(crate) const HIT_OUTSET_CLASS: &str = " nv-ho";

/// Appends the `--nv-hot`/`--nv-hor`/`--nv-hob`/`--nv-hol` CSS custom properties for each present
/// side (shared by base `Interaction` rows and state/`@media`/`@container` patches).
#[inline]
pub(crate) fn write_hit_outset_vars(
    top: Option<u8>,
    right: Option<u8>,
    bottom: Option<u8>,
    left: Option<u8>,
    out: &mut String,
) {
    for (var, side) in [
        ("--nv-hot:", top),
        ("--nv-hor:", right),
        ("--nv-hob:", bottom),
        ("--nv-hol:", left),
    ] {
        if let Some(px) = side {
            out.push_str(var);
            write_u64(out, u64::from(px));
            out.push_str("px;");
        }
    }
}

/// `Interaction` inline CSS shared by the DOM and SSR paths: `pointer-events`, `touch-action`
/// (the browser runs the gesture arena on the Web) and the hit-outset ring sides.
#[inline]
pub fn write_interaction_css(inter: InteractionRef<'_>, out: &mut String) {
    let o = HitOutset::of(inter);
    if !o.is_zero() {
        write_hit_outset_vars(Some(o.top), Some(o.right), Some(o.bottom), Some(o.left), out);
    }
    match inter.pointer_events() {
        None => {}
        Some(PointerEvents::Auto) => out.push_str("pointer-events:auto;"),
        Some(PointerEvents::None) => out.push_str("pointer-events:none;"),
    }
    if let Some(ta) = inter.touch_action().css() {
        out.push_str("touch-action:");
        out.push_str(ta);
        out.push(';');
    }
}

/// Appends CSS `transform` and `transform-origin` declarations for `tf` into `out`.
pub fn write_transform_css(tf: nativeview_tables::tables::TransformRef<'_>, out: &mut String) {
    let tf = nativeview_tables::transform::Transform2D::from_ref(tf);
    crate::css::write_transform_decls(&tf, false, out);
}
