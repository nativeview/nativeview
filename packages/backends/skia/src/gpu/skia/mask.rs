//! Skia `mix-blend-mode` mapping and `mask-image` (`DstIn` shader + luminance-to-alpha)
//! rendering with reusable zero-allocation mask slot pooling.

use std::sync::Arc;

use nativeview_engine::LayoutRect;
use nativeview_tables::paint::LinearGradient;
use nativeview_tables::tables::{BlendMode, MaskImage, MaskImageKind, MaskMode};
use skia_safe::{
    luma_color_filter, Canvas, Data, Image, Matrix, Paint, PaintStyle, Rect, SamplingOptions,
    TileMode,
};

use super::graphics::{
    build_conic_fill, build_linear_shader, build_radial_shader, GradientScratch,
};
use super::primitives::rect_is_valid;
use super::renderer::to_skia_color;

/// Maps all 17 NativeView CSS [`BlendMode`] variants onto [`skia_safe::BlendMode`].
#[inline]
pub(crate) const fn to_skia_blend_mode(mode: BlendMode) -> skia_safe::BlendMode {
    match mode {
        BlendMode::Normal => skia_safe::BlendMode::SrcOver,
        BlendMode::Multiply => skia_safe::BlendMode::Multiply,
        BlendMode::Screen => skia_safe::BlendMode::Screen,
        BlendMode::Overlay => skia_safe::BlendMode::Overlay,
        BlendMode::Darken => skia_safe::BlendMode::Darken,
        BlendMode::Lighten => skia_safe::BlendMode::Lighten,
        BlendMode::ColorDodge => skia_safe::BlendMode::ColorDodge,
        BlendMode::ColorBurn => skia_safe::BlendMode::ColorBurn,
        BlendMode::HardLight => skia_safe::BlendMode::HardLight,
        BlendMode::SoftLight => skia_safe::BlendMode::SoftLight,
        BlendMode::Difference => skia_safe::BlendMode::Difference,
        BlendMode::Exclusion => skia_safe::BlendMode::Exclusion,
        BlendMode::Hue => skia_safe::BlendMode::Hue,
        BlendMode::Saturation => skia_safe::BlendMode::Saturation,
        BlendMode::Color => skia_safe::BlendMode::Color,
        BlendMode::Luminosity => skia_safe::BlendMode::Luminosity,
        BlendMode::PlusLighter => skia_safe::BlendMode::Plus,
    }
}

/// Builds a stack-allocated layer [`Paint`] with `mode` applied for `Canvas::save_layer`.
#[inline]
pub(crate) fn blend_mode_layer_paint(mode: BlendMode) -> Paint {
    let mut paint = Paint::default();
    paint.set_blend_mode(to_skia_blend_mode(mode));
    paint
}

const MAX_MASK_BITMAP_CACHE_ENTRIES: usize = 32;

/// Bounded LRU cache of decoded local/data-URI mask [`Image`]s (keyed by URI; luminance-to-alpha
/// is applied via Skia's `luma_color_filter` on the `Paint`, so one decoded `Image` serves both
/// `MaskMode::Alpha` and `MaskMode::Luminance`).
#[derive(Debug, Default)]
struct MaskBitmapCache {
    entries: Vec<(Arc<str>, Option<Image>)>,
}

impl MaskBitmapCache {
    fn get_or_decode(&mut self, uri: &Arc<str>) -> Option<Image> {
        if let Some(pos) = self
            .entries
            .iter()
            .position(|(k, _)| Arc::ptr_eq(k, uri) || k.as_ref() == uri.as_ref())
        {
            if pos != 0 {
                self.entries[..=pos].rotate_right(1);
            }
            return self.entries[0].1.clone();
        }
        let decoded = decode_local_mask_bitmap(uri);
        if self.entries.len() >= MAX_MASK_BITMAP_CACHE_ENTRIES {
            self.entries.pop();
        }
        self.entries.insert(0, (Arc::clone(uri), decoded.clone()));
        decoded
    }

    #[inline]
    fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Reusable stack-indexed pool of [`MaskImage`] buffers preserving inner `Vec`/`String`
/// capacities across frames so warm replays with active masks perform zero heap allocations,
/// paired with a bounded LRU cache of decoded mask bitmaps.
#[derive(Debug, Default)]
pub(crate) struct MaskSlotPool {
    slots: Vec<MaskImage>,
    len: usize,
    bitmaps: MaskBitmapCache,
}

impl MaskSlotPool {
    #[inline]
    pub(crate) fn reset(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub(crate) fn clear_images(&mut self) {
        self.bitmaps.clear();
    }

    #[inline]
    pub(crate) fn push(&mut self, src: &MaskImage) -> u32 {
        let idx = self.len;
        if idx < self.slots.len() {
            self.slots[idx].clone_from(src);
        } else {
            self.slots.push(src.clone());
        }
        self.len += 1;
        idx as u32
    }

    #[inline]
    pub(crate) fn draw_slot(
        &mut self,
        idx: u32,
        canvas: &Canvas,
        rect: LayoutRect,
        paint: &mut Paint,
        scratch: &mut GradientScratch,
    ) {
        if let Some(mask) = self.slots.get(idx as usize) {
            draw_mask_layer_cached(canvas, rect, mask, paint, scratch, &mut self.bitmaps);
        }
    }

    #[inline]
    pub(crate) fn pop(&mut self) {
        self.len = self.len.saturating_sub(1);
    }
}

/// Applies `mask` onto the currently active `save_layer` via `BlendMode::DstIn` (using
/// `luma_color_filter::new()` when `mask.mode == MaskMode::Luminance`).
fn draw_mask_layer_cached(
    canvas: &Canvas,
    rect: LayoutRect,
    mask: &MaskImage,
    paint: &mut Paint,
    scratch: &mut GradientScratch,
    bitmap_cache: &mut MaskBitmapCache,
) {
    if !rect_is_valid(rect) {
        return;
    }
    let sk_rect = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    paint.set_anti_alias(true);
    paint.set_style(PaintStyle::Fill);
    paint.set_blend_mode(skia_safe::BlendMode::DstIn);
    paint.set_shader(None);
    paint.set_color_filter(if mask.mode == MaskMode::Luminance {
        Some(luma_color_filter::new())
    } else {
        None
    });

    let mut drew = false;
    match &mask.kind {
        MaskImageKind::Linear { angle_deg, stops } => {
            if stops.len() >= 2 {
                let (p0, p1) = LinearGradient::endpoints_for(
                    *angle_deg,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                );
                if let Some(shader) = build_linear_shader(p0, p1, stops, scratch) {
                    paint.set_shader(shader);
                    canvas.draw_rect(sk_rect, paint);
                    drew = true;
                }
            } else if let Some(s) = stops.first() {
                paint.set_color(to_skia_color(s.color));
                canvas.draw_rect(sk_rect, paint);
                drew = true;
            }
        }
        MaskImageKind::Radial {
            cx: center_x,
            cy: center_y,
            rx: radius_x,
            ry: radius_y,
            stops,
        } => {
            if stops.len() >= 2 {
                let cx = rect.x + rect.width * if center_x.is_finite() { *center_x } else { 0.5 };
                let cy = rect.y + rect.height * if center_y.is_finite() { *center_y } else { 0.5 };
                let rx =
                    (if radius_x.is_finite() { radius_x.max(0.0) } else { 1.0 }) * rect.width * 0.5;
                let ry = (if radius_y.is_finite() { radius_y.max(0.0) } else { 1.0 })
                    * rect.height
                    * 0.5;
                if rx <= 1e-6 || ry <= 1e-6 {
                    if let Some(last) = stops.last() {
                        paint.set_color(to_skia_color(last.color));
                        canvas.draw_rect(sk_rect, paint);
                        drew = true;
                    }
                } else if let Some(shader) = build_radial_shader(cx, cy, rx, ry, stops, scratch) {
                    paint.set_shader(shader);
                    canvas.draw_rect(sk_rect, paint);
                    drew = true;
                }
            }
        }
        MaskImageKind::Conic {
            cx: center_x,
            cy: center_y,
            start_angle_rad,
            stops,
        } => {
            if stops.len() >= 2 {
                let cx = rect.x + rect.width * if center_x.is_finite() { *center_x } else { 0.5 };
                let cy = rect.y + rect.height * if center_y.is_finite() { *center_y } else { 0.5 };
                let start = if start_angle_rad.is_finite() { *start_angle_rad } else { 0.0 };
                if let Some(shader) = build_conic_fill(cx, cy, start, stops, scratch) {
                    paint.set_shader(shader);
                    canvas.draw_rect(sk_rect, paint);
                    drew = true;
                }
            }
        }
        MaskImageKind::Image { uri } => {
            if let Some(img) = bitmap_cache.get_or_decode(uri)
                && img.width() > 0
                && img.height() > 0
            {
                let mut m = Matrix::new_identity();
                m.pre_translate((rect.x, rect.y));
                m.pre_scale(
                    (rect.width / img.width() as f32, rect.height / img.height() as f32),
                    None,
                );
                if let Some(shader) = img.to_shader(
                    (TileMode::Clamp, TileMode::Clamp),
                    SamplingOptions::default(),
                    Some(&m),
                ) {
                    paint.set_shader(shader);
                    canvas.draw_rect(sk_rect, paint);
                    drew = true;
                }
            }
        }
        MaskImageKind::Cutout { shapes, clip_to_box } => {
            // Layer fallback (only reached for `clip_to_box: true` past the 64-deep inline
            // `ScopeStack` bitset; normal depths take the zero-saveLayer `CutoutClip` path).
            paint.set_color_filter(None);
            if *clip_to_box {
                paint.set_color(skia_safe::Color::WHITE);
                paint.set_blend_mode(skia_safe::BlendMode::DstIn);
                canvas.draw_rect(sk_rect, paint);
            }
            paint.set_color(skia_safe::Color::WHITE);
            paint.set_blend_mode(skia_safe::BlendMode::DstOut);
            for shape in shapes.iter() {
                let path = super::shapes::build_box_shape_path(rect, shape, 0.0);
                if !path.is_empty() {
                    canvas.draw_path(&path, paint);
                }
            }
            drew = true;
        }
    }

    let _ = drew;
    paint.set_shader(None);
    paint.set_color_filter(None);
    paint.set_blend_mode(skia_safe::BlendMode::SrcOver);
}

use nativeview_abi::strip_prefix_ignore_ascii_case;

/// Normalizes a local `file://` URI (case-insensitive scheme) to a filesystem path, stripping a
/// leading `/` before Windows drive letters (`/[A-Za-z]:/`) to match `D2DBlendMask.cpp`.
fn normalize_local_file_path(uri: &str) -> Option<&str> {
    let path = strip_prefix_ignore_ascii_case(uri, "file://")?;
    let bytes = path.as_bytes();
    if bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        return Some(&path[1..]);
    }
    Some(path)
}

/// Extracts the base64 payload from a case-insensitive `data:...;base64,<payload>` URI.
fn extract_base64_data_uri(uri: &str) -> Option<&str> {
    let rest = strip_prefix_ignore_ascii_case(uri, "data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let suffix_start = meta.len().checked_sub(";base64".len())?;
    meta.get(suffix_start..)?
        .eq_ignore_ascii_case(";base64")
        .then_some(payload)
}

fn decode_local_mask_bitmap(uri: &str) -> Option<Image> {
    if let Some(path) = normalize_local_file_path(uri) {
        let bytes = std::fs::read(path).ok()?;
        return Image::from_encoded(Data::new_copy(&bytes));
    }
    if let Some(payload) = extract_base64_data_uri(uri) {
        let bytes = decode_base64(payload)?;
        return Image::from_encoded(Data::new_copy(&bytes));
    }
    None
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod uri_tests {
    use super::{extract_base64_data_uri, normalize_local_file_path};

    #[test]
    fn normalizes_case_insensitive_file_and_windows_drive_uris() {
        assert_eq!(normalize_local_file_path("file:///tmp/mask.png"), Some("/tmp/mask.png"));
        assert_eq!(normalize_local_file_path("FILE:///tmp/mask.png"), Some("/tmp/mask.png"));
        assert_eq!(normalize_local_file_path("file:///C:/dir/mask.png"), Some("C:/dir/mask.png"));
        assert_eq!(normalize_local_file_path("FiLe:///d:/mask.png"), Some("d:/mask.png"));
        assert_eq!(normalize_local_file_path("https://example.com/mask.png"), None);
    }

    #[test]
    fn extracts_case_insensitive_data_base64_uris() {
        assert_eq!(extract_base64_data_uri("data:image/png;base64,AAAA"), Some("AAAA"));
        assert_eq!(extract_base64_data_uri("DATA:image/png;BASE64,BBBB"), Some("BBBB"));
        assert_eq!(extract_base64_data_uri("data:image/svg+xml,<svg/>"), None);
    }
}
