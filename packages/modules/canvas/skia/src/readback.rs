//! Skia offscreen bitmap readback (`to_blob` / `readback_rgba`) and [`CanvasReadbackBackend`]
//! adapter for [`CanvasSkiaSystem`].

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{to_skia_color, PluginCanvas};
use nativeview_canvas::readback::encode_bounded_canvas_blob;
use nativeview_canvas::{
    resolve_readback_size, Canvas, CanvasReadbackBackend, CanvasReadbackError,
    CanvasReadbackFormat, CanvasReadbackOptions, CanvasReadbackResult, DrawList,
};
use nativeview_store::{NodeId, NodeStore, Rgba};
use skia_safe::{jpeg_encoder, png_encoder, webp_encoder, AlphaType, ColorType, ImageInfo, Surface};

use crate::{CanvasSkiaSystem, SkiaCanvasPainter};

/// [`CanvasReadbackBackend`] borrowing a [`CanvasSkiaSystem`] and live [`NodeStore`].
pub struct SkiaCanvasReadback<'a> {
    system: &'a CanvasSkiaSystem,
    store: &'a NodeStore,
}

impl<'a> SkiaCanvasReadback<'a> {
    /// Creates a [`CanvasReadbackBackend`] adapter over `system` and `store`.
    #[inline]
    #[must_use]
    pub const fn new(system: &'a CanvasSkiaSystem, store: &'a NodeStore) -> Self {
        Self { system, store }
    }
}

impl CanvasReadbackBackend for SkiaCanvasReadback<'_> {
    fn to_blob(
        &self,
        node: NodeId,
        width: u32,
        height: u32,
        options: CanvasReadbackOptions,
    ) -> Result<CanvasReadbackResult, CanvasReadbackError> {
        self.system.to_blob(self.store, node, width, height, options)
    }
}

fn surface_has_non_opaque_pixel(surface: &mut Surface) -> bool {
    let Some(pixmap) = surface.peek_pixels() else {
        return true;
    };
    if !matches!(pixmap.color_type(), ColorType::RGBA8888 | ColorType::BGRA8888) {
        return true;
    }
    let Some(bytes) = pixmap.bytes() else {
        return true;
    };
    let width = pixmap.width().max(0) as usize;
    let height = pixmap.height().max(0) as usize;
    let row_bytes = pixmap.row_bytes();
    let used_bytes = width.saturating_mul(4);
    for row in 0..height {
        let start = row.saturating_mul(row_bytes);
        let Some(slice) = bytes.get(start..start + used_bytes) else {
            return true;
        };
        if slice.as_chunks::<4>().0.iter().any(|px| px[3] != 255) {
            return true;
        }
    }
    false
}

fn encode_surface(
    surface: &mut Surface,
    format: CanvasReadbackFormat,
    quality: u8,
) -> Result<(CanvasReadbackFormat, Vec<u8>), CanvasReadbackError> {
    let pixmap = surface.peek_pixels().ok_or_else(|| {
        CanvasReadbackError::EncodeFailed("skia surface has no CPU pixmap".to_owned())
    })?;
    let mut out = Vec::new();
    let ok = match format {
        CanvasReadbackFormat::Png => {
            png_encoder::encode(&pixmap, &mut out, &png_encoder::Options::default())
        }
        CanvasReadbackFormat::Jpeg => jpeg_encoder::encode(
            &pixmap,
            &mut out,
            &jpeg_encoder::Options {
                quality: u32::from(quality.clamp(1, 100)),
                ..Default::default()
            },
        ),
        CanvasReadbackFormat::Webp => webp_encoder::encode(
            &pixmap,
            &mut out,
            &webp_encoder::Options {
                compression: webp_encoder::Compression::Lossy,
                quality: f32::from(quality.clamp(1, 100)),
            },
        ),
    };
    if ok {
        Ok((format, out))
    } else {
        Err(CanvasReadbackError::EncodeFailed(format!(
            "skia encode failed for {format:?}"
        )))
    }
}

impl CanvasSkiaSystem {
    /// Returns a [`SkiaCanvasReadback`] implementing [`CanvasReadbackBackend`] for `store`.
    #[inline]
    #[must_use]
    pub const fn readback_backend<'a>(&'a self, store: &'a NodeStore) -> SkiaCanvasReadback<'a> {
        SkiaCanvasReadback::new(self, store)
    }

    /// Renders `node` (either its bound [`DirectCanvasRegistry`] closure or its recorded
    /// [`DrawList`]) onto an isolated offscreen Skia raster surface and returns straight-alpha
    /// RGBA8888 pixels `(phys_w, phys_h, rgba)`.
    pub fn readback_rgba(
        &self,
        store: &NodeStore,
        node: NodeId,
        width: u32,
        height: u32,
        scale: f32,
        background: ColorRgba,
    ) -> Result<(u32, u32, Vec<u8>), CanvasReadbackError> {
        let mut surface =
            self.render_node_to_surface(store, node, width, height, scale, background)?;
        let (pw, ph, _) = resolve_readback_size(width, height, scale)?;
        let info = ImageInfo::new(
            (pw as i32, ph as i32),
            ColorType::RGBA8888,
            AlphaType::Unpremul,
            None,
        );
        let row_bytes = (pw as usize) * 4;
        let mut rgba = vec![0u8; row_bytes * (ph as usize)];
        if !surface.read_pixels(&info, &mut rgba, row_bytes, (0, 0)) {
            return Err(CanvasReadbackError::EncodeFailed(
                "skia read_pixels returned false".to_owned(),
            ));
        }
        Ok((pw, ph, rgba))
    }

    /// Renders `node` onto an offscreen Skia surface and encodes it to PNG, JPEG, or WebP bytes
    /// enforcing `options.max_bytes` via the shared [`encode_bounded_canvas_blob`] policy. JPEG
    /// output clears with [`CanvasReadbackOptions::effective_background`] so every pixel is opaque
    /// (premultiplied and straight alpha coincide) before the alpha-less encoder runs.
    pub fn to_blob(
        &self,
        store: &NodeStore,
        node: NodeId,
        width: u32,
        height: u32,
        options: CanvasReadbackOptions,
    ) -> Result<CanvasReadbackResult, CanvasReadbackError> {
        let (pw, ph, _) = resolve_readback_size(width, height, options.scale)?;
        let effective_bg = options.effective_background();
        let mut surface = self.render_node_to_surface(
            store,
            node,
            width,
            height,
            options.scale,
            effective_bg,
        )?;
        if options.format == CanvasReadbackFormat::Jpeg && surface_has_non_opaque_pixel(&mut surface)
        {
            let mut flattened = skia_safe::surfaces::raster_n32_premul((pw as i32, ph as i32))
                .ok_or_else(|| {
                    CanvasReadbackError::EncodeFailed(format!(
                        "failed to allocate {pw}x{ph} Skia JPEG flatten surface"
                    ))
                })?;
            let snapshot = surface.image_snapshot();
            let canvas = flattened.canvas();
            canvas.clear(to_skia_color(effective_bg));
            canvas.draw_image(&snapshot, (0.0, 0.0), None);
            surface = flattened;
        }
        encode_bounded_canvas_blob(pw, ph, options, |q| {
            encode_surface(&mut surface, options.format, q)
        })
    }

    fn render_node_to_surface(
        &self,
        store: &NodeStore,
        node: NodeId,
        width: u32,
        height: u32,
        scale: f32,
        background: ColorRgba,
    ) -> Result<Surface, CanvasReadbackError> {
        let Some(row) = store.try_row::<Canvas>(node) else {
            return Err(CanvasReadbackError::NodeNotFound(node));
        };
        let (pw, ph, s) = resolve_readback_size(width, height, scale)?;
        let mut surface = skia_safe::surfaces::raster_n32_premul((pw as i32, ph as i32))
            .ok_or_else(|| {
                CanvasReadbackError::EncodeFailed(format!(
                    "failed to allocate {pw}x{ph} Skia surface"
                ))
            })?;
        {
            let canvas = surface.canvas();
            canvas.clear(to_skia_color(background));
            if (s - 1.0).abs() > f32::EPSILON {
                canvas.scale((s, s));
            }
            let target = PluginCanvas::new(canvas, width as f32, height as f32, Rgba::BLACK);
            let (mut painter, size) = SkiaCanvasPainter::new(&target);
            let painted_direct = self
                .direct()
                .is_some_and(|reg| reg.paint(node, &mut painter, size));
            if !painted_direct
                && let Some(dl) = store.resource::<DrawList>(row.draw_list())
            {
                dl.replay(&mut painter);
            }
        }
        Ok(surface)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_abi::ColorRgba;
    use nativeview_canvas::{
        Canvas, CanvasReadbackBackend, CanvasReadbackError, CanvasReadbackFormat,
        CanvasReadbackOptions, DirectCanvasRegistry, DrawListRecorder,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    use crate::CanvasSkiaSystem;

    #[test]
    fn skia_canvas_readback_supports_draw_list_direct_and_size_bounds() {
        let mut rec = DrawListRecorder::new();
        rec.clear(ColorRgba::rgb(20, 40, 80))
            .fill_rect(4.0, 4.0, 24.0, 24.0, ColorRgba::rgb(240, 180, 30));
        let dl = rec.finish();

        let direct = DirectCanvasRegistry::new();
        let mut store = NodeStore::new();
        let (recorded_node, direct_node) = {
            let mut tx = store.tx();
            let n1 = tx.create();
            let n2 = tx.create();
            tx.set_children(NodeId::ROOT, &[n1, n2]);
            tx.edit::<Canvas>(n1).draw_list_ephemeral(&dl).generation(1);
            direct.bind_arc(
                &mut tx,
                n2,
                Arc::new(|painter, size| {
                    painter.clear(ColorRgba::rgb(10, 160, 90));
                    painter.fill_circle(size.width * 0.5, size.height * 0.5, 8.0, ColorRgba::WHITE);
                }),
            );
            tx.commit_into(&mut ChangeSet::default());
            (n1, n2)
        };
        let sys = CanvasSkiaSystem::with_direct(direct);

        let (w, h, rgba) = sys
            .readback_rgba(&store, recorded_node, 32, 32, 1.0, ColorRgba::TRANSPARENT)
            .expect("recorded rgba");
        assert_eq!((w, h), (32, 32));
        let center = ((16 * 32 + 16) * 4) as usize;
        assert_eq!(&rgba[center..center + 3], &[240, 180, 30]);

        let backend = sys.readback_backend(&store);
        let direct_blob = backend
            .to_blob(
                direct_node,
                32,
                32,
                CanvasReadbackOptions {
                    format: CanvasReadbackFormat::Webp,
                    quality: 85,
                    max_bytes: Some(4096),
                    ..CanvasReadbackOptions::default()
                },
            )
            .expect("direct webp blob");
        assert_eq!(direct_blob.mime_type, "image/webp");
        assert!(direct_blob.bytes.len() <= 4096);
        assert_eq!(&direct_blob.bytes[..4], b"RIFF");

        let jpeg_blob = backend
            .to_blob(
                recorded_node,
                32,
                32,
                CanvasReadbackOptions {
                    format: CanvasReadbackFormat::Jpeg,
                    quality: 80,
                    ..CanvasReadbackOptions::default()
                },
            )
            .expect("jpeg blob");
        assert_eq!(&jpeg_blob.bytes[..2], &[0xFF, 0xD8]);

        assert!(matches!(
            backend.to_blob(recorded_node, 0, 32, CanvasReadbackOptions::default()),
            Err(CanvasReadbackError::InvalidDimensions { .. })
        ));
    }

    #[test]
    fn jpeg_readback_flattens_transparent_background_onto_white() {
        let mut rec = DrawListRecorder::new();
        rec.fill_rect(8.0, 8.0, 16.0, 16.0, ColorRgba::rgb(20, 40, 200));
        let dl = rec.finish();
        let mut store = NodeStore::new();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Canvas>(n).draw_list_ephemeral(&dl).generation(1);
            tx.commit_into(&mut ChangeSet::default());
            n
        };
        let sys = CanvasSkiaSystem::with_direct(DirectCanvasRegistry::new());
        let decode = |background: ColorRgba| {
            let blob = sys
                .readback_backend(&store)
                .to_blob(node, 32, 32, CanvasReadbackOptions {
                    format: CanvasReadbackFormat::Jpeg,
                    quality: 95,
                    background,
                    ..CanvasReadbackOptions::default()
                })
                .expect("jpeg blob");
            let mut codec = skia_safe::Codec::from_data(skia_safe::Data::new_copy(&blob.bytes)).expect("jpeg codec");
            let info = skia_safe::ImageInfo::new((32, 32), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Unpremul, None);
            let mut px = vec![0u8; 32 * 32 * 4];
            assert_eq!(codec.get_pixels_with_options(&info, &mut px, 32 * 4, None), skia_safe::codec::Result::Success);
            px
        };
        for background in [ColorRgba::TRANSPARENT, ColorRgba::rgba(255, 0, 0, 0)] {
            let px = decode(background);
            assert!(px[..3].iter().all(|&c| c >= 245), "uncovered corner must flatten to white, got {:?}", &px[..4]);
            let center = (16 * 32 + 16) * 4;
            assert!(px[center + 2] > 150 && px[center] < 80, "painted rect must survive: {:?}", &px[center..center + 4]);
        }
        let half_black = decode(ColorRgba::rgba(0, 0, 0, 128));
        assert!(half_black[..3].iter().all(|&c| (120..=135).contains(&c)), "50% black over white: {:?}", &half_black[..4]);
    }

    #[test]
    fn jpeg_readback_flattens_after_transparent_clear_matching_web() {
        let mut rec = DrawListRecorder::new();
        rec.clear(ColorRgba::TRANSPARENT)
            .fill_rect(0.0, 0.0, 32.0, 32.0, ColorRgba::rgba(255, 0, 0, 128));
        let dl = rec.finish();
        let mut store = NodeStore::new();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Canvas>(n).draw_list_ephemeral(&dl).generation(1);
            tx.commit_into(&mut ChangeSet::default());
            n
        };
        let sys = CanvasSkiaSystem::with_direct(DirectCanvasRegistry::new());
        let blob = sys
            .readback_backend(&store)
            .to_blob(
                node,
                32,
                32,
                CanvasReadbackOptions {
                    format: CanvasReadbackFormat::Jpeg,
                    quality: 95,
                    background: ColorRgba::TRANSPARENT,
                    ..CanvasReadbackOptions::default()
                },
            )
            .expect("jpeg blob after transparent clear");
        let mut codec = skia_safe::Codec::from_data(skia_safe::Data::new_copy(&blob.bytes))
            .expect("jpeg codec");
        let info = skia_safe::ImageInfo::new(
            (32, 32),
            skia_safe::ColorType::RGBA8888,
            skia_safe::AlphaType::Unpremul,
            None,
        );
        let mut px = vec![0u8; 32 * 32 * 4];
        assert_eq!(
            codec.get_pixels_with_options(&info, &mut px, 32 * 4, None),
            skia_safe::codec::Result::Success
        );
        let center = (16 * 32 + 16) * 4;
        assert!(
            px[center] >= 240 && (115..=145).contains(&px[center + 1]) && (115..=145).contains(&px[center + 2]),
            "translucent red over transparent clear must flatten to pink on white, got {:?}",
            &px[center..center + 4]
        );
    }
}
