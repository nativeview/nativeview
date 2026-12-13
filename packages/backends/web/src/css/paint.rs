//! Visual, scroll, typography, and compositor CSS emission for `NodeStore` word tables.

use crate::css::{Keyword, WriteCss};
use nativeview_abi::num::{write_i64, write_u64};
use nativeview_abi::ColorRgba;
use nativeview_tables::BoxShapeRes;
use nativeview_tables::font_variation::FontVariations;
use nativeview_tables::tables::{
    is_translucent_opacity, BackdropFilter, BackgroundFillRes, BackgroundPattern,
    BackgroundPatternRef, BoxShadows, ColorSchemeHint, CornerCurve, DropShadow, FontStyle,
    Interaction, InteractionRef, Isolation, Overflow, OverflowAnchor, OverflowWrap,
    OverscrollBehavior, PatternKind, PointerEvents, Scroll, ScrollAxes, Scrollbars, TextAlign,
    TextContent, TextDecoration, Transform, Typography, UserSelect, Visibility, Visual, WhiteSpace,
    WordBreak,
};
use nativeview_store::{NodeId, NodeStore, Rgba};

use crate::css::box_shape::{
    BoxShapeWebTier, ShapePatchCtx, active_box_shape, classify_box_shape_web, write_border_color,
    write_border_shape_node_decls, write_border_shape_patch_decls, write_clip_path_decl,
    write_custom_border_decls,
};
use crate::css::tokens::write_semantic_color_var;
use super::write_compact_num;

pub(crate) fn write_background_pattern_css(pat: BackgroundPatternRef<'_>, out: &mut String) {
    let kind = pat.kind();
    let c = ColorRgba::from(pat.color());
    let spacing = pat.spacing();
    let stroke = pat.stroke();
    if kind != PatternKind::None
        && c.a > 0
        && spacing.is_finite()
        && spacing > 0.0
        && stroke.is_finite()
        && stroke > 0.0
    {
        match kind {
            PatternKind::None => {}
            PatternKind::Dots => {
                out.push_str("background-image:radial-gradient(");
                c.write_css(out);
                out.push(' ');
                crate::css::write_px(stroke, out);
                out.push_str(",transparent ");
                crate::css::write_px(stroke, out);
                out.push_str(");background-size:");
                crate::css::write_px(spacing, out);
                out.push(' ');
                crate::css::write_px(spacing, out);
                out.push(';');
            }
            PatternKind::Grid => {
                out.push_str("background-image:linear-gradient(to right,");
                c.write_css(out);
                out.push(' ');
                crate::css::write_px(stroke, out);
                out.push_str(",transparent ");
                crate::css::write_px(stroke, out);
                out.push_str("),linear-gradient(to bottom,");
                c.write_css(out);
                out.push(' ');
                crate::css::write_px(stroke, out);
                out.push_str(",transparent ");
                crate::css::write_px(stroke, out);
                out.push_str(");background-size:");
                crate::css::write_px(spacing, out);
                out.push(' ');
                crate::css::write_px(spacing, out);
                out.push(';');
            }
            PatternKind::Stripes => {
                let angle = if pat.angle_deg().is_finite() { pat.angle_deg() } else { 45.0 };
                out.push_str("background-image:repeating-linear-gradient(");
                write_compact_num(angle, out);
                out.push_str("deg,");
                c.write_css(out);
                out.push_str(" 0,");
                c.write_css(out);
                out.push(' ');
                crate::css::write_px(stroke, out);
                out.push_str(",transparent ");
                crate::css::write_px(stroke, out);
                out.push_str(",transparent ");
                crate::css::write_px(spacing, out);
                out.push_str(");");
            }
            PatternKind::Rings => {
                let cx = if pat.center_x().is_finite() { pat.center_x().clamp(0.0, 1.0) } else { 0.5 };
                let cy = if pat.center_y().is_finite() { pat.center_y().clamp(0.0, 1.0) } else { 0.5 };
                let gap = (spacing - stroke).max(0.0);
                out.push_str("background-image:repeating-radial-gradient(circle at ");
                write_compact_num(cx * 100.0, out);
                out.push_str("% ");
                write_compact_num(cy * 100.0, out);
                out.push_str("%,transparent 0,transparent ");
                crate::css::write_px(gap, out);
                out.push(',');
                c.write_css(out);
                out.push(' ');
                crate::css::write_px(gap, out);
                out.push(',');
                c.write_css(out);
                out.push(' ');
                crate::css::write_px(spacing, out);
                out.push_str(");");
            }
        }
    }

    let ms = pat.mask_start();
    let me = pat.mask_end();
    if ms.is_finite() && me.is_finite() && me > ms {
        let angle = if pat.mask_angle_deg().is_finite() { pat.mask_angle_deg() } else { 180.0 };
        let s_pct = ms.clamp(0.0, 1.0) * 100.0;
        let e_pct = me.clamp(0.0, 1.0) * 100.0;
        for prop in ["mask-image:", "-webkit-mask-image:"] {
            out.push_str(prop);
            out.push_str("linear-gradient(");
            write_compact_num(angle, out);
            out.push_str("deg,transparent ");
            write_compact_num(s_pct, out);
            out.push_str("%,#000 ");
            write_compact_num(e_pct, out);
            out.push_str("%);");
        }
    }
}

pub(crate) fn write_backdrop_filter_css(blur_radius: f32, saturate: f32, out: &mut String) {
    let blur = if blur_radius.is_finite() { blur_radius.max(0.0) } else { 0.0 };
    let sat = if saturate.is_finite() { saturate.max(0.0) } else { 1.0 };
    let has_blur = blur > 0.0;
    let has_sat = (sat - 1.0).abs() > 1e-4;
    if !has_blur && !has_sat {
        return;
    }
    for prop in ["backdrop-filter:", "-webkit-backdrop-filter:"] {
        out.push_str(prop);
        if has_blur {
            out.push_str("blur(");
            crate::css::write_px(blur, out);
            out.push(')');
        }
        if has_sat {
            if has_blur {
                out.push(' ');
            }
            out.push_str("saturate(");
            write_compact_num(sat * 100.0, out);
            out.push_str("%)");
        }
        out.push(';');
    }
}

pub(crate) fn write_drop_shadow_css(
    offset_x: f32,
    offset_y: f32,
    blur_radius: f32,
    color: Rgba,
    out: &mut String,
) {
    let c = ColorRgba::from(color);
    if c.a == 0 {
        return;
    }
    let ox = if offset_x.is_finite() { offset_x } else { 0.0 };
    let oy = if offset_y.is_finite() { offset_y } else { 0.0 };
    let blur = if blur_radius.is_finite() { blur_radius.max(0.0) } else { 0.0 };
    out.push_str("filter:drop-shadow(");
    crate::css::write_px(ox, out);
    out.push(' ');
    crate::css::write_px(oy, out);
    out.push(' ');
    crate::css::write_px(blur, out);
    out.push(' ');
    c.write_css(out);
    out.push_str(");");
}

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

pub(super) fn write_patch_scroll_css(
    scw: &[nativeview_store::Word],
    scm: &[u32],
    has_sc: bool,
    out: &mut String,
) {
    if !has_sc || !nativeview_store::prop_written(scm, Scroll::FADING_EDGE_LENGTH) {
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

pub(super) fn write_patch_typography_css(
    tw: &[nativeview_store::Word],
    tm: &[u32],
    fv_id: Option<nativeview_store::ResourceId>,
    store: Option<&NodeStore>,
    out: &mut String,
) {
    if nativeview_store::prop_written(tm, Typography::COLOR) {
        out.push_str("color:");
        ColorRgba::from(Typography::COLOR.get(tw)).write_css(out);
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::FONT_SIZE) {
        out.push_str("font-size:");
        crate::css::write_px(super::canonical_f32(Typography::FONT_SIZE.get(tw)).max(1.0), out);
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_ALIGN) {
        out.push_str("text-align:");
        out.push_str(match Typography::TEXT_ALIGN.get(tw) {
            TextAlign::Start => "start",
            TextAlign::End => "end",
            TextAlign::Left => "left",
            TextAlign::Right => "right",
            TextAlign::Center => "center",
            TextAlign::Justify => "justify",
        });
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::FONT_WEIGHT) {
        out.push_str("font-weight:");
        write_u64(out, u64::from(Typography::FONT_WEIGHT.get(tw).clamp(1, 1000)));
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::FONT_STYLE) {
        write_font_style_css(Typography::FONT_STYLE.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::LETTER_SPACING) {
        out.push_str("letter-spacing:");
        crate::css::write_px(super::canonical_f32(Typography::LETTER_SPACING.get(tw)), out);
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_DECORATION) {
        write_text_decoration_css(Typography::TEXT_DECORATION.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_TRANSFORM) {
        write_text_transform_css(Typography::TEXT_TRANSFORM.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::USER_SELECT) {
        write_user_select_css(Typography::USER_SELECT.get(tw), out);
    }
    if let Some(id) = fv_id {
        out.push_str("font-variation-settings:");
        if let Some(v) = store.and_then(|s| (!id.is_none()).then(|| s.resource::<FontVariations>(id)).flatten()) {
            let _ = v.write_css(out);
        } else {
            out.push_str("normal");
        }
        out.push(';');
    }
}

/// `visual` is the patched Visual `(words, write mask)` when the patch touches the table.
pub(super) fn write_patch_corner_and_clip_css(
    visual: Option<(&[nativeview_store::Word], &[u32])>,
    clip_id: Option<nativeview_store::ResourceId>,
    border_shape_id: Option<nativeview_store::ResourceId>,
    store: Option<&NodeStore>,
    node: crate::patch_css::PatchNodeCtx,
    out: &mut String,
) {
    let has_border_shape_patch = border_shape_id.is_some();
    let (vw, vm) = visual.unwrap_or_default();
    if !has_border_shape_patch && nativeview_store::prop_written(vm, Visual::CORNER_CURVE) {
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
        write_border_shape_patch_decls(shape, ShapePatchCtx::new(visual.map(|(_, m)| m), clip_id.is_some(), node), out);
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
        let bs = active_box_shape(store, v.border_shape());
        let tier = bs.map_or(BoxShapeWebTier::None, classify_box_shape_web);
        let has_clip = active_box_shape(store, v.clip_path()).is_some();
        if v.border_width() > 0.0 {
            out.push_str("border:");
            crate::css::write_px(v.border_width(), out);
            if tier == BoxShapeWebTier::CustomHybrid {
                out.push_str(" solid transparent;");
            } else {
                out.push_str(" solid ");
                write_border_color(store, id, v, out);
                out.push(';');
            }
        }
        if tier == BoxShapeWebTier::CustomHybrid { write_custom_border_decls(store, id, v, out); }
        if let Some(shape) = bs && tier != BoxShapeWebTier::None {
            write_border_shape_node_decls(shape, !has_clip, out);
        } else {
            if v.border_radius() > 0.0 {
                out.push_str("border-radius:");
                crate::css::write_px(v.border_radius(), out);
                out.push(';');
            }
            if v.corner_curve() == CornerCurve::Continuous {
                out.push_str("corner-shape:squircle;");
            }
        }
        match v.color_scheme() {
            ColorSchemeHint::Auto => {}
            ColorSchemeHint::Light => out.push_str("color-scheme:light;"),
            ColorSchemeHint::Dark => out.push_str("color-scheme:dark;"),
        }
        let has_ow = v.outline_width().is_finite() && v.outline_width() > 0.0;
        let oc_slot = sem.map(|b| b.outline_color).filter(|s| s.is_some());
        let has_oc = oc_slot.is_some() || v.outline_color().a() > 0;
        match (has_ow, has_oc) {
            (true, true) => {
                out.push_str("outline:");
                crate::css::write_px(v.outline_width(), out);
                out.push_str(" solid ");
                if let Some(slot) = oc_slot {
                    write_semantic_color_var(slot, out);
                } else {
                    ColorRgba::from(v.outline_color()).write_css(out);
                }
                out.push(';');
            }
            (true, false) => {
                // Invisible in base state while establishing width/style so a state rule
                // patching only `outline-color` becomes visible.
                out.push_str("outline:");
                crate::css::write_px(v.outline_width(), out);
                out.push_str(" solid transparent;");
            }
            (false, true) => {
                // Invisible while `outline-style` is `none`, establishing `outline-color` so a
                // state rule patching only `outline-width` never falls back to `currentColor`.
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
        if !v.box_shadows().is_none()
            && let Some(shadows) = store.resource::<BoxShadows>(v.box_shadows())
            && !shadows.is_empty()
        {
            out.push_str("box-shadow:");
            crate::css::write_box_shadows(shadows.iter(), out);
            out.push(';');
        }
        if include_compositor {
            write_visual_compositor_decls(v, out);
        }
    }

    if let Some(ds) = store.try_row::<DropShadow>(id) {
        write_drop_shadow_css(ds.offset_x(), ds.offset_y(), ds.blur_radius(), ds.color(), out);
    }

    if let Some(pat) = store.try_row::<BackgroundPattern>(id) {
        write_background_pattern_css(pat, out);
    }

    if let Some(bf) = store.try_row::<BackdropFilter>(id) {
        write_backdrop_filter_css(bf.blur_radius(), bf.saturate(), out);
    }

    if let Some(sc) = store.try_row::<Scroll>(id) {
        match sc.axes() {
            ScrollAxes::Vertical => out.push_str("overflow-y:auto;overflow-x:clip;"),
            ScrollAxes::Horizontal => out.push_str("overflow-x:auto;overflow-y:clip;"),
            ScrollAxes::Both => out.push_str("overflow:auto;"),
            ScrollAxes::None => out.push_str("overflow:hidden;"),
        }
        if sc.paging() {
            match sc.axes() {
                ScrollAxes::Horizontal => out.push_str("scroll-snap-type:x mandatory;"),
                ScrollAxes::Vertical => out.push_str("scroll-snap-type:y mandatory;"),
                ScrollAxes::Both => out.push_str("scroll-snap-type:both mandatory;"),
                ScrollAxes::None => {}
            }
        }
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
            let family = t.font_family();
            if family.trim().is_empty() {
                out.push_str("font-family:initial;");
            } else if is_safe_font_family(family) {
                out.push_str("font-family:");
                out.push_str(family.trim());
                out.push(';');
            }
        }
        if t.is_font_style_explicit() {
            write_font_style_css(t.font_style(), out);
        }
        if t.is_text_align_explicit() {
            match t.text_align() {
                TextAlign::Start => out.push_str("text-align:start;"),
                TextAlign::End => out.push_str("text-align:end;"),
                TextAlign::Left => out.push_str("text-align:left;"),
                TextAlign::Right => out.push_str("text-align:right;"),
                TextAlign::Center => out.push_str("text-align:center;"),
                TextAlign::Justify => out.push_str("text-align:justify;"),
            }
        }
        if t.is_text_decoration_explicit() {
            write_text_decoration_css(t.text_decoration(), out);
        }
        if t.is_text_transform_explicit() {
            write_text_transform_css(t.text_transform(), out);
        }
        // Single-line `NoWrap` uses standard ellipsis (`-webkit-line-clamp:1` + `nowrap` breaks in Chromium).
        if t.is_max_lines_explicit() && let Some(max_lines) = t.max_lines() {
            if max_lines.get() == 1 && t.is_white_space_explicit() && t.white_space() == WhiteSpace::NoWrap {
                out.push_str("display:block;overflow:hidden;text-overflow:ellipsis;");
            } else {
                out.push_str("display:-webkit-box;-webkit-box-orient:vertical;overflow:hidden;-webkit-line-clamp:");
                write_u64(out, u64::from(max_lines.get()));
                out.push(';');
            }
        }
        if t.is_user_select_explicit() {
            write_user_select_css(t.user_select(), out);
        }
        if t.is_font_variations_explicit() {
            out.push_str("font-variation-settings:");
            if let Some(v) = store.resource::<FontVariations>(t.font_variations()) {
                let _ = v.write_css(out);
            } else {
                out.push_str("normal");
            }
            out.push(';');
        }
    }

    if include_compositor
        && let Some(tf) = store.try_row::<Transform>(id)
    {
        write_transform_css(tf, out);
    }

    let _ = TextContent::KEY;
}

/// Emits CSS `font-style` declaration for `style`.
#[inline]
pub fn write_font_style_css(style: FontStyle, out: &mut String) {
    out.push_str(match style {
        FontStyle::Normal => "font-style:normal;",
        FontStyle::Italic => "font-style:italic;",
        FontStyle::Oblique => "font-style:oblique;",
    });
}

/// Emits CSS `text-transform` declaration for `transform`.
#[inline]
pub fn write_text_transform_css(transform: nativeview_tables::tables::TextTransform, out: &mut String) {
    use nativeview_tables::tables::TextTransform;
    out.push_str(match transform {
        TextTransform::None => "text-transform:none;",
        TextTransform::Uppercase => "text-transform:uppercase;",
        TextTransform::Lowercase => "text-transform:lowercase;",
        TextTransform::Capitalize => "text-transform:capitalize;",
    });
}

/// Emits CSS `text-decoration-line` declaration for `deco` (`none` when empty so `:hover` /
/// responsive patches can clear a base underline or strikethrough).
#[inline]
pub fn write_text_decoration_css(deco: TextDecoration, out: &mut String) {
    if deco.is_empty() {
        out.push_str("text-decoration-line:none;");
        return;
    }
    out.push_str("text-decoration-line:");
    let mut first = true;
    for (flag, kw) in [
        (TextDecoration::UNDERLINE, "underline"),
        (TextDecoration::OVERLINE, "overline"),
        (TextDecoration::LINE_THROUGH, "line-through"),
    ] {
        if deco.contains(flag) {
            if !first {
                out.push(' ');
            }
            out.push_str(kw);
            first = false;
        }
    }
    out.push(';');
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

/// `Interaction` inline CSS shared by the DOM and SSR paths: `pointer-events` and `touch-action`
/// (the browser runs the gesture arena on the Web).
#[inline]
pub fn write_interaction_css(inter: InteractionRef<'_>, out: &mut String) {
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

/// Appends standard and `-webkit-` `user-select` CSS declarations for `mode` into `out`.
pub fn write_user_select_css(mode: UserSelect, out: &mut String) {
    let kw = mode.keyword();
    out.push_str("user-select:");
    out.push_str(kw);
    out.push_str(";-webkit-user-select:");
    out.push_str(kw);
    out.push(';');
}

/// Appends CSS `transform` and `transform-origin` declarations for `tf` into `out`.
pub fn write_transform_css(tf: nativeview_tables::tables::TransformRef<'_>, out: &mut String) {
    let tf = nativeview_tables::transform::Transform2D {
        translate_x: tf.translate_x(),
        translate_y: tf.translate_y(),
        scale_x: tf.scale_x(),
        scale_y: tf.scale_y(),
        rotate_deg: tf.rotate_deg(),
        origin_x: tf.origin_x(),
        origin_y: tf.origin_y(),
    };
    crate::css::write_transform_decls(&tf, false, out);
}

/// Validates a CSS `font-family` list against CSS injection, comments, unbalanced quotes, and
/// `<style>` breakout characters.
#[inline]
pub(crate) fn is_safe_font_family(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return false;
    }
    if trimmed.bytes().any(|b| {
        b < 0x20
            || b == 0x7F
            || matches!(
                b,
                b';' | b'{' | b'}' | b'<' | b'>' | b'\\' | b'@' | b'(' | b')' | b'/' | b'*'
            )
    }) {
        return false;
    }
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            return false;
        }
        let bytes = p.as_bytes();
        if bytes[0] == b'"' || bytes[0] == b'\'' {
            let q = bytes[0];
            if bytes.len() < 3 || bytes[bytes.len() - 1] != q {
                return false;
            }
            let inner = &p[1..p.len() - 1];
            if inner.trim().is_empty() || inner.contains('"') || inner.contains('\'') {
                return false;
            }
        } else {
            if p.contains('"') || p.contains('\'') {
                return false;
            }
            for tok in p.split_ascii_whitespace() {
                if !tok
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                {
                    return false;
                }
            }
        }
    }
    true
}
