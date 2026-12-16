//! Vector compilers for widget control and data-display capability modules (`Gauge`, `Progress`,
//! `Toggle`, `DateText`, `Image`, `Chart`) into iOS 27 `DisplayList` items.

use nativeview_charts::Chart;
use nativeview_date_text::DateText;
use nativeview_gauge::{Gauge, GaugeStyle};
use nativeview_image::Image;
use nativeview_progress::Progress;
use nativeview_store::Rgba;
use nativeview_toggle::Toggle;

use crate::archive::FileArchiveWriter;
use crate::display_list::{
    ColorHdr, DlContent, DlImage, DlItem, DlPaint, DlPath, DlText, RbPathBuilder,
    Rect, Vec2,
};
use crate::scene_tables::{ResolvedTypography, SceneCursor};

use super::IdAlloc;

/// Compiles `nv.gauge` into a crisp circular or linear vector gauge.
pub fn compile_gauge_node(
    scene: &SceneCursor<'_>,
    idx: usize,
    w: f32,
    h: f32,
    ids: &mut IdAlloc<'_>,
) -> Vec<DlItem> {
    let Some(row) = scene.words_of::<Gauge>(idx) else {
        return Vec::new();
    };
    let val = Gauge::VALUE.get(row);
    let min = Gauge::MIN.get(row);
    let max = Gauge::MAX.get(row);
    let frac = if max > min { ((val - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    let tint = Gauge::TINT.get(row).unwrap_or(Rgba::new(56, 189, 248, 255));
    let track = Rgba::new(255, 255, 255, 42);
    let style = Gauge::STYLE.get(row);

    let mut out = Vec::new();
    match style {
        GaugeStyle::Linear | GaugeStyle::LinearCapacity => {
            let bh = h.clamp(4.0, 8.0);
            let y = (h - bh) * 0.5;
            let r = bh * 0.5;
            out.push(DlItem::content(
                ids.alloc(),
                Rect::new(0.0, y, w, bh),
                DlContent::Shape {
                    path: DlPath::RoundedRect {
                        rect: Rect::size_only(w, bh),
                        corner_w: r,
                        corner_h: r,
                        continuous: true,
                    },
                    paint: DlPaint::Solid(ColorHdr::from_rgba(track)),
                    eo_fill: false,
                },
            ));
            let fw = (w * frac).max(bh.min(w));
            out.push(DlItem::content(
                ids.alloc(),
                Rect::new(0.0, y, fw, bh),
                DlContent::Shape {
                    path: DlPath::RoundedRect {
                        rect: Rect::size_only(fw, bh),
                        corner_w: r,
                        corner_h: r,
                        continuous: true,
                    },
                    paint: DlPaint::Solid(ColorHdr::from_rgba(tint)),
                    eo_fill: false,
                },
            ));
        }
        _ => {
            let side = w.min(h).max(16.0);
            let stroke_w = (side * 0.14).clamp(3.5, 8.0);
            let outer_r = side * 0.5;
            let inner_r = (outer_r - stroke_w).max(2.0);
            let cx = w * 0.5;
            let cy = h * 0.5;
            let start = core::f32::consts::FRAC_PI_2 * 1.5; // 135 deg
            let sweep = core::f32::consts::TAU * 0.75; // 270 deg
            let track_pb = build_arc_annulus(cx, cy, outer_r, inner_r, start, start + sweep);
            out.push(DlItem::content(
                ids.alloc(),
                Rect::size_only(w, h),
                DlContent::Shape {
                    path: DlPath::RbPath(track_pb.encode_bytes()),
                    paint: DlPaint::Solid(ColorHdr::from_rgba(track)),
                    eo_fill: false,
                },
            ));
            if frac > 0.005 {
                let fg_pb =
                    build_arc_annulus(cx, cy, outer_r, inner_r, start, start + sweep * frac);
                out.push(DlItem::content(
                    ids.alloc(),
                    Rect::size_only(w, h),
                    DlContent::Shape {
                        path: DlPath::RbPath(fg_pb.encode_bytes()),
                        paint: DlPaint::Solid(ColorHdr::from_rgba(tint)),
                        eo_fill: false,
                    },
                ));
            }
        }
    }
    out
}

/// Compiles `nv.progress` into a rounded capsule progress bar.
pub fn compile_progress_node(
    scene: &SceneCursor<'_>,
    idx: usize,
    w: f32,
    h: f32,
    ids: &mut IdAlloc<'_>,
) -> Vec<DlItem> {
    let Some(row) = scene.words_of::<Progress>(idx) else {
        return Vec::new();
    };
    let val = Progress::VALUE.get(row);
    let total = Progress::TOTAL.get(row).max(1e-4);
    let frac = (val / total).clamp(0.0, 1.0);
    let tint = Progress::TINT.get(row).unwrap_or(Rgba::new(99, 102, 241, 255));
    let bh = h.clamp(4.0, 8.0);
    let y = (h - bh) * 0.5;
    let r = bh * 0.5;
    let fw = (w * frac).max(0.0);
    let mut out = vec![DlItem::content(
        ids.alloc(),
        Rect::new(0.0, y, w, bh),
        DlContent::Shape {
            path: DlPath::RoundedRect {
                rect: Rect::size_only(w, bh),
                corner_w: r,
                corner_h: r,
                continuous: true,
            },
            paint: DlPaint::Solid(ColorHdr::from_rgba(Rgba::new(255, 255, 255, 42))),
            eo_fill: false,
        },
    )];
    if fw > 0.5 {
        out.push(DlItem::content(
            ids.alloc(),
            Rect::new(0.0, y, fw, bh),
            DlContent::Shape {
                path: DlPath::RoundedRect {
                    rect: Rect::size_only(fw, bh),
                    corner_w: r,
                    corner_h: r,
                    continuous: true,
                },
                paint: DlPaint::Solid(ColorHdr::from_rgba(tint)),
                eo_fill: false,
            },
        ));
    }
    out
}

/// Compiles `nv.toggle` into a crisp pill switch indicator.
pub fn compile_toggle_node(
    scene: &SceneCursor<'_>,
    idx: usize,
    w: f32,
    h: f32,
    ids: &mut IdAlloc<'_>,
) -> Vec<DlItem> {
    let Some(row) = scene.words_of::<Toggle>(idx) else {
        return Vec::new();
    };
    let checked = Toggle::CHECKED.get(row);
    let tint = Toggle::TINT.get(row).unwrap_or(Rgba::new(48, 209, 88, 255));
    let track_w = w.clamp(28.0, 44.0);
    let track_h = h.clamp(16.0, 24.0);
    let tx = (w - track_w) * 0.5;
    let ty = (h - track_h) * 0.5;
    let r = track_h * 0.5;
    let track_color = if checked { tint } else { Rgba::new(120, 120, 128, 96) };
    let knob = (track_h - 4.0).max(8.0);
    let kx = if checked { tx + track_w - knob - 2.0 } else { tx + 2.0 };
    let ky = ty + 2.0;

    vec![
        DlItem::content(
            ids.alloc(),
            Rect::new(tx, ty, track_w, track_h),
            DlContent::Shape {
                path: DlPath::RoundedRect {
                    rect: Rect::size_only(track_w, track_h),
                    corner_w: r,
                    corner_h: r,
                    continuous: true,
                },
                paint: DlPaint::Solid(ColorHdr::from_rgba(track_color)),
                eo_fill: false,
            },
        ),
        DlItem::content(
            ids.alloc(),
            Rect::new(kx, ky, knob, knob),
            DlContent::Shape {
                path: DlPath::Ellipse(Rect::size_only(knob, knob)),
                paint: DlPaint::Solid(ColorHdr::WHITE),
                eo_fill: false,
            },
        ),
    ]
}

/// Compiles `nv.date_text` fallback label into a `DlText` item.
pub fn compile_date_text_node(
    scene: &SceneCursor<'_>,
    idx: usize,
    w: f32,
    h: f32,
    typo: &ResolvedTypography,
    font_chunk: u32,
    ids: &mut IdAlloc<'_>,
) -> Option<DlItem> {
    let row = scene.words_of::<DateText>(idx)?;
    let fallback = scene.read_str(row, DateText::FALLBACK);
    let text = if fallback.is_empty() { "--:--" } else { fallback };
    Some(DlItem::content(
        ids.alloc(),
        Rect::size_only(w, h),
        DlContent::Text(DlText {
            text: text.to_owned(),
            font_chunk_index: font_chunk,
            color: ColorHdr::from_rgba(typo.color),
            align: typo.align,
            line_limit: typo.max_lines.or(Some(1)),
            line_spacing: typo.line_spacing,
            tracking: typo.letter_spacing,
            size: Vec2::new(w, h),
        }),
    ))
}

/// Compiles `nv.image` when carrying encoded PNG bytes into a deduplicated archive image chunk.
pub fn compile_image_node(
    scene: &SceneCursor<'_>,
    idx: usize,
    w: f32,
    h: f32,
    writer: &mut FileArchiveWriter,
    ids: &mut IdAlloc<'_>,
) -> Option<DlItem> {
    let row = scene.words_of::<Image>(idx)?;
    let raw = scene.read_resource_bytes(row, Image::SRC)?;
    if raw.len() < 8 {
        return None;
    }
    let tag = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let byte_len = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
    if tag != 1 || 8 + byte_len > raw.len() {
        return None;
    }
    let img_bytes = &raw[8..8 + byte_len];
    let (pw, ph) = png_dimensions(img_bytes).unwrap_or((w.max(1.0), h.max(1.0)));
    let chunk_index = writer.push_dedup(img_bytes.to_vec());
    let mask_color = Image::TINT.get(row).map(ColorHdr::from_rgba);
    Some(DlItem::content(
        ids.alloc(),
        Rect::size_only(w, h),
        DlContent::Image(DlImage {
            chunk_index,
            scale: 1.0,
            pixel_width: pw,
            pixel_height: ph,
            mask_color,
        }),
    ))
}

/// Compiles `nv.chart` (`ChartSpec` data points) into a clean mini bar chart vector render.
pub fn compile_chart_node(
    scene: &SceneCursor<'_>,
    idx: usize,
    w: f32,
    h: f32,
    ids: &mut IdAlloc<'_>,
) -> Vec<DlItem> {
    let Some(row) = scene.words_of::<Chart>(idx) else {
        return Vec::new();
    };
    let Some(words) = scene.read_resource_words(row, Chart::SPEC) else {
        return Vec::new();
    };
    if words.len() < 10 {
        return Vec::new();
    }
    // Extract DataPoint ops matching `packages/modules/charts/src/flat.rs` word layouts.
    let op_count = words[0] as usize;
    let mut pos = 10usize;
    let mut values = Vec::new();
    for _ in 0..op_count {
        let Some(&op) = words.get(pos) else { break };
        pos += 1;
        match op {
            1 => {
                // OP_AXIS_LABEL: [axis, idx, label_byte_len, padded...]
                pos = pos.saturating_add(2);
                let Some(&byte_len) = words.get(pos) else { break };
                pos = pos.saturating_add(1 + (byte_len as usize).div_ceil(4));
            }
            2 => {
                // OP_SERIES_META: [s_idx, color_slot, s_flags, name_byte_len, padded...]
                pos = pos.saturating_add(3);
                let Some(&byte_len) = words.get(pos) else { break };
                pos = pos.saturating_add(1 + (byte_len as usize).div_ceil(4));
            }
            3 if pos + 3 < words.len() => {
                // OP_DATA_POINT: [s_idx, x_f32, y_f32, label_byte_len, padded...]
                values.push(f32::from_bits(words[pos + 2]));
                pos = pos.saturating_add(3);
                let Some(&byte_len) = words.get(pos) else { break };
                pos = pos.saturating_add(1 + (byte_len as usize).div_ceil(4));
            }
            4 => {
                // OP_REFERENCE_LINE: [axis, value, color_slot, r_flags, label_byte_len, padded...]
                pos = pos.saturating_add(4);
                let Some(&byte_len) = words.get(pos) else { break };
                pos = pos.saturating_add(1 + (byte_len as usize).div_ceil(4));
            }
            _ => break,
        }
    }
    if values.is_empty() {
        return Vec::new();
    }
    let max_v = values.iter().copied().fold(0.0001_f32, f32::max);
    let gap = 3.0f32;
    let n = values.len() as f32;
    let bar_w = ((w - gap * (n - 1.0)) / n).max(3.0);
    let mut out = Vec::with_capacity(values.len());
    for (i, v) in values.into_iter().enumerate() {
        let bh = ((v / max_v).clamp(0.08, 1.0) * h).max(3.0);
        let x = (i as f32) * (bar_w + gap);
        let y = h - bh;
        out.push(DlItem::content(
            ids.alloc(),
            Rect::new(x, y, bar_w, bh),
            DlContent::Shape {
                path: DlPath::RoundedRect {
                    rect: Rect::size_only(bar_w, bh),
                    corner_w: 3.0,
                    corner_h: 3.0,
                    continuous: true,
                },
                paint: DlPaint::Solid(ColorHdr::from_srgb_f32(0.35, 0.72, 1.0, 0.92)),
                eo_fill: false,
            },
        ));
    }
    out
}

fn png_dimensions(bytes: &[u8]) -> Option<(f32, f32)> {
    if bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if w > 0 && h > 0 {
            return Some((w as f32, h as f32));
        }
    }
    None
}

fn build_arc_annulus(
    cx: f32,
    cy: f32,
    outer_r: f32,
    inner_r: f32,
    start_rad: f32,
    end_rad: f32,
) -> RbPathBuilder {
    let mut pb = RbPathBuilder::new();
    let sweep = end_rad - start_rad;
    if sweep.abs() < 1e-4 || outer_r <= inner_r {
        return pb;
    }
    let steps = ((sweep.abs() / 0.12).ceil() as usize).clamp(8, 64);
    for i in 0..=steps {
        let a = start_rad + sweep * (i as f32 / steps as f32);
        let (s, c) = a.sin_cos();
        let x = cx + outer_r * c;
        let y = cy + outer_r * s;
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    for i in (0..=steps).rev() {
        let a = start_rad + sweep * (i as f32 / steps as f32);
        let (s, c) = a.sin_cos();
        pb.line_to(cx + inner_r * c, cy + inner_r * s);
    }
    pb.close();
    pb
}
