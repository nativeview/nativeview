//! Vector glyph-outline text and rich paragraph emission over `nativeview-text`.

mod cache;
mod decor;

pub(crate) use cache::TextShapingCache;

use nativeview_abi::{ColorRgba, NvFontSetting};
use nativeview_compositor::SceneParagraph;
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::{CornerCurve, TextAlign};
use nativeview_text::{
    CosmicTextEngine, effective_paragraph_align, for_each_bitmap_cell_in_glyph, for_each_bitmap_glyph_pass, OutlineCommand, sanitize_font_size, sanitize_font_weight, ShapedParagraph, ShapedRuns, TextDecorStroke,
};

use super::defs::DefRegistry;
use super::primitives::{intern_rrect_clip, paint_border_rrect};
use super::writer::{
    open_ref_group, write_fill_attrs, write_font_coord, write_num, write_scale,
};
use decor::{emit_decor_stroke, emit_offset_rect};

const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgba(59, 130, 246, 220);

/// Emits a plain single-run string at `rect` as deduplicated vector glyph outlines.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_plain_text(
    defs: &mut DefRegistry,
    body: &mut String,
    cache: &mut TextShapingCache,
    engine: Option<&CosmicTextEngine>,
    rect: LayoutRect,
    text: &str,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    color: ColorRgba,
) {
    if text.is_empty() || !rect.is_finite_non_empty() || color.a == 0 {
        return;
    }
    let Some(engine) = engine.filter(|e| e.has_system_fonts()) else {
        paint_bitmap_fallback(defs, body, rect, text, font_size, font_weight, text_align, color);
        return;
    };
    let weight = sanitize_font_weight(font_weight);
    let runs = cache.get_or_shape_plain(engine, text, font_size, weight, text_align, rect.width);
    if runs.glyphs.is_empty() {
        return;
    }
    let needs_clip = plain_text_needs_clip(rect, runs);
    let mut clip_open = false;
    let mut group_open = false;
    let mut active_scale_bits = 0u32;
    let mut active_scale = 0.0f32;

    for g in &runs.glyphs {
        let Some((outline, scale)) =
            engine.glyph_outline_scaled(g.font_id, g.glyph_id.raw(), g.font_size, weight, &[])
        else {
            continue;
        };
        if outline.is_empty() || !scale.is_finite() || scale <= 0.0 {
            continue;
        }
        if needs_clip && !clip_open {
            open_rect_clip(defs, body, rect);
            clip_open = true;
        }
        let scale_bits = scale.to_bits();
        if !group_open || scale_bits != active_scale_bits {
            if group_open {
                body.push_str("</g>");
            }
            open_glyph_group(body, rect.x, rect.y, scale, color);
            group_open = true;
            active_scale_bits = scale_bits;
            active_scale = scale;
        }
        let def_id = defs.intern_glyph(outline.key, |out| {
            write_outline_commands(out, &outline.commands);
        });
        emit_glyph_use(
            body,
            defs.id_prefix(),
            def_id.index,
            g.x / active_scale,
            -g.y / active_scale,
        );
    }
    if group_open {
        body.push_str("</g>");
    }
    if clip_open {
        body.push_str("</g>");
    }
}

/// Emits a rich multi-run [`SceneParagraph`] at `rect`: inline backgrounds, deduplicated vector
/// glyph outlines, text decorations, and focus rings.
pub(crate) fn paint_paragraph(
    defs: &mut DefRegistry,
    body: &mut String,
    cache: &mut TextShapingCache,
    engine: Option<&CosmicTextEngine>,
    rect: LayoutRect,
    para: &SceneParagraph,
) {
    if para.text.is_empty() || para.runs.is_empty() || !rect.is_finite_non_empty() {
        return;
    }
    let Some(engine) = engine.filter(|e| e.has_system_fonts()) else {
        paint_paragraph_bitmap_fallback(defs, body, rect, para);
        return;
    };
    let Some(shaped) = cache.get_or_shape_paragraph(engine, para, rect.width) else {
        paint_paragraph_bitmap_fallback(defs, body, rect, para);
        return;
    };
    if shaped.bg_rects.is_empty()
        && shaped.glyphs.is_empty()
        && shaped.decor_rects.is_empty()
        && shaped.focus_rects.is_empty()
    {
        return;
    }

    let needs_clip = paragraph_needs_clip(rect, para, shaped);
    if needs_clip {
        open_rect_clip(defs, body, rect);
    }

    for &(r, c) in &shaped.bg_rects {
        emit_offset_rect(body, rect, r, c);
    }
    if TextDecorStroke::visible(&shaped.decor_rects, rect.height, false).next().is_some() {
        // Outside the clip: an underline may lie below the box (`text-underline-offset`).
        if needs_clip {
            body.push_str("</g>");
        }
        emit_lines(body, rect, &shaped.decor_rects, false);
        if needs_clip {
            open_rect_clip(defs, body, rect);
        }
    }

    let mut group_open = false;
    let mut active_color = ColorRgba::TRANSPARENT;
    let mut active_scale_bits = 0u32;
    let mut active_scale = 0.0f32;

    for g in &shaped.glyphs {
        if g.color.a == 0 {
            continue;
        }
        let variations: &[NvFontSetting] = para.run_variations(g.run_idx as usize);
        let Some((outline, scale)) = engine.glyph_outline_scaled(
            g.font_id,
            g.glyph_id.raw(),
            g.font_size,
            g.font_weight,
            variations,
        ) else {
            continue;
        };
        if outline.is_empty() || !scale.is_finite() || scale <= 0.0 {
            continue;
        }
        let scale_bits = scale.to_bits();
        if !group_open || g.color != active_color || scale_bits != active_scale_bits {
            if group_open {
                body.push_str("</g>");
            }
            open_glyph_group(body, rect.x, rect.y, scale, g.color);
            group_open = true;
            active_color = g.color;
            active_scale_bits = scale_bits;
            active_scale = scale;
        }
        let def_id = defs.intern_glyph(outline.key, |out| {
            write_outline_commands(out, &outline.commands);
        });
        emit_glyph_use(
            body,
            defs.id_prefix(),
            def_id.index,
            g.x / active_scale,
            -g.y / active_scale,
        );
    }
    if group_open {
        body.push_str("</g>");
    }

    for &r in &shaped.focus_rects {
        let dst = LayoutRect { x: rect.x + r.x, y: rect.y + r.y, width: r.width, height: r.height };
        paint_border_rrect(body, dst, 2.0, 1.5, FOCUS_RING_COLOR, CornerCurve::Circular);
    }

    if needs_clip {
        body.push_str("</g>");
    }

    emit_lines(body, rect, &shaped.decor_rects, true);
}

/// Writes the lines of text that lie over the glyphs, or those behind them.
fn emit_lines(body: &mut String, rect: LayoutRect, strokes: &[TextDecorStroke], over_text: bool) {
    for s in TextDecorStroke::visible(strokes, rect.height, over_text) {
        let (x0, x1) = (s.rect.x.max(0.0), (s.rect.x + s.rect.width).min(rect.width));
        let visible = LayoutRect { x: x0, width: x1 - x0, ..s.rect };
        emit_decor_stroke(body, rect, TextDecorStroke { rect: visible, ..s });
    }
}

#[inline]
fn glyph_may_overflow_rect(rect: LayoutRect, gx: f32, gy: f32, font_size: f32) -> bool {
    let fs = font_size.max(0.0);
    gx < -0.5
        || gx + fs * 1.05 > rect.width + 0.5
        || gy - fs * 0.95 < -0.5
        || gy + fs * 0.30 > rect.height + 0.5
}

fn plain_text_needs_clip(rect: LayoutRect, runs: &ShapedRuns) -> bool {
    if runs.max_line_width > rect.width + 0.5 || runs.total_height > rect.height + 0.5 {
        return true;
    }
    runs.glyphs
        .iter()
        .any(|g| glyph_may_overflow_rect(rect, g.x, g.y, g.font_size))
}

fn paragraph_needs_clip(rect: LayoutRect, para: &SceneParagraph, shaped: &ShapedParagraph) -> bool {
    if para.span.max_lines > 0 {
        return true;
    }
    for &(r, _) in &shaped.bg_rects {
        if r.x < -0.5
            || r.y < -0.5
            || r.x + r.width > rect.width + 0.5
            || r.y + r.height > rect.height + 0.5
        {
            return true;
        }
    }
    for &r in &shaped.focus_rects {
        if r.x - 1.5 < -0.5
            || r.y - 1.5 < -0.5
            || r.x + r.width + 1.5 > rect.width + 0.5
            || r.y + r.height + 1.5 > rect.height + 0.5
        {
            return true;
        }
    }
    shaped
        .glyphs
        .iter()
        .any(|g| glyph_may_overflow_rect(rect, g.x, g.y, g.font_size))
}

fn open_rect_clip(defs: &mut DefRegistry, body: &mut String, rect: LayoutRect) {
    let clip_id = intern_rrect_clip(defs, rect, 0.0, CornerCurve::Circular);
    open_ref_group(body, defs.id_prefix(), "clip-path", clip_id);
}

#[inline]
fn open_glyph_group(body: &mut String, rx: f32, ry: f32, scale: f32, color: ColorRgba) {
    body.push_str("<g");
    write_fill_attrs(body, color);
    body.push_str(" transform=\"translate(");
    write_num(body, rx);
    body.push(' ');
    write_num(body, ry);
    body.push_str(") scale(");
    write_scale(body, scale);
    body.push(' ');
    write_scale(body, -scale);
    body.push_str(")\">");
}

#[inline]
fn emit_glyph_use(body: &mut String, id_prefix: &str, id: u32, ux: f32, uy: f32) {
    use core::fmt::Write as _;
    body.push_str("<use href=\"#");
    body.push_str(id_prefix);
    let _ = write!(body, "p{id}\" x=\"");
    write_font_coord(body, ux);
    body.push_str("\" y=\"");
    write_font_coord(body, uy);
    body.push_str("\"/>");
}

fn write_outline_commands(out: &mut String, commands: &[OutlineCommand]) {
    for &cmd in commands {
        match cmd {
            OutlineCommand::MoveTo { x, y } => {
                out.push('M');
                write_font_coord(out, x);
                out.push(' ');
                write_font_coord(out, y);
            }
            OutlineCommand::LineTo { x, y } => {
                out.push('L');
                write_font_coord(out, x);
                out.push(' ');
                write_font_coord(out, y);
            }
            OutlineCommand::QuadTo { cx, cy, x, y } => {
                out.push('Q');
                write_font_coord(out, cx);
                out.push(' ');
                write_font_coord(out, cy);
                out.push(' ');
                write_font_coord(out, x);
                out.push(' ');
                write_font_coord(out, y);
            }
            OutlineCommand::CurveTo { cx0, cy0, cx1, cy1, x, y } => {
                out.push('C');
                write_font_coord(out, cx0);
                out.push(' ');
                write_font_coord(out, cy0);
                out.push(' ');
                write_font_coord(out, cx1);
                out.push(' ');
                write_font_coord(out, cy1);
                out.push(' ');
                write_font_coord(out, x);
                out.push(' ');
                write_font_coord(out, y);
            }
            OutlineCommand::Close => out.push('Z'),
        }
    }
}

fn paint_paragraph_bitmap_fallback(
    defs: &mut DefRegistry,
    body: &mut String,
    rect: LayoutRect,
    para: &SceneParagraph,
) {
    let r0 = &para.runs[0];
    let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
    paint_bitmap_fallback(
        defs,
        body,
        rect,
        &para.text,
        sanitize_font_size(r0.font_size),
        sanitize_font_weight(r0.font_weight),
        align,
        ColorRgba::from_u32(r0.color),
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_bitmap_fallback(
    defs: &mut DefRegistry,
    body: &mut String,
    rect: LayoutRect,
    text: &str,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    color: ColorRgba,
) {
    if text.is_empty() || !rect.is_finite_non_empty() || color.a == 0 {
        return;
    }
    let fs = sanitize_font_size(font_size);
    let weight = sanitize_font_weight(font_weight);
    open_rect_clip(defs, body, rect);
    let mark = body.len();
    body.push_str("<path d=\"");
    let mut any = false;
    for_each_bitmap_glyph_pass(rect, text, fs, weight, text_align, |gx, gy, gw, gh, bitmap| {
        for_each_bitmap_cell_in_glyph(gx, gy, gw, gh, bitmap, |rx, ry, cw, ch| {
            any = true;
            body.push('M');
            write_num(body, rx);
            body.push(' ');
            write_num(body, ry);
            body.push('h');
            write_num(body, cw);
            body.push('v');
            write_num(body, ch);
            body.push('h');
            write_num(body, -cw);
            body.push('Z');
        });
    });
    if any {
        body.push('"');
        write_fill_attrs(body, color);
        body.push_str("/></g>");
    } else {
        body.truncate(mark);
        body.push_str("</g>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::ColorRgba;
    use nativeview_engine::LayoutRect;
    use nativeview_tables::tables::{TextAlign, TextDecorationStyle};

    #[test]
    fn zero_and_subpixel_thickness_decorations_emit_a_one_unit_hairline() {
        let origin = LayoutRect { x: 0., y: 0., width: 100., height: 20. };
        for thickness in [0.0f32, 0.1] {
            let rect = LayoutRect { x: 0., y: 16., width: 40., height: thickness };
            for style in [
                TextDecorationStyle::Solid,
                TextDecorationStyle::Double,
                TextDecorationStyle::Dotted,
                TextDecorationStyle::Dashed,
                TextDecorationStyle::Wavy,
            ] {
                let mut out = String::new();
                decor::emit_decor_stroke(
                    &mut out,
                    origin,
                    TextDecorStroke {
                        rect, baseline: 14., color: ColorRgba::BLACK, style, over_text: false,
                        double_dir: 1, double_pitch: 0.0,
                    },
                );
                assert!(!out.is_empty(), "thickness {thickness} {style:?} dropped decoration");
                match style {
                    TextDecorationStyle::Solid | TextDecorationStyle::Double => {
                        assert!(out.contains("height=\"1\""), "thickness {thickness} {style:?}: {out}");
                    }
                    _ => {
                        assert!(out.contains("stroke-width=\"1\""), "thickness {thickness} {style:?}: {out}");
                    }
                }
            }
        }
    }

    #[test]
    fn wavy_decorations_are_bounded_by_the_serializable_geometry() {
        let mut out = String::new();
        let rect = LayoutRect {x: 0., y:0.,width:100.,height:2.};
        let origin = LayoutRect{x:2_000_000., ..rect};
        decor::emit_decor_stroke(&mut out,origin,TextDecorStroke{
            rect, baseline: 0., color:ColorRgba::BLACK,style:TextDecorationStyle::Wavy, over_text: false,
            double_dir: 1, double_pitch: 0.0,
        });
        assert!(out.is_empty(),"fully unrepresentable wave {out}");
    }

    #[test]
    fn decor_ignores_non_finite_origin_without_emitting_or_looping() {
        let rect = LayoutRect { x: 0., y: 0., width: 100., height: 2. };
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for origin in [
                LayoutRect { x: bad, y: 0., width: 100., height: 20. },
                LayoutRect { x: 0., y: bad, width: 100., height: 20. },
            ] {
                for style in [
                    TextDecorationStyle::Solid,
                    TextDecorationStyle::Double,
                    TextDecorationStyle::Dotted,
                    TextDecorationStyle::Dashed,
                    TextDecorationStyle::Wavy,
                ] {
                    let mut out = String::new();
                    decor::emit_decor_stroke(
                        &mut out,
                        origin,
                        TextDecorStroke {
                            rect, baseline: 0., color: ColorRgba::BLACK, style, over_text: false,
                            double_dir: 1, double_pitch: 0.0,
                        },
                    );
                    assert!(out.is_empty(), "non-finite origin {origin:?} {style:?} emitted: {out}");
                }
                let mut out = String::new();
                decor::emit_offset_rect(&mut out, origin, rect, ColorRgba::BLACK);
                assert!(out.is_empty(), "non-finite offset rect emitted: {out}");
            }
        }
    }

    #[cfg(not(target_arch="wasm32"))]
    #[test]
    fn crossing_the_wrap_threshold_does_not_reuse_the_previous_line_breaks() {
        let engine=nativeview_export_fonts::bundled_export_text_engine();
        let mut cache=TextShapingCache::default();
        for n in 10..110 {
            cache.clear();
            let shape = |cache: &mut TextShapingCache, width| {
                cache.get_or_shape_plain(&engine,"אבג ABC\nhello world",14.,400,TextAlign::Right,width).total_height
            };
            let narrow = shape(&mut cache,n as f32 + 0.74);
            let wide = shape(&mut cache,n as f32 + 0.76);
            let fresh = shape(&mut TextShapingCache::default(),n as f32 + 0.76);
            assert_eq!(wide,fresh,"wrap threshold {n}, previous height {narrow}");
        }
    }
}
