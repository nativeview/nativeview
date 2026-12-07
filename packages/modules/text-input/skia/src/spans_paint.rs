//! Multi-span styled text shaping and direct Skia painting for `nv.text_input` (`TextInputSpans`).
//!
//! Draws per-span background highlight rounded rects, colored/weighted/italic/monospace glyphs
//! via `cosmic_text::Buffer::set_rich_text` + Skia `TextBlob`, and baseline underline /
//! strikethrough decorations while preserving exact single-line and multiline geometry.

use std::cell::RefCell;

use cosmic_text::{Align, Attrs, Buffer, Family, Metrics, Shaping, Style, Weight, Wrap};
use nativeview_abi::hash::HashMap;
use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{
    to_skia_color, DirectPaintCtx, PluginTextStyle, DEFAULT_FONT_WEIGHT,
};
use nativeview_engine::LayoutRect;
use nativeview_store::Rgba;
use nativeview_text_input::{clamp_span_to_text, TextInputSpan, TextInputSpansView};
use skia_safe::font::Edging;
use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
use skia_safe::{
    Canvas, Data, Font, FontArguments, FontHinting, FontMgr, Paint, PaintStyle, Point, RRect, Rect,
    TextBlobBuilder, Typeface,
};

const LINE_HEIGHT_MULTIPLIER: f32 = 1.35;
const MAX_CACHED_SPAN_TYPEFACES: usize = 64;
const BITMAP_COLOR_FONT_TAGS: [u32; 2] = [u32::from_be_bytes(*b"CBDT"), u32::from_be_bytes(*b"sbix")];

struct SpanFontCache {
    font_mgr: FontMgr,
    typefaces: HashMap<(cosmic_text::fontdb::ID, u16), Option<(Typeface, bool)>>,
}

impl Default for SpanFontCache {
    fn default() -> Self {
        Self {
            font_mgr: FontMgr::new(),
            typefaces: HashMap::default(),
        }
    }
}

thread_local! {
    static SPAN_FONT_CACHE: RefCell<SpanFontCache> = RefCell::new(SpanFontCache::default());
}

#[inline]
fn line_height_for(font_size: f32) -> f32 {
    (font_size * LINE_HEIGHT_MULTIPLIER).max(font_size + 2.0)
}

#[inline]
fn sanitize_weight(weight: u16) -> u16 {
    if weight == 0 {
        DEFAULT_FONT_WEIGHT
    } else {
        weight.clamp(100, 900)
    }
}

#[inline]
fn unquote_family_token(raw: &str) -> &str {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"'))
            || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].trim()
    } else {
        t
    }
}

#[inline]
fn generic_css_family(t: &str) -> Option<Family<'static>> {
    const MAP: &[(&str, Family<'static>)] = &[
        ("sans-serif", Family::SansSerif),
        ("system-ui", Family::SansSerif),
        ("-apple-system", Family::SansSerif),
        ("blinkmacsystemfont", Family::SansSerif),
        ("ui-sans-serif", Family::SansSerif),
        ("serif", Family::Serif),
        ("ui-serif", Family::Serif),
        ("monospace", Family::Monospace),
        ("ui-monospace", Family::Monospace),
        ("cursive", Family::Cursive),
        ("fantasy", Family::Fantasy),
    ];
    MAP.iter()
        .find_map(|&(k, f)| t.eq_ignore_ascii_case(k).then_some(f))
}

fn resolve_css_family<'a>(db: &cosmic_text::fontdb::Database, raw: &'a str) -> Family<'a> {
    for token in raw
        .split(',')
        .map(unquote_family_token)
        .filter(|s| !s.is_empty())
    {
        if let Some(generic) = generic_css_family(token) {
            return generic;
        }
        let installed = db.faces().any(|face| {
            face.families
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(token))
        });
        if installed {
            return Family::Name(token);
        }
    }
    Family::SansSerif
}

fn resolve_span_typeface(
    cache: &mut SpanFontCache,
    db: &cosmic_text::fontdb::Database,
    font_id: cosmic_text::fontdb::ID,
    weight: u16,
) -> Option<(Typeface, bool)> {
    let key = (font_id, weight);
    if let Some(cached) = cache.typefaces.get(&key) {
        return cached.clone();
    }
    let resolved = db.with_face_data(font_id, |bytes, face_index| {
        let data = Data::new_copy(bytes);
        let base_tf = cache.font_mgr.new_from_data(data, Some(face_index))?;
        let embedded_bitmaps = base_tf
            .read_table_tags()
            .is_some_and(|tags| tags.iter().any(|t| BITMAP_COLOR_FONT_TAGS.contains(t)));
        let tf = if let Some(params) = base_tf.variation_design_parameters()
            && let Some(wght) = params.iter().find(|p| p.tag == Coordinate::wght)
        {
            let clamped = (f32::from(weight)).clamp(wght.min, wght.max);
            let coords = [Coordinate {
                axis: Coordinate::wght,
                value: clamped,
            }];
            let pos = VariationPosition {
                coordinates: &coords,
            };
            let args = FontArguments::new().set_variation_design_position(pos);
            base_tf.clone_with_arguments(&args).unwrap_or(base_tf)
        } else {
            base_tf
        };
        Some((tf, embedded_bitmaps))
    }).flatten();

    if cache.typefaces.len() >= MAX_CACHED_SPAN_TYPEFACES {
        cache.typefaces.clear();
    }
    cache.typefaces.insert(key, resolved.clone());
    resolved
}

#[inline]
fn configure_font(tf: Typeface, font_size: f32, embedded_bitmaps: bool) -> Font {
    let mut font = Font::from_typeface(tf, font_size);
    font.set_subpixel(true);
    font.set_edging(Edging::AntiAlias);
    font.set_hinting(FontHinting::None);
    if embedded_bitmaps {
        font.set_embedded_bitmaps(true);
    }
    font
}

#[inline]
fn fill_rect_or_rrect(canvas: &Canvas, rect: LayoutRect, radius: f32, color: ColorRgba) {
    if rect.width <= 0.0 || rect.height <= 0.0 || color.a == 0 {
        return;
    }
    let mut paint = Paint::default();
    paint
        .set_anti_alias(true)
        .set_style(PaintStyle::Fill)
        .set_color(to_skia_color(color));
    let sk = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    if radius > 0.0 {
        canvas.draw_rrect(RRect::new_rect_xy(sk, radius, radius), &paint);
    } else {
        canvas.draw_rect(sk, &paint);
    }
}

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

/// Shapes and paints `text` with rich `spans` (background rects, colored/weighted/italic/monospace
/// glyphs, underlines, and strikethroughs) directly onto `ctx.target()`.
///
/// Returns `true` when at least one styled span applied to `text`; returns `false` if no valid
/// clamped span overlapped `text` so the caller can fall back to the fast plain-text draw path.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_spanned_text(
    ctx: &mut DirectPaintCtx<'_>,
    text: &str,
    preedit_range: Option<(usize, usize)>,
    spans: TextInputSpansView<'_>,
    origin_x: f32,
    origin_y: f32,
    wrap_width: Option<f32>,
    font_size: f32,
    base_weight: u16,
    font_family: &str,
    base_color: Rgba,
) -> bool {
    if text.is_empty() || spans.is_empty() {
        return false;
    }
    let runs = build_text_runs(text, spans, preedit_range);
    if !runs.iter().any(|(_, sp)| sp.is_some_and(TextInputSpan::has_style)) {
        return false;
    }

    let base_rgba = ColorRgba::from(base_color);
    let base_w = sanitize_weight(base_weight);
    let lh = line_height_for(font_size);

    if !ctx.text_engine().has_system_fonts() {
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
                fill_rect_or_rrect(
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
                        .map_or(base_w, |s| sanitize_weight(s.font_weight)),
                    color: Rgba::new(fg.r, fg.g, fg.b, fg.a),
                    monospace: opt_span.is_some_and(|s| s.flags.monospace()),
                },
                font_family,
                None,
            );
            if let Some(sp) = opt_span {
                let thickness = (font_size * 0.075).max(1.0);
                if sp.flags.underline() {
                    fill_rect_or_rrect(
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
                    fill_rect_or_rrect(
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

    // Shape rich runs under the shared CosmicTextEngine FontSystem, then assemble Skia TextBlobs
    // while keeping the FontSystem lock only across shaping + typeface lookup.
    let color_blobs = ctx.text_engine().with_font_system(|font_system| {
        let mut buffer = Buffer::new_empty(Metrics::new(font_size, lh));
        if let Some(w) = wrap_width.filter(|w| w.is_finite() && *w > 0.0) {
            buffer.set_wrap(Wrap::WordOrGlyph);
            buffer.set_size(Some((w + 0.25).ceil()), None);
        } else {
            buffer.set_wrap(Wrap::None);
            buffer.set_size(None, None);
        }

        {
            let db = font_system.db();
            let base_family = resolve_css_family(db, font_family);
            let default_attrs = Attrs::new()
                .family(base_family)
                .weight(Weight(base_w))
                .style(Style::Normal)
                .metrics(Metrics::new(font_size, lh));
            let rich = runs.iter().enumerate().map(|(idx, (slice, opt_span))| {
                let mut attrs = default_attrs.clone().metadata(idx);
                if let Some(sp) = opt_span {
                    if sp.flags.monospace() {
                        attrs = attrs.family(Family::Monospace);
                    }
                    if sp.font_weight > 0 {
                        attrs = attrs.weight(Weight(sanitize_weight(sp.font_weight)));
                    }
                    if sp.flags.italic() {
                        attrs = attrs.style(Style::Italic);
                    }
                }
                (*slice, attrs)
            });
            buffer.set_rich_text(rich, &default_attrs, Shaping::Advanced, Some(Align::Left));
        }

        buffer.shape_until_scroll(font_system, false);

        for layout_run in buffer.layout_runs() {
            let line_top = layout_run.line_top;
            let line_y = layout_run.line_y;
            let line_h = layout_run.line_height;
            let lg = layout_run.glyphs;

            // Collect per-span background highlight and underline/strikethrough segments on this line.
            let mut i = 0usize;
            while i < lg.len() {
                let run_idx = lg[i].metadata;
                let mut x0 = lg[i].x;
                let mut x1 = x0 + lg[i].w.max(0.0);
                let mut j = i + 1;
                while j < lg.len() && lg[j].metadata == run_idx {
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
                let opt_span = runs.get(g.metadata).and_then(|(_, sp)| *sp);
                let fg = opt_span.and_then(TextInputSpan::color).unwrap_or(base_rgba);
                if fg.a == 0 {
                    continue;
                }
                let weight = opt_span
                    .filter(|sp| sp.font_weight > 0)
                    .map_or(base_w, |sp| sanitize_weight(sp.font_weight));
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

        // Group glyphs by `(color, font_id, font_size, font_weight)` in O(G log G) and build one
        // `TextBlob` per distinct color in a single linear pass (0 quadratic scans).
        glyphs.sort_unstable_by_key(|g| {
            (g.color.to_u32(), g.font_id, g.font_size.to_bits(), g.font_weight)
        });
        let db = font_system.db();
        SPAN_FONT_CACHE.with(|cell| {
            let mut cache = cell.borrow_mut();
            let mut out = Vec::new();
            let mut i = 0usize;
            while i < glyphs.len() {
                let color = glyphs[i].color;
                let mut builder = TextBlobBuilder::new();
                while i < glyphs.len() && glyphs[i].color == color {
                    let (fid, fs_bits, fw) = (
                        glyphs[i].font_id,
                        glyphs[i].font_size.to_bits(),
                        glyphs[i].font_weight,
                    );
                    let mut j = i + 1;
                    while j < glyphs.len()
                        && glyphs[j].color == color
                        && glyphs[j].font_id == fid
                        && glyphs[j].font_size.to_bits() == fs_bits
                        && glyphs[j].font_weight == fw
                    {
                        j += 1;
                    }
                    if let Some((tf, embedded_bitmaps)) =
                        resolve_span_typeface(&mut cache, db, fid, fw)
                    {
                        let font = configure_font(tf, glyphs[i].font_size, embedded_bitmaps);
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
                    out.push((color, blob));
                }
            }
            out
        })
    });

    let canvas = ctx.target();
    for (bg_rect, bg_color) in bg_rects {
        fill_rect_or_rrect(canvas, bg_rect, 3.0, bg_color);
    }
    let mut text_paint = Paint::default();
    text_paint.set_anti_alias(true).set_style(PaintStyle::Fill);
    for (color, blob) in color_blobs {
        text_paint.set_color(to_skia_color(color));
        canvas.draw_text_blob(&blob, (origin_x, origin_y), &text_paint);
    }
    for (decor_rect, decor_color) in decor_rects {
        fill_rect_or_rrect(canvas, decor_rect, 0.0, decor_color);
    }
    true
}
