//! Embeds inline raster bytes and image data URIs with the shared crop and fit geometry. External URLs are omitted.
#![warn(missing_docs)]

use base64::{Engine as _, engine::general_purpose::STANDARD};
use nativeview_abi::{strip_prefix_ignore_ascii_case, xxh64};
use nativeview_backend_svg::FragmentCache;
use nativeview_backend_svg::{
    CompositorTableSystem, SvgBackend, SvgPainter, SvgTableRegistry, SvgTableSystem,
};
use nativeview_image::{DataUriAssetSource, peek_image_dimensions, sniff_image_mime};
use nativeview_image::{
    Image, ImageMeasureHook, ImageSampling, ImageSrcView, compute_placement,
    decode_encoded_bytes_scaled, decode_image_uri, encode_rgba_png, read_image_src,
};
use nativeview_layout::StoreLayoutEngine;
use nativeview_resources::AssetSource;
use nativeview_store::Rgba;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::paint_watched_slots;
use std::fmt::Write as _;

/// Registers the image exporter before the first commit.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut SvgBackend<L>) {
    backend.register_table_system(ImageSvgSystem::default());
    backend.register_measure_hook(Image::slot(), std::sync::Arc::new(ImageMeasureHook));
}

/// Registers the painter in a standalone registry.
pub fn register(registry: &mut SvgTableRegistry) {
    registry.register(ImageSvgSystem::default());
}

/// Standalone vector export for [Image] nodes.
#[derive(Default)]
pub struct ImageSvgSystem(FragmentCache<(u64, Option<Rgba>), (u32, u32)>);

impl CompositorTableSystem for ImageSvgSystem {
    fn slot(&self) -> TableSlot {
        Image::slot()
    }
    fn watched_slots(&self) -> TableSet {
        paint_watched_slots()
    }
    fn paint_phase(&self) -> nativeview_backend_svg::SvgPaintPhase {
        nativeview_backend_svg::SvgPaintPhase::BeforeBorders
    }
    fn reset(&self) {
        self.0.clear();
    }
}

impl SvgTableSystem for ImageSvgSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut SvgPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Image>(node) else {
            return false;
        };
        if !painter.has_area() {
            return false;
        }
        let (w, h) = (painter.width(), painter.height());
        let Some(src) = read_image_src(store, row.src()) else {
            return false;
        };
        // Never resolve remote, filesystem or registered asset paths during export.
        let hash = match src {
            ImageSrcView::Url(uri)
                if strip_prefix_ignore_ascii_case(uri, "data:image/").is_some() =>
            {
                xxh64(uri.as_bytes(), 0)
            }
            ImageSrcView::EncodedBytes(bytes) => xxh64(bytes, 1),
            _ => return false,
        };
        let Some(image) = self
            .0
            .get_or_build((hash, row.tint()), || encode(src, row.tint()))
        else {
            return false;
        };
        let (iw, ih) = image.1;
        let Some(p) = compute_placement(0.0, 0.0, w, h, iw as f32, ih as f32, row.framing()) else {
            return false;
        };
        painter.title(row.alt());
        let rounded = painter.radius() > 0.0;
        if rounded {
            let curve = store
                .try_row::<nativeview_tables::tables::Visual>(node)
                .map(|visual| visual.corner_curve())
                .unwrap_or_default();
            painter.push_clip_rounded_rect(0.0, 0.0, w, h, painter.radius(), curve);
        }
        painter.push_clip_rect(p.dst_x, p.dst_y, p.dst_w, p.dst_h);
        painter.write_body(|out| {
            out.push_str("<image");
            for (attr, value) in [
                (" x", p.image_x),
                (" y", p.image_y),
                (" width", p.image_w),
                (" height", p.image_h),
            ] {
                out.push_str(attr);
                out.push_str("=\"");
                SvgPainter::write_coordinate(out, value);
                out.push('"');
            }
            out.push_str(" preserveAspectRatio=\"none\"");
            if row.sampling() == ImageSampling::Nearest {
                out.push_str(" image-rendering=\"pixelated\"");
            }
            out.push_str(" href=\"");
            out.push_str(&image.0);
            out.push_str("\"/>");
        });
        painter.pop_clip();
        if rounded {
            painter.pop_clip();
        }
        true
    }
}

// Keep original raster bytes (including animated GIFs) when pixels are unchanged.
// Rebuild the URI from the sniffed raster type, never from untrusted markup.
fn encoded(mime: &str, bytes: &[u8]) -> String {
    let mut uri = String::with_capacity(mime.len() + 13 + bytes.len().div_ceil(3) * 4);
    let _ = write!(uri, "data:{mime};base64,");
    STANDARD.encode_string(bytes, &mut uri);
    uri
}

fn encode(src: ImageSrcView<'_>, tint: Option<Rgba>) -> Option<(String, (u32, u32))> {
    let payload;
    let bytes = match src {
        ImageSrcView::Url(uri)
            if strip_prefix_ignore_ascii_case(uri, "data:image/rgba;").is_some() =>
        {
            return encode_pixels(decode_image_uri(uri).ok()?, tint);
        }
        ImageSrcView::Url(uri) => {
            payload = DataUriAssetSource::default().load(uri)?.ok()?;
            &payload.bytes[..]
        }
        ImageSrcView::EncodedBytes(bytes) => bytes,
    };
    if tint.is_none()
        && let (Some(size), Some(mime)) = (peek_image_dimensions(bytes), sniff_image_mime(bytes))
    {
        // Preserve the source. A valid header establishes framing; the SVG
        // viewer remains responsible for decoding the compressed body.
        return Some((encoded(mime, bytes), size));
    }
    encode_pixels(decode_encoded_bytes_scaled(bytes, None).ok()?, tint)
}

fn encode_pixels(
    image: nativeview_image::DecodedImage,
    tint: Option<Rgba>,
) -> Option<(String, (u32, u32))> {
    let (w, h) = (image.width(), image.height());
    let mut bytes = image.into_rgba();
    if let Some(tint) = tint {
        for px in bytes.chunks_exact_mut(4) {
            let alpha = ((u16::from(px[3]) * u16::from(tint.a()) + 127) / 255) as u8;
            px.copy_from_slice(&[tint.r(), tint.g(), tint.b(), alpha]);
        }
    }
    let png = encode_rgba_png(w, h, &bytes).ok()?;
    Some((encoded("image/png", &png), (w, h)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_untinted_raster_headers_and_bytes_and_rejects_vector_markup() {
        let cases: &[(&str,&[u8])] = &[
            ("image/jpeg", b"\xff\xd8\xff\xc0\x00\x0b\x08\x00\x01\x00\x01\x01\x01\x11\x00\xff\xd9"),
            ("image/gif", b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;"),
            ("image/webp", b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\0\0\0\0\0\0"),
        ];
        for &(mime, bytes) in cases {
            let (uri, size) =
                encode(ImageSrcView::EncodedBytes(bytes), None).expect("raster header");
            assert_eq!(size, (1, 1));
            assert_eq!(
                uri,
                format!("data:{mime};base64,{}", STANDARD.encode(bytes))
            );
        }
        assert!(
            encode(
                ImageSrcView::Url("data:image/svg+xml;base64,PHN2Zy8+"),
                None
            )
            .is_none()
        );
    }
}
