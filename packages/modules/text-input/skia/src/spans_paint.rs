//! Multi-span styled text shaping and direct Skia painting for `nv.text_input` (`TextInputSpans`).
//!
//! Draws per-span background highlight rounded rects, colored/weighted/italic/monospace glyphs
//! as Skia `TextBlob`s, and underline / strikethrough decorations, from the same shaped text that
//! caret and selection are measured with.

use cosmic_text::LayoutGlyph;
use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{
    line_height_for, sanitize_font_weight, to_skia_color, DirectPaintCtx, PluginTextStyle,
};
use nativeview_engine::LayoutRect;
use nativeview_layout::paragraph_start_byte;
use nativeview_store::Rgba;
use nativeview_text_input::{clamp_span_to_text, TextInputSpan, TextInputSpansView};

use crate::geometry::FieldText;
use crate::paint::fill_rrect;
use skia_safe::{Paint, PaintStyle, Point, TextBlobBuilder};

/// Partitions `text` into contiguous non-overlapping styled/unstyled runs, adjusting span offsets
/// when an active IME preedit slice is spliced into `text` at `preedit_range`.
fn build_text_runs<'a>(
    text: &'a str,
    spans: TextInputSpansView<'_>,
    preedit_range: Option<(usize, usize)>,
) -> Vec<(&'a str, Option<TextInputSpan>)> {
    let mut adjusted: Vec<TextInputSpan> = Vec::with_capacity(spans.len() + 1);
    match preedit_range {
        None => {
            for span in spans.iter() {
                adjusted.push(span);
            }
        }
        Some((p_start, p_end)) => {
            let p_len = p_end.saturating_sub(p_start) as u32;
            let p_start_u32 = p_start as u32;
            for span in spans.iter() {
                if span.end_byte <= p_start_u32 {
                    adjusted.push(span);
                } else if span.start_byte >= p_start_u32 {
                    adjusted.push(TextInputSpan {
                        start_byte: span.start_byte.saturating_add(p_len),
                        end_byte: span.end_byte.saturating_add(p_len),
                        ..span
                    });
                } else {
                    if span.start_byte < p_start_u32 {
                        adjusted.push(TextInputSpan {
                            end_byte: p_start_u32,
                            ..span
                        });
                    }
                    let tail_start = p_start_u32.saturating_add(p_len);
                    let tail_end = span.end_byte.saturating_add(p_len);
                    if tail_start < tail_end {
                        adjusted.push(TextInputSpan {
                            start_byte: tail_start,
                            end_byte: tail_end,
                            ..span
                        });
                    }
                }
            }
        }
    }

    let mut runs: Vec<(&'a str, Option<TextInputSpan>)> = Vec::with_capacity(adjusted.len() * 2 + 1);
    let mut cursor = 0usize;
    for span in adjusted {
        let Some((s, e)) = clamp_span_to_text(span, text) else {
            continue;
        };
        if s < cursor {
            continue;
        }
        if s > cursor {
            runs.push((&text[cursor..s], None));
        }
        runs.push((&text[s..e], Some(span)));
        cursor = e;
    }
    if cursor < text.len() {
        runs.push((&text[cursor..], None));
    }
    runs
}

#[derive(Debug, Clone, Copy)]
struct ShapedSpanGlyph {
    font_id: cosmic_text::fontdb::ID,
    glyph_id: u16,
    font_size: f32,
    font_weight: u16,
    color: ColorRgba,
    x: f32,
    y: f32,
}

/// Paints the text of `field` with its `spans`: backgrounds, colors, weights, slants, monospace
/// glyphs, underlines, and strikethroughs.
///
/// Returns `false`, having painted nothing, when no font is installed and no span styles the text:
/// the caller then draws it with the built-in bitmap letters.
pub(crate) fn draw_field_text(
    ctx: &mut DirectPaintCtx<'_>,
    field: &FieldText<'_>,
    spans: Option<TextInputSpansView<'_>>,
    base_color: Rgba,
) -> bool {
    let text = field.shown();
    let (origin_x, origin_y) = field.origin();
    let (style, ranges) = field.style();
    let (font_size, font_family) = (style.font_size, style.font_family);
    let base_rgba = ColorRgba::from(base_color);
    let base_w = sanitize_font_weight(style.font_weight);
    let lh = line_height_for(font_size);
    let preedit = field.preedit().map(|p| (p.start, p.end));
    let runs = match spans {
        Some(spans) => build_text_runs(text, spans, preedit),
        None => vec![(text, None)],
    };

    if !ctx.text_engine().has_system_fonts() {
        if !runs.iter().any(|(_, sp)| sp.is_some_and(TextInputSpan::has_style)) {
            return false;
        }
        // Graceful fallback when no OS fonts are installed (e.g. minimal CI container):
        // paint background highlights + colored segments linearly with bitmap font metrics.
        let mut cursor_x = origin_x;
        let char_w = (font_size * 0.6).max(4.0);
        for (slice, opt_span) in &runs {
            let seg_w = (slice.chars().count() as f32) * char_w;
            let fg = opt_span
                .and_then(TextInputSpan::color)
                .unwrap_or(base_rgba);
            if let Some(bg) = opt_span.and_then(TextInputSpan::background) {
                fill_rrect(
                    ctx.target(),
                    LayoutRect {
                        x: cursor_x,
                        y: origin_y,
                        width: seg_w,
                        height: lh,
                    },
                    3.0,
                    bg,
                );
            }
            ctx.draw_text_styled(
                slice,
                cursor_x,
                origin_y,
                PluginTextStyle {
                    font_size,
                    font_weight: opt_span
                        .filter(|s| s.font_weight > 0)
                        .map_or(base_w, |s| sanitize_font_weight(s.font_weight)),
                    color: Rgba::new(fg.r, fg.g, fg.b, fg.a),
                    monospace: opt_span.is_some_and(|s| s.flags.monospace()),
                },
                font_family,
                None,
            );
            if let Some(sp) = opt_span {
                let thickness = (font_size * 0.075).max(1.0);
                if sp.flags.underline() {
                    fill_rrect(
                        ctx.target(),
                        LayoutRect {
                            x: cursor_x,
                            y: origin_y + font_size * 1.12,
                            width: seg_w,
                            height: thickness,
                        },
                        0.0,
                        fg,
                    );
                }
                if sp.flags.strikethrough() {
                    fill_rrect(
                        ctx.target(),
                        LayoutRect {
                            x: cursor_x,
                            y: origin_y + font_size * 0.62,
                            width: seg_w,
                            height: thickness,
                        },
                        0.0,
                        fg,
                    );
                }
            }
            cursor_x += seg_w;
        }
        return true;
    }

    let mut bg_rects: Vec<(LayoutRect, ColorRgba)> = Vec::new();
    let mut decor_rects: Vec<(LayoutRect, ColorRgba)> = Vec::new();
    let mut glyphs: Vec<ShapedSpanGlyph> = Vec::new();

    // End of every run in the text, to find the run of a glyph.
    let mut ends = Vec::with_capacity(runs.len());
    for (part, _) in &runs {
        ends.push(ends.last().copied().unwrap_or(0) + part.len());
    }
    let engine = ctx.text_engine();
    engine.with_shaped_text(text, style, ranges, field.wrap_width(), |buffer| {
        for layout_run in buffer.layout_runs() {
            let line_top = layout_run.line_top;
            let line_y = layout_run.line_y;
            let line_h = layout_run.line_height;
            let lg = layout_run.glyphs;
            let base = paragraph_start_byte(text, layout_run.line_i);
            let run_of = |g: &LayoutGlyph| ends.partition_point(|&end| end <= base + g.start);

            // Collect per-span background highlight and underline/strikethrough segments on this line.
            let mut i = 0usize;
            while i < lg.len() {
                let run_idx = run_of(&lg[i]);
                let mut x0 = lg[i].x;
                let mut x1 = x0 + lg[i].w.max(0.0);
                let mut j = i + 1;
                while j < lg.len() && run_of(&lg[j]) == run_idx {
                    x0 = x0.min(lg[j].x);
                    x1 = x1.max(lg[j].x + lg[j].w.max(0.0));
                    j += 1;
                }
                let seg_w = x1 - x0;
                if seg_w > 0.0
                    && seg_w.is_finite()
                    && let Some((_, Some(sp))) = runs.get(run_idx)
                {
                    if let Some(bg) = sp.background()
                        && bg.a > 0
                    {
                        bg_rects.push((
                            LayoutRect {
                                x: origin_x + x0,
                                y: origin_y + line_top,
                                width: seg_w,
                                height: line_h,
                            },
                            bg,
                        ));
                    }
                    let fg = sp.color().unwrap_or(base_rgba);
                    if fg.a > 0 {
                        let thickness = (font_size * 0.075).max(1.0);
                        if sp.flags.underline() {
                            decor_rects.push((
                                LayoutRect {
                                    x: origin_x + x0,
                                    y: origin_y + line_y + (font_size * 0.14).max(1.5),
                                    width: seg_w,
                                    height: thickness,
                                },
                                fg,
                            ));
                        }
                        if sp.flags.strikethrough() {
                            decor_rects.push((
                                LayoutRect {
                                    x: origin_x + x0,
                                    y: origin_y + line_y - font_size * 0.30,
                                    width: seg_w,
                                    height: thickness,
                                },
                                fg,
                            ));
                        }
                    }
                }
                i = j;
            }

            // Collect shaped glyphs with per-run color and weight.
            for g in lg {
                let opt_span = runs.get(run_of(g)).and_then(|(_, sp)| *sp);
                let fg = opt_span.and_then(TextInputSpan::color).unwrap_or(base_rgba);
                if fg.a == 0 {
                    continue;
                }
                let weight = opt_span
                    .filter(|sp| sp.font_weight > 0)
                    .map_or(base_w, |sp| sanitize_font_weight(sp.font_weight));
                let gx = g.x + g.font_size * g.x_offset;
                let gy = line_y + g.y - g.font_size * g.y_offset;
                if gx.is_finite() && gy.is_finite() && g.font_size.is_finite() {
                    glyphs.push(ShapedSpanGlyph {
                        font_id: g.font_id,
                        glyph_id: g.glyph_id,
                        font_size: g.font_size,
                        font_weight: weight,
                        color: fg,
                        x: gx,
                        y: gy,
                    });
                }
            }
        }

    });

    // Group glyphs by `(color, font_id, font_size, font_weight)` in O(G log G) and build one
    // `TextBlob` per distinct color in a single linear pass, resolving fonts through the
    // presenter's shared typeface LRU after the `FontSystem` lock is released.
    glyphs.sort_unstable_by_key(|g| (g.color.to_u32(), g.font_id, g.font_size.to_bits(), g.font_weight));
    let mut color_blobs = Vec::new();
    let mut i = 0usize;
    while i < glyphs.len() {
        let color = glyphs[i].color;
        let mut builder = TextBlobBuilder::new();
        while i < glyphs.len() && glyphs[i].color == color {
            let (fid, fs_bits, fw) = (glyphs[i].font_id, glyphs[i].font_size.to_bits(), glyphs[i].font_weight);
            let mut j = i + 1;
            while j < glyphs.len()
                && glyphs[j].color == color
                && glyphs[j].font_id == fid
                && glyphs[j].font_size.to_bits() == fs_bits
                && glyphs[j].font_weight == fw
            {
                j += 1;
            }
            if let Some(font) = ctx.shaped_run_font(fid, fw, glyphs[i].font_size) {
                let slice = &glyphs[i..j];
                let (dst_g, dst_p) = builder.alloc_run_pos(&font, slice.len(), None);
                for (k, sg) in slice.iter().enumerate() {
                    dst_g[k] = sg.glyph_id;
                    dst_p[k] = Point::new(sg.x, sg.y);
                }
            }
            i = j;
        }
        if let Some(blob) = builder.make() {
            color_blobs.push((color, blob));
        }
    }

    let canvas = ctx.target();
    for (bg_rect, bg_color) in bg_rects {
        fill_rrect(canvas, bg_rect, 3.0, bg_color);
    }
    let mut text_paint = Paint::default();
    text_paint.set_anti_alias(true).set_style(PaintStyle::Fill);
    for (color, blob) in color_blobs {
        text_paint.set_color(to_skia_color(color));
        canvas.draw_text_blob(&blob, (origin_x, origin_y), &text_paint);
    }
    for (decor_rect, decor_color) in decor_rects {
        fill_rrect(canvas, decor_rect, 0.0, decor_color);
    }
    true
}
