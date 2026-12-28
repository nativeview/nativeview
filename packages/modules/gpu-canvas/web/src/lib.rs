//! Web DOM and SSR [`WebTableSystem`] leaf adapter for `nv.gpu_surface` ([`GpuSurfaceWebSystem`]).
//!
//! Binds [`GpuSurface`] nodes to HTML5 `<canvas>` elements with `object-fit:contain;`
//! (`ImageFit::Contain`), emitting deterministic SSR attributes and uploading the latest
//! CPU-mappable RGBA8/BGRA8 frame from [`GpuSurfaceFrameHub`] via Canvas 2D `putImageData` on
//! `wasm32`.

use core::fmt::Write as _;
use std::sync::Arc;

use nativeview_backend_web::table_system::css_lock::{
    format_usize_ascii, push_replaced_inset_size_rule,
};
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_gpu_canvas::{GpuSurface, GpuSurfaceFrameHub};
use nativeview_media_fit::{compute_placement, ImageFit, ImagePlacement};
use nativeview_resources::external_frame::FramePixelFormat;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::Layout;

/// Maximum pixel dimension accepted by [`normalize_rgba8_pixels`].
pub const MAX_WEB_SURFACE_DIMENSION: u32 = 16_384;

/// Maximum normalized RGBA8 buffer size accepted on Web (256 MiB).
pub const MAX_WEB_SURFACE_BYTES: usize = 256 * 1024 * 1024;

/// Computes `ImageFit::Contain` placement for a GPU surface frame inside a destination viewport.
#[must_use]
pub fn compute_surface_contain_placement(
    dst_w: f32,
    dst_h: f32,
    src_w: u32,
    src_h: u32,
) -> Option<ImagePlacement> {
    compute_placement(0.0, 0.0, dst_w, dst_h, src_w as f32, src_h as f32, ImageFit::Contain)
}

/// Validates frame dimensions/stride/length against overflow and produces tightly packed RGBA8888
/// bytes ready for `ImageData` / `CanvasRenderingContext2d::putImageData`.
#[must_use]
pub fn normalize_rgba8_pixels(
    width: u32,
    height: u32,
    stride_bytes: u32,
    pixel_format: FramePixelFormat,
    src: &[u8],
) -> Option<Vec<u8>> {
    if width == 0
        || height == 0
        || width > MAX_WEB_SURFACE_DIMENSION
        || height > MAX_WEB_SURFACE_DIMENSION
    {
        return None;
    }
    if !matches!(
        pixel_format,
        FramePixelFormat::Rgba8 | FramePixelFormat::Bgra8
    ) {
        return None;
    }
    let row_bytes = usize::try_from(width).ok()?.checked_mul(4)?;
    let stride = usize::try_from(stride_bytes).ok()?;
    let h = usize::try_from(height).ok()?;
    if stride < row_bytes {
        return None;
    }
    let required = stride.checked_mul(h - 1)?.checked_add(row_bytes)?;
    let tight_len = row_bytes.checked_mul(h)?;
    if tight_len > MAX_WEB_SURFACE_BYTES || src.len() < required {
        return None;
    }

    let mut out = vec![0u8; tight_len];
    match pixel_format {
        FramePixelFormat::Rgba8 => {
            if stride == row_bytes {
                out.copy_from_slice(&src[..tight_len]);
            } else {
                for y in 0..h {
                    let s0 = y * stride;
                    let d0 = y * row_bytes;
                    out[d0..d0 + row_bytes].copy_from_slice(&src[s0..s0 + row_bytes]);
                }
            }
        }
        FramePixelFormat::Bgra8 => {
            for y in 0..h {
                let s0 = y * stride;
                let d0 = y * row_bytes;
                let src_row = &src[s0..s0 + row_bytes];
                let dst_row = &mut out[d0..d0 + row_bytes];
                for (sp, dp) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                {
                    dp[0] = sp[2];
                    dp[1] = sp[1];
                    dp[2] = sp[0];
                    dp[3] = sp[3];
                }
            }
        }
        _ => return None,
    }
    Some(out)
}

/// [`WebTableSystem`] plugin for [`GpuSurface`] (`nv.gpu_surface`).
///
/// - `tag_name`: `"canvas"`.
/// - `write_structural_css`: emits `object-fit:contain;` (`ImageFit::Contain`).
/// - `write_ssr_attrs` & `commit_node`: syncs `data-nv-gpu-surface` and queues Step-6 connected
///   frame upload on `wasm32`.
/// - `sync_connected` (`wasm32`): fetches the latest [`ExternalFrameLease`] from
///   [`GpuSurfaceFrameHub`], normalizes CPU RGBA8/BGRA8 bytes, and calls `putImageData`.
#[derive(Debug, Clone)]
pub struct GpuSurfaceWebSystem {
    hub: Arc<GpuSurfaceFrameHub>,
}

impl Default for GpuSurfaceWebSystem {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl GpuSurfaceWebSystem {
    /// Creates a plugin backed by the process-wide [`GpuSurfaceFrameHub::shared`].
    #[must_use]
    #[inline]
    pub fn new() -> Self {
        Self {
            hub: GpuSurfaceFrameHub::shared(),
        }
    }

    /// Creates a plugin backed by an explicit [`GpuSurfaceFrameHub`].
    #[must_use]
    #[inline]
    pub fn with_hub(hub: Arc<GpuSurfaceFrameHub>) -> Self {
        Self { hub }
    }

    /// Returns the attached [`GpuSurfaceFrameHub`].
    #[must_use]
    #[inline]
    pub fn hub(&self) -> &Arc<GpuSurfaceFrameHub> {
        &self.hub
    }
}

impl WebTableSystem for GpuSurfaceWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        GpuSurface::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        120
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::STYLE
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::STRUCTURAL_CSS
    }

    #[inline]
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("canvas")
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit())
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        if store.try_row::<GpuSurface>(node).is_some() {
            push_replaced_inset_size_rule(store, node, out);
        }
    }

    fn write_structural_css(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        if store.try_row::<GpuSurface>(node).is_some() {
            out.push_str("object-fit:contain;");
        }
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<GpuSurface>(node) else {
            return;
        };
        let surface_id = row.surface_id().0;
        if surface_id != 0 {
            let _ = write!(out, " data-nv-gpu-surface=\"{surface_id}\"");
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<GpuSurface>(node) else {
            ctx.remove_attr(node, "data-nv-gpu-surface");
            ctx.request_connected_sync(node);
            return;
        };
        let surface_id = row.surface_id().0;
        if surface_id != 0 {
            let mut id_buf = [0u8; 20];
            ctx.set_attr(
                node,
                "data-nv-gpu-surface",
                format_usize_ascii(surface_id as usize, &mut id_buf),
            );
            ctx.request_connected_sync(node);
        } else {
            ctx.remove_attr(node, "data-nv-gpu-surface");
            // Queue connected sync so `sync_connected` clears any stale `<canvas>` pixels.
            ctx.request_connected_sync(node);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        wasm::upload_surface_frame(&self.hub, store, node, el);
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use nativeview_gpu_canvas::{GpuSurface, GpuSurfaceFrameHub};
    use nativeview_resources::external_frame::FramePixelFormat;
    use nativeview_store::{NodeId, NodeStore};
    use wasm_bindgen::{Clamped, JsCast};

    use super::normalize_rgba8_pixels;

    fn clear_canvas(canvas: &web_sys::HtmlCanvasElement) {
        let w = canvas.width();
        let h = canvas.height();
        if w == 0 || h == 0 {
            return;
        }
        if let Ok(Some(raw_ctx)) = canvas.get_context("2d")
            && let Ok(ctx2d) = raw_ctx.dyn_into::<web_sys::CanvasRenderingContext2d>()
        {
            ctx2d.clear_rect(0.0, 0.0, f64::from(w), f64::from(h));
        }
    }

    pub(crate) fn upload_surface_frame(
        hub: &GpuSurfaceFrameHub,
        store: &NodeStore,
        node: NodeId,
        el: &web_sys::Element,
    ) {
        let Ok(canvas) = el.clone().dyn_into::<web_sys::HtmlCanvasElement>() else {
            return;
        };
        let Some(row) = store.try_row::<GpuSurface>(node) else {
            clear_canvas(&canvas);
            return;
        };
        let surface_id = row.surface_id().0;
        if surface_id == 0 {
            clear_canvas(&canvas);
            return;
        }
        let Some(lease) = hub.acquire_latest_surface(surface_id) else {
            clear_canvas(&canvas);
            return;
        };
        let frame = lease.frame();
        let Some(pixel_format) = FramePixelFormat::try_from_u8(frame.pixel_format) else {
            return;
        };
        let Some(mapped) = lease.map_cpu() else {
            return;
        };
        let (Some(pixels), Some(stride_bytes)) = (mapped.plane(0), mapped.plane_stride(0)) else {
            return;
        };
        let Some(rgba) =
            normalize_rgba8_pixels(frame.width, frame.height, stride_bytes, pixel_format, pixels)
        else {
            return;
        };
        // Avoid redundant `<canvas>` backing-store reallocation when dimensions are unchanged.
        if canvas.width() != frame.width {
            canvas.set_width(frame.width);
        }
        if canvas.height() != frame.height {
            canvas.set_height(frame.height);
        }
        let Ok(Some(raw_ctx)) = canvas.get_context("2d") else {
            return;
        };
        let Ok(ctx2d) = raw_ctx.dyn_into::<web_sys::CanvasRenderingContext2d>() else {
            return;
        };
        let Ok(image_data) = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(rgba.as_slice()),
            frame.width,
            frame.height,
        ) else {
            return;
        };
        let _ = ctx2d.put_image_data(&image_data, 0.0, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_gpu_canvas::cpu_rgba_lease;
    use nativeview_store::{ChangeSet, Length};

    #[test]
    fn ssr_renders_canvas_with_contain_css_and_surface_attr() {
        let hub = Arc::new(GpuSurfaceFrameHub::new());
        let lease = cpu_rgba_lease(7, 2, 2, 1, vec![255; 16]).expect("lease");
        assert!(hub.publish_surface(7, lease));

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<GpuSurface>(n).surface_id(nativeview_gpu_canvas::GpuSurfaceId(7)).frame_rev(1);
            tx.edit::<Layout>(n)
                .width(Length::points(160.0))
                .height(Length::points(90.0));
            tx.commit_into(&mut changes);
            n
        };

        let mut web = WebBackend::new();
        web.register_table_system(GpuSurfaceWebSystem::with_hub(Arc::clone(&hub)));
        let ssr = web.render_ssr(&store);
        assert!(ssr.html.contains("<canvas"), "expected <canvas> tag: {}", ssr.html);
        assert!(
            ssr.html.contains("data-nv-gpu-surface=\"7\""),
            "expected surface attr: {}",
            ssr.html
        );
        assert!(
            ssr.style_css.contains("object-fit:contain;"),
            "expected ImageFit::Contain CSS: {}",
            ssr.style_css
        );

        web.commit(&store, &changes).expect("commit");
        assert_eq!(
            web.renderer().plugin_attrs(node),
            &[("data-nv-gpu-surface".to_string(), "7".to_string())]
        );
    }

    #[test]
    fn normalize_rgba8_pixels_handles_rgba_bgra_stride_and_rejects_overflow() {
        // Tight RGBA8
        let rgba = [10, 20, 30, 255, 40, 50, 60, 128];
        let norm = normalize_rgba8_pixels(2, 1, 8, FramePixelFormat::Rgba8, &rgba)
            .expect("valid tight RGBA8");
        assert_eq!(norm, rgba);

        // Strided BGRA8 (2x2 with 12-byte stride: 8 bytes pixels + 4 bytes padding)
        let bgra = [
            30, 20, 10, 255, 60, 50, 40, 200, 99, 99, 99, 99, // row 0 + pad
            90, 80, 70, 180, 120, 110, 100, 255, 88, 88, 88, 88, // row 1 + pad
        ];
        let norm_bgra = normalize_rgba8_pixels(2, 2, 12, FramePixelFormat::Bgra8, &bgra)
            .expect("valid strided BGRA8");
        assert_eq!(
            norm_bgra,
            vec![
                10, 20, 30, 255, 40, 50, 60, 200, 70, 80, 90, 180, 100, 110, 120, 255,
            ]
        );

        // Reject invalid dimensions / short buffer / overflow stride.
        assert!(normalize_rgba8_pixels(0, 2, 8, FramePixelFormat::Rgba8, &rgba).is_none());
        assert!(normalize_rgba8_pixels(2, 1, 4, FramePixelFormat::Rgba8, &rgba).is_none());
        assert!(normalize_rgba8_pixels(2, 2, 8, FramePixelFormat::Rgba8, &rgba).is_none());
        assert!(normalize_rgba8_pixels(u32::MAX, 2, u32::MAX, FramePixelFormat::Rgba8, &[]).is_none());
    }

    #[test]
    fn contain_placement_letterboxes_landscape_frame_in_square_box() {
        let p = compute_surface_contain_placement(100.0, 100.0, 200, 100).expect("valid");
        assert_eq!((p.dst_x, p.dst_y, p.dst_w, p.dst_h), (0.0, 25.0, 100.0, 50.0));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn connected_sync_queues_on_gpu_surface_and_layout_updates() {
        use nativeview_backend_web::table_system::WebStoreRenderer;

        let hub = Arc::new(GpuSurfaceFrameHub::new());
        let mut renderer =
            WebStoreRenderer::new().with_table_system(GpuSurfaceWebSystem::with_hub(hub));
        renderer.set_track_connected_sync(true);

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<GpuSurface>(n).surface_id(nativeview_gpu_canvas::GpuSurfaceId(11)).frame_rev(1);
            tx.commit_into(&mut changes);
            n
        };
        renderer.commit(&store, &changes).expect("initial commit");
        assert_eq!(
            renderer.drain_connected_sync_requests(),
            vec![(GpuSurface::slot(), node)]
        );

        // Layout resize without GpuSurface edits still queues connected sync.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(node).width(Length::points(320.0));
            tx.commit_into(&mut changes);
        }
        renderer.commit(&store, &changes).expect("layout commit");
        assert_eq!(
            renderer.drain_connected_sync_requests(),
            vec![(GpuSurface::slot(), node)]
        );

        // Resetting `surface_id` to 0 removes the attr and still queues connected sync to clear `<canvas>`.
        {
            let mut tx = store.tx();
            tx.edit::<GpuSurface>(node).surface_id(nativeview_gpu_canvas::GpuSurfaceId(0));
            tx.commit_into(&mut changes);
        }
        renderer.commit(&store, &changes).expect("clear commit");
        assert!(renderer.plugin_attrs(node).is_empty());
        assert_eq!(
            renderer.drain_connected_sync_requests(),
            vec![(GpuSurface::slot(), node)]
        );
    }
}
