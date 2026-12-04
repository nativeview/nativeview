//! `PixelBuffer` readbacks as `nativeview-golden` images.

use nativeview_backend_skia::PixelBuffer;
use nativeview_golden::RgbaImage;

/// The straight-alpha RGBA image of `buf` (opaque when it has no alpha plane).
pub fn rgba(buf: &PixelBuffer) -> RgbaImage {
    RgbaImage::from_rgba(buf.width(), buf.height(), buf.to_rgba8()).expect("tight RGBA")
}
