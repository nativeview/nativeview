//! Compilers for NativeView paint resources and vector capability modules (`BackgroundFillRes`,
//! `BoxShapeRes`, `BoxShadows`, `Svg`, `Canvas`, `Charts`, `Gauge`, `Progress`, `Toggle`,
//! `DateText`, `Image`) into iOS 27 `DisplayList` items & `RBPath` vector commands.

pub mod controls;

use nativeview_canvas::Canvas;
use nativeview_store::{FlatResource, Rgba, ValidatedWords};
use nativeview_svg::Svg;
use nativeview_tables::tables::{BoxShadows, Visual};

use crate::display_list::{
    ColorHdr, DlContent, DlItem, DlPaint, DlPath, GradientStop, RbPathBuilder, RbStrokeStyle,
    Rect, ShadowStyle, Vec2,
};
use crate::manifest::StableIdentityEntry;
use crate::scene_tables::SceneCursor;

pub use controls::{
    compile_chart_node, compile_date_text_node, compile_gauge_node, compile_image_node,
    compile_progress_node, compile_toggle_node,
};

/// Allocates a fresh `DisplayList.Item` identity and registers its deterministic `StableIdentity`.
pub struct IdAlloc<'a> {
    next_id: &'a mut u32,
    stable_ids: &'a mut Vec<StableIdentityEntry>,
    seed: u64,
}

impl<'a> IdAlloc<'a> {
    pub fn new(
        next_id: &'a mut u32,
        stable_ids: &'a mut Vec<StableIdentityEntry>,
        seed: u64,
    ) -> Self {
        Self { next_id, stable_ids, seed }
    }

    pub fn alloc(&mut self) -> u32 {
        let id = *self.next_id;
        *self.next_id = self.next_id.saturating_add(1);
        self.stable_ids.push(StableIdentityEntry::deterministic(id, self.seed, id));
        id
    }
}

/// Decodes `Visual::BACKGROUND_FILL` (`nv.res.background_fill`) into a [`DlPaint`].
pub fn decode_background_fill(
    scene: &SceneCursor<'_>,
    visual_row: &[u32],
    w: f32,
    h: f32,
) -> Option<DlPaint> {
    let words = scene.read_resource_words(visual_row, Visual::BACKGROUND_FILL)?;
    let tag = *words.first()?;
    match tag {
        0 => {
            let rgba = Rgba(*words.get(1)?);
            (rgba.a() > 0).then(|| DlPaint::Solid(ColorHdr::from_rgba(rgba)))
        }
        1 => {
            let angle_deg = f32::from_bits(*words.get(1)?);
            let count = *words.get(2)? as usize;
            let mut stops = Vec::with_capacity(count);
            for i in 0..count {
                let off = f32::from_bits(*words.get(3 + i * 2)?);
                let rgba = Rgba(*words.get(4 + i * 2)?);
                stops.push(GradientStop { color: ColorHdr::from_rgba(rgba), location: off });
            }
            if stops.is_empty() {
                return None;
            }
            let (start, end) = css_linear_unit_points(angle_deg, w, h);
            Some(DlPaint::LinearGradient { stops, start, end })
        }
        2 => {
            let cx = f32::from_bits(*words.get(1)?);
            let cy = f32::from_bits(*words.get(2)?);
            let radius_norm = f32::from_bits(*words.get(3)?);
            let count = *words.get(4)? as usize;
            let mut stops = Vec::with_capacity(count);
            for i in 0..count {
                let off = f32::from_bits(*words.get(5 + i * 2)?);
                let rgba = Rgba(*words.get(6 + i * 2)?);
                stops.push(GradientStop { color: ColorHdr::from_rgba(rgba), location: off });
            }
            if stops.is_empty() {
                return None;
            }
            let end_radius = (radius_norm * w.max(h) * 0.5).max(1.0);
            Some(DlPaint::RadialGradient {
                stops,
                center: Vec2::new(cx, cy),
                start_radius: 0.0,
                end_radius,
            })
        }
        3 => {
            let r = f32::from_bits(*words.get(2)?);
            let g = f32::from_bits(*words.get(3)?);
            let b = f32::from_bits(*words.get(4)?);
            let a = f32::from_bits(*words.get(5)?);
            (a > 0.0).then(|| DlPaint::Solid(ColorHdr::from_srgb_f32(r, g, b, a)))
        }
        _ => None,
    }
}

/// The visible shadows of `Visual::BOX_SHADOWS` (`nv.res.box_shadows`); none when it is malformed.
pub fn decode_box_shadows(scene: &SceneCursor<'_>, visual_row: &[u32]) -> Vec<ShadowStyle> {
    let Some(words) = scene.read_resource_words(visual_row, Visual::BOX_SHADOWS) else {
        return Vec::new();
    };
    let Some(shadows) = ValidatedWords::try_new(&words).map(BoxShadows::view) else {
        return Vec::new();
    };
    shadows
        .iter()
        .filter(|s| s.color.a() > 0)
        .map(|s| ShadowStyle {
            color: ColorHdr::from_rgba(s.color),
            radius: s.blur_radius * 0.5,
            offset: Vec2::new(s.offset_x, s.offset_y),
            inset: s.inset,
        })
        .collect()
}

/// Decodes a `BoxShapeRes` word stream into a [`DlPath`] resolved against `(w, h)`.
pub fn decode_box_shape_words(words: &[u32], w: f32, h: f32) -> Option<DlPath> {
    let tag = *words.first()?;
    match tag {
        0 => None,
        1 => {
            // Rect with 4 corner specs [pct, px, kind, k]
            let px = f32::from_bits(*words.get(2)?);
            let pct = f32::from_bits(*words.get(1)?);
            let max_r = if w.is_finite() && h.is_finite() {
                (w.min(h) * 0.5).max(0.0)
            } else {
                0.0
            };
            let raw_r = px + pct * w.min(h).max(0.0);
            let r = if raw_r.is_finite() { raw_r.clamp(0.0, max_r) } else { 0.0 };
            if r > 0.01 {
                Some(DlPath::RoundedRect {
                    rect: Rect::size_only(w, h),
                    corner_w: r,
                    corner_h: r,
                    continuous: true,
                })
            } else {
                Some(DlPath::Rect(Rect::size_only(w, h)))
            }
        }
        2 => {
            // RoundedPolygon: [2, count, (xpct, xpx, ypct, ypx, r, smooth)*]
            let count = *words.get(1)? as usize;
            let mut pb = RbPathBuilder::new();
            for i in 0..count {
                let b = 2 + i * 6;
                if b + 3 >= words.len() {
                    break;
                }
                let x = f32::from_bits(words[b]) * w + f32::from_bits(words[b + 1]);
                let y = f32::from_bits(words[b + 2]) * h + f32::from_bits(words[b + 3]);
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            if !pb.is_empty() {
                pb.close();
                Some(DlPath::RbPath(pb.encode_bytes()))
            } else {
                None
            }
        }
        3 => {
            let r = w.min(h) * 0.5;
            Some(DlPath::RoundedRect {
                rect: Rect::size_only(w, h),
                corner_w: r,
                corner_h: r,
                continuous: true,
            })
        }
        4 => {
            // Circle [4, cx_pct, cx_px, cy_pct, cy_px, r_pct, r_px]
            let cx = f32::from_bits(*words.get(1)?) * w + f32::from_bits(*words.get(2)?);
            let cy = f32::from_bits(*words.get(3)?) * h + f32::from_bits(*words.get(4)?);
            let r = f32::from_bits(*words.get(5)?) * w.min(h) + f32::from_bits(*words.get(6)?);
            Some(DlPath::Ellipse(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0)))
        }
        5 => {
            // Ellipse [5, cx_pct, cx_px, cy_pct, cy_px, rx_pct, rx_px, ry_pct, ry_px]
            let cx = f32::from_bits(*words.get(1)?) * w + f32::from_bits(*words.get(2)?);
            let cy = f32::from_bits(*words.get(3)?) * h + f32::from_bits(*words.get(4)?);
            let rx = f32::from_bits(*words.get(5)?) * w + f32::from_bits(*words.get(6)?);
            let ry = f32::from_bits(*words.get(7)?) * h + f32::from_bits(*words.get(8)?);
            Some(DlPath::Ellipse(Rect::new(cx - rx, cy - ry, rx * 2.0, ry * 2.0)))
        }
        _ => Some(DlPath::Rect(Rect::size_only(w, h))),
    }
}

/// Compiles `nv.svg` (`SvgPicture` opcodes) into vector `DlItem`s inside `(0, 0, w, h)`.
pub fn compile_svg_node(
    scene: &SceneCursor<'_>,
    idx: usize,
    w: f32,
    h: f32,
    ids: &mut IdAlloc<'_>,
) -> Vec<DlItem> {
    let Some(row) = scene.words_of::<Svg>(idx) else {
        return Vec::new();
    };
    let tint = Svg::TINT.get(row);
    let Some(words) = scene.read_resource_words(row, Svg::PICTURE) else {
        return Vec::new();
    };
    if words.len() < 7 {
        return Vec::new();
    }
    let op_count = words[0] as usize;
    let vx = f32::from_bits(words[3]);
    let vy = f32::from_bits(words[4]);
    let vw = f32::from_bits(words[5]).max(1e-4);
    let vh = f32::from_bits(words[6]).max(1e-4);
    let scale = (w / vw).min(h / vh);
    let ox = (w - vw * scale) * 0.5 - vx * scale;
    let oy = (h - vh * scale) * 0.5 - vy * scale;
    let map_x = |x: f32| ox + x * scale;
    let map_y = |y: f32| oy + y * scale;

    let mut pos = 7usize;
    let mut pb = RbPathBuilder::new();
    let mut items = Vec::new();
    for _ in 0..op_count {
        let Some(&op) = words.get(pos) else { break };
        pos += 1;
        match op {
            1 if pos + 1 < words.len() => {
                pb.move_to(
                    map_x(f32::from_bits(words[pos])),
                    map_y(f32::from_bits(words[pos + 1])),
                );
                pos += 2;
            }
            2 if pos + 1 < words.len() => {
                pb.line_to(
                    map_x(f32::from_bits(words[pos])),
                    map_y(f32::from_bits(words[pos + 1])),
                );
                pos += 2;
            }
            3 if pos + 3 < words.len() => {
                pb.quad_to(
                    map_x(f32::from_bits(words[pos])),
                    map_y(f32::from_bits(words[pos + 1])),
                    map_x(f32::from_bits(words[pos + 2])),
                    map_y(f32::from_bits(words[pos + 3])),
                );
                pos += 4;
            }
            4 if pos + 5 < words.len() => {
                pb.cubic_to(
                    map_x(f32::from_bits(words[pos])),
                    map_y(f32::from_bits(words[pos + 1])),
                    map_x(f32::from_bits(words[pos + 2])),
                    map_y(f32::from_bits(words[pos + 3])),
                    map_x(f32::from_bits(words[pos + 4])),
                    map_y(f32::from_bits(words[pos + 5])),
                );
                pos += 6;
            }
            5 => pb.close(),
            6 if pos + 3 < words.len() => {
                // PaintPath [flags, fill_rgba, stroke_rgba, stroke_width]
                let flags = words[pos];
                let fill_rgba = tint.unwrap_or_else(|| Rgba(words[pos + 1]));
                let stroke_rgba = tint.unwrap_or_else(|| Rgba(words[pos + 2]));
                let stroke_w = f32::from_bits(words[pos + 3]) * scale;
                pos += 4;
                if (flags & 1) != 0 && fill_rgba.a() > 0 && !pb.is_empty() {
                    items.push(DlItem::content(
                        ids.alloc(),
                        Rect::size_only(w, h),
                        DlContent::Shape {
                            path: DlPath::RbPath(pb.encode_bytes()),
                            paint: DlPaint::Solid(ColorHdr::from_rgba(fill_rgba)),
                            eo_fill: (flags & 4) != 0,
                        },
                    ));
                }
                if (flags & 2) != 0 && stroke_rgba.a() > 0 && stroke_w > 0.0 && !pb.is_empty() {
                    let stroked = pb.clone().with_stroke(RbStrokeStyle {
                        line_width: stroke_w,
                        line_cap: 1,
                        line_join: 1,
                        miter_limit: 10.0,
                    });
                    items.push(DlItem::content(
                        ids.alloc(),
                        Rect::size_only(w, h),
                        DlContent::Shape {
                            path: DlPath::RbPath(stroked.encode_bytes()),
                            paint: DlPaint::Solid(ColorHdr::from_rgba(stroke_rgba)),
                            eo_fill: false,
                        },
                    ));
                }
                pb = RbPathBuilder::new();
            }
            // Advance past remaining SVG flat opcodes using exact `packages/modules/svg/src/desc.rs` word counts.
            7 => pos = pos.saturating_add(12),  // BeginLinearGradient
            8 => pos = pos.saturating_add(14),  // BeginRadialGradient
            9 => pos = pos.saturating_add(2),   // GradientStop
            10 => pos = pos.saturating_add(2),  // StrokeDashPair
            11 => pos = pos.saturating_add(1),  // StrokeDashOffset
            12 => pos = pos.saturating_add(1),  // PushClip(even_odd)
            13 | 15 => {}                       // PopClip / PopLayer
            14 => pos = pos.saturating_add(6),  // PushLayer(opacity, blur, dx, dy, sigma, color)
            _ => break,
        }
    }
    items
}

/// Compiles `nv.canvas` (`DrawList`) ops into crisp vector `DlItem`s.
pub fn compile_canvas_node(
    scene: &SceneCursor<'_>,
    idx: usize,
    w: f32,
    h: f32,
    ids: &mut IdAlloc<'_>,
) -> Vec<DlItem> {
    let Some(row) = scene.words_of::<Canvas>(idx) else {
        return Vec::new();
    };
    let Some(words) = scene.read_resource_words(row, Canvas::DRAW_LIST) else {
        return Vec::new();
    };
    let op_count = words.first().copied().unwrap_or(0) as usize;
    let mut pos = 1usize;
    let mut items = Vec::new();
    for _ in 0..op_count {
        let Some(&op) = words.get(pos) else { break };
        pos += 1;
        match op {
            1 if pos < words.len() => {
                // Clear(rgba)
                let rgba = Rgba(words[pos]);
                pos += 1;
                if rgba.a() > 0 {
                    items.push(DlItem::content(
                        ids.alloc(),
                        Rect::size_only(w, h),
                        DlContent::Color(ColorHdr::from_rgba(rgba)),
                    ));
                }
            }
            2 if pos + 4 < words.len() => {
                // FillRect(x, y, rw, rh, rgba)
                let rx = f32::from_bits(words[pos]);
                let ry = f32::from_bits(words[pos + 1]);
                let rw = f32::from_bits(words[pos + 2]);
                let rh = f32::from_bits(words[pos + 3]);
                let rgba = Rgba(words[pos + 4]);
                pos += 5;
                if rgba.a() > 0 {
                    items.push(DlItem::content(
                        ids.alloc(),
                        Rect::new(rx, ry, rw, rh),
                        DlContent::Color(ColorHdr::from_rgba(rgba)),
                    ));
                }
            }
            3 if pos + 5 < words.len() => {
                // FillRoundedRect(x, y, rw, rh, r, rgba)
                let rx = f32::from_bits(words[pos]);
                let ry = f32::from_bits(words[pos + 1]);
                let rw = f32::from_bits(words[pos + 2]);
                let rh = f32::from_bits(words[pos + 3]);
                let rad = f32::from_bits(words[pos + 4]);
                let rgba = Rgba(words[pos + 5]);
                pos += 6;
                if rgba.a() > 0 {
                    items.push(DlItem::content(
                        ids.alloc(),
                        Rect::new(rx, ry, rw, rh),
                        DlContent::Shape {
                            path: DlPath::RoundedRect {
                                rect: Rect::size_only(rw, rh),
                                corner_w: rad,
                                corner_h: rad,
                                continuous: true,
                            },
                            paint: DlPaint::Solid(ColorHdr::from_rgba(rgba)),
                            eo_fill: false,
                        },
                    ));
                }
            }
            4 if pos + 3 < words.len() => {
                // FillCircle(cx, cy, r, rgba)
                let cx = f32::from_bits(words[pos]);
                let cy = f32::from_bits(words[pos + 1]);
                let r = f32::from_bits(words[pos + 2]);
                let rgba = Rgba(words[pos + 3]);
                pos += 4;
                if rgba.a() > 0 && r > 0.0 {
                    items.push(DlItem::content(
                        ids.alloc(),
                        Rect::new(cx - r, cy - r, r * 2.0, r * 2.0),
                        DlContent::Shape {
                            path: DlPath::Ellipse(Rect::size_only(r * 2.0, r * 2.0)),
                            paint: DlPaint::Solid(ColorHdr::from_rgba(rgba)),
                            eo_fill: false,
                        },
                    ));
                }
            }
            5 if pos + 5 < words.len() => {
                // StrokeLine(x1, y1, x2, y2, width, rgba)
                let mut pb = RbPathBuilder::new();
                pb.move_to(f32::from_bits(words[pos]), f32::from_bits(words[pos + 1]));
                pb.line_to(f32::from_bits(words[pos + 2]), f32::from_bits(words[pos + 3]));
                let sw = f32::from_bits(words[pos + 4]);
                let rgba = Rgba(words[pos + 5]);
                pos += 6;
                if rgba.a() > 0 && sw > 0.0 {
                    let stroked = pb.with_stroke(RbStrokeStyle {
                        line_width: sw,
                        line_cap: 1,
                        line_join: 1,
                        miter_limit: 10.0,
                    });
                    items.push(DlItem::content(
                        ids.alloc(),
                        Rect::size_only(w, h),
                        DlContent::Shape {
                            path: DlPath::RbPath(stroked.encode_bytes()),
                            paint: DlPaint::Solid(ColorHdr::from_rgba(rgba)),
                            eo_fill: false,
                        },
                    ));
                }
            }
            6 if pos + 2 < words.len() => {
                // StrokePolyline(width, rgba, count, (x,y)*)
                let sw = f32::from_bits(words[pos]);
                let rgba = Rgba(words[pos + 1]);
                let count = words[pos + 2] as usize;
                pos += 3;
                let mut pb = RbPathBuilder::new();
                for i in 0..count {
                    if pos + 1 >= words.len() {
                        break;
                    }
                    let px = f32::from_bits(words[pos]);
                    let py = f32::from_bits(words[pos + 1]);
                    pos += 2;
                    if i == 0 {
                        pb.move_to(px, py);
                    } else {
                        pb.line_to(px, py);
                    }
                }
                if rgba.a() > 0 && sw > 0.0 && !pb.is_empty() {
                    let stroked = pb.with_stroke(RbStrokeStyle {
                        line_width: sw,
                        line_cap: 1,
                        line_join: 1,
                        miter_limit: 10.0,
                    });
                    items.push(DlItem::content(
                        ids.alloc(),
                        Rect::size_only(w, h),
                        DlContent::Shape {
                            path: DlPath::RbPath(stroked.encode_bytes()),
                            paint: DlPaint::Solid(ColorHdr::from_rgba(rgba)),
                            eo_fill: false,
                        },
                    ));
                }
            }
            7 => pos = pos.saturating_add(4),
            8 => {}
            _ => break,
        }
    }
    items
}

fn css_linear_unit_points(angle_deg: f32, w: f32, h: f32) -> (Vec2, Vec2) {
    let deg = if angle_deg.is_finite() { angle_deg } else { 180.0 };
    let rad = deg.to_radians();
    let dx = rad.sin();
    let dy = -rad.cos();
    let bw = if w > 0.0 { w } else { 1.0 };
    let bh = if h > 0.0 { h } else { 1.0 };
    let half = 0.5 * (dx.abs() * bw + dy.abs() * bh);
    let cx = bw * 0.5;
    let cy = bh * 0.5;
    (
        Vec2::new((cx - dx * half) / bw, (cy - dy * half) / bh),
        Vec2::new((cx + dx * half) / bw, (cy + dy * half) / bh),
    )
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{Key64, NV_RUNTIME_SCHEMA_HASH, NvLayoutRect, NvNodeRow, NvSceneView};
    use nativeview_store::{ResourceId, words_as_le_bytes};
    use nativeview_tables::tables::BoxShadow;

    use super::*;
    use crate::scene_tables::ResourceLookup;

    struct One(Vec<u32>);

    impl ResourceLookup for One {
        fn resource_payload(&self, _id: ResourceId) -> Option<(Key64, &[u8])> {
            Some((BoxShadows::KIND, words_as_le_bytes(&self.0)))
        }
    }

    /// The styles a `Visual` row reads from `words`, as `(radius, offset, inset)`.
    fn styles(words: Vec<u32>) -> Vec<(f32, Vec2, bool)> {
        let (rows, rects) = ([NvNodeRow::default()], [NvLayoutRect::default()]);
        let view = NvSceneView {
            schema_hash: NV_RUNTIME_SCHEMA_HASH,
            node_capacity: 1,
            rows: rows.as_ptr(),
            rects: rects.as_ptr(),
            ..NvSceneView::default()
        };
        let resources = One(words);
        // SAFETY: `rows` and `rects` hold `node_capacity` elements; every other slab is absent.
        let scene = unsafe { SceneCursor::open(&view, &resources) }.expect("scene");
        let mut row = vec![0; usize::from(Visual::BOX_SHADOWS.word())];
        row.push(1); // the resource id
        decode_box_shadows(&scene, &row).into_iter().map(|s| (s.radius, s.offset, s.inset)).collect()
    }

    fn encoded(shadows: &[BoxShadow]) -> Vec<u32> {
        let mut out = Vec::new();
        assert!(BoxShadows::new(shadows.to_vec()).write_words(&mut out));
        out
    }

    #[test]
    fn visible_shadows_are_read_within_their_bounds() {
        let words = encoded(&[
            BoxShadow::new(1.0, -2.0, 8.0, Rgba(0x8000_0000)),
            BoxShadow::new(0.0, 0.0, 8.0, Rgba(0x00FF_FFFF)),
            BoxShadow::new(1e9, -1e9, 1e9, Rgba(0xFF00_0000)).inset(),
        ]);
        assert_eq!(styles(words), [(4.0, Vec2::new(1.0, -2.0), false), (128.0, Vec2::new(4096.0, -4096.0), true)]);
        assert_eq!(styles(encoded(&[])), []);
    }

    #[test]
    fn malformed_shadows_are_none() {
        let valid = encoded(&[BoxShadow::new(1.0, 2.0, 8.0, Rgba(0xFF00_0000))]);
        assert_eq!(styles(valid.clone()).len(), 1);
        for (at, word) in [
            (0, u32::MAX),
            (0, 2),
            (1, f32::NAN.to_bits()),
            (3, (-1.0f32).to_bits()),
            (4, f32::INFINITY.to_bits()),
            (6, 2),
        ] {
            let mut words = valid.clone();
            words[at] = word;
            assert_eq!(styles(words), [], "word {at} = {word:#x}");
        }
        assert_eq!(styles(vec![]), []);
        assert_eq!(styles(valid[..6].to_vec()), []);
    }
}
