//! Skia [`CaptureBackend`] implementing [`ViewportSnapshot`] and [`SubtreeCapture`] with
//! logical node exclusion masks, checked pixel budgets, ancestor-clip-aware subtree bounds,
//! folded-inline exclusion safety, and size-bounded WebP / JPEG / PNG encoding.

use nativeview_backend_skia::{ReplayFilter, SkiaBackend, StoreLayoutEngine};
use nativeview_engine::LayoutRect;
use nativeview_image::{
    encode_captured_rgba, CaptureBackend, CaptureError, CaptureOptions, CaptureResult,
    CaptureTarget, ImageRasterError, MAX_DECODED_IMAGE_BYTES,
};
use nativeview_store::{NodeId, NodeStore};

use crate::register_skia_image_encoder;

/// Maximum capture output dimension in physical pixels (`8192`).
const MAX_CAPTURE_DIM_PX: u32 = 8_192;

/// Skia [`CaptureBackend`] borrowing a live [`SkiaBackend`] + [`NodeStore`].
pub struct SkiaCaptureBackend<'a, L: StoreLayoutEngine> {
    backend: &'a SkiaBackend<L>,
    store: &'a NodeStore,
}

impl<'a, L: StoreLayoutEngine> SkiaCaptureBackend<'a, L> {
    /// Creates a Skia capture adapter over `backend` and `store`, registering the native Skia
    /// PNG/JPEG/WebP encoder automatically.
    #[must_use]
    pub fn new(backend: &'a SkiaBackend<L>, store: &'a NodeStore) -> Self {
        register_skia_image_encoder();
        Self { backend, store }
    }
}

impl<L: StoreLayoutEngine> CaptureBackend for SkiaCaptureBackend<'_, L> {
    fn capture(
        &self,
        target: CaptureTarget,
        options: &CaptureOptions,
    ) -> Result<CaptureResult, CaptureError> {
        match target {
            CaptureTarget::Viewport => capture_viewport(self.backend, self.store, options),
            CaptureTarget::Subtree(root) => capture_subtree(self.backend, self.store, root, options),
        }
    }
}

/// Computes proportional integer `(phys_w, phys_h, effective_scale)` staying strictly within
/// both `MAX_CAPTURE_DIM_PX` per axis and `MAX_DECODED_IMAGE_BYTES` (64 MiB) total RGBA budget.
fn fit_capture_pixels(
    logical_w: f32,
    logical_h: f32,
    requested_scale: f32,
) -> Result<(u32, u32, f32), CaptureError> {
    if !logical_w.is_finite() || !logical_h.is_finite() || logical_w <= 0.0 || logical_h <= 0.0 {
        return Err(CaptureError::EmptyBounds);
    }
    let mut scale = requested_scale;
    let max_dim = MAX_CAPTURE_DIM_PX as f32;
    scale = scale.min(max_dim / logical_w).min(max_dim / logical_h);
    let max_pixels = (MAX_DECODED_IMAGE_BYTES / 4) as f64;
    let est_pixels =
        (f64::from(logical_w) * f64::from(scale)) * (f64::from(logical_h) * f64::from(scale));
    if est_pixels > max_pixels && est_pixels > 0.0 {
        scale *= (max_pixels / est_pixels).sqrt() as f32;
    }
    if !scale.is_finite() || scale <= 0.0 {
        return Err(CaptureError::EmptyBounds);
    }
    let mut phys_w = ((logical_w * scale).floor().max(1.0) as u32).min(MAX_CAPTURE_DIM_PX);
    let mut phys_h = ((logical_h * scale).floor().max(1.0) as u32).min(MAX_CAPTURE_DIM_PX);
    while (phys_w as u64) * (phys_h as u64) * 4 > (MAX_DECODED_IMAGE_BYTES as u64) {
        if phys_w >= phys_h && phys_w > 1 {
            phys_w -= 1;
        } else if phys_h > 1 {
            phys_h -= 1;
        } else {
            return Err(CaptureError::Raster(ImageRasterError::InvalidDimensions {
                width: phys_w,
                height: phys_h,
            }));
        }
    }
    let effective_scale = (phys_w as f32 / logical_w).min(phys_h as f32 / logical_h);
    Ok((phys_w, phys_h, effective_scale))
}

#[inline]
fn intersect_layout_rects(a: LayoutRect, b: LayoutRect) -> Option<LayoutRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);
    if x1 > x0 && y1 > y0 {
        Some(LayoutRect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    } else {
        None
    }
}

/// Empty clip sentinel propagated down normal subtrees whose ancestor clip intersection is
/// empty, while still allowing promoted `is_node_top_layer` descendants to reset and escape.
const EMPTY_CLIP_RECT: LayoutRect = LayoutRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 };

/// Computes visual bounds of `root` including visible non-excluded descendants (and promoted
/// top-layer descendants that escape inherited ancestor clips/opacity per compositor
/// `sync/mod.rs:318`), while respecting `display: none`, logical exclusions, authoritative
/// compositor clips (`ClipNode::clips_children`), per-node CSS `EffectNode::effective_hidden`
/// (allowing `Visibility::Visible` children inside `Visibility::Hidden` parents), and inherited
/// `opacity == 0` suppression.
fn subtree_visual_bounds<L: StoreLayoutEngine>(
    backend: &SkiaBackend<L>,
    store: &NodeStore,
    root: NodeId,
    excluded: &[NodeId],
) -> Option<LayoutRect> {
    if excluded.contains(&root)
        || !store.is_connected(root)
        || backend.is_node_display_none_effective(store, root)
    {
        return None;
    }
    // Walk EVERY ancestor above `root`: a logically excluded or `display: none` ancestor removes
    // the whole subtree even across top-layer promotion (also when `root` itself is promoted).
    // Inherited paint clips and opacity-zero suppression are collected only up to the first
    // top-layer boundary. Do NOT propagate `effective_hidden` (descendants may restore
    // `Visibility::Visible`) and do NOT return early on an empty clip or opacity-zero ancestor
    // because promoted top-layer descendants inside `root` reset both.
    let mut ancestor_clip: Option<LayoutRect> = None;
    let mut ancestor_opacity_zero = false;
    let mut collect_paint = !backend.is_node_top_layer(root);
    let mut anc = store.parent(root);
    let mut steps = 0usize;
    while let Some(id) = anc {
        if excluded.contains(&id) || backend.is_node_display_none_effective(store, id) {
            return None;
        }
        if collect_paint {
            let (anc_clips, _anc_hidden, anc_opacity_zero) = backend.node_paint_state(store, id);
            ancestor_opacity_zero |= anc_opacity_zero;
            if anc_clips
                && let Some(ar) = backend.visual_rect_of(store, id)
                && ar.width.is_finite()
                && ar.height.is_finite()
            {
                ancestor_clip = match ancestor_clip {
                    Some(prev) => Some(intersect_layout_rects(prev, ar).unwrap_or(EMPTY_CLIP_RECT)),
                    None => Some(ar),
                };
            }
            collect_paint = !backend.is_node_top_layer(id);
        }
        let next = store.parent(id);
        if next == Some(id) || steps >= 512 {
            break;
        }
        anc = next;
        steps += 1;
    }

    let mut acc: Option<(f32, f32, f32, f32)> = None;
    let mut stack: Vec<(NodeId, Option<LayoutRect>, bool)> =
        vec![(root, ancestor_clip, ancestor_opacity_zero)];
    while let Some((id, clip, opacity_zero)) = stack.pop() {
        if excluded.contains(&id)
            || !store.is_connected(id)
            || backend.is_node_display_none_effective(store, id)
        {
            continue;
        }
        let is_top = backend.is_node_top_layer(id);
        let (node_clips, effective_hidden, node_opacity_zero) = backend.node_paint_state(store, id);
        // Promoted top-layer descendants escape inherited ancestor paint clips and opacity-zero
        // suppression while remaining subject to logical exclusions and `display: none` above.
        let effective_clip = if is_top { None } else { clip };
        let effective_opacity_zero =
            if is_top { node_opacity_zero } else { opacity_zero || node_opacity_zero };

        let mut child_clip = effective_clip;
        if let Some(r) = backend.visual_rect_of(store, id)
            && r.width.is_finite()
            && r.height.is_finite()
        {
            let clipped = match effective_clip {
                Some(c) => intersect_layout_rects(r, c),
                None => (r.width > 0.0 && r.height > 0.0).then_some(r),
            };
            if !effective_hidden && !effective_opacity_zero && let Some(vis_r) = clipped {
                acc = Some(match acc {
                    Some((x0, y0, x1, y1)) => (
                        x0.min(vis_r.x),
                        y0.min(vis_r.y),
                        x1.max(vis_r.x + vis_r.width),
                        y1.max(vis_r.y + vis_r.height),
                    ),
                    None => (vis_r.x, vis_r.y, vis_r.x + vis_r.width, vis_r.y + vis_r.height),
                });
            }
            if node_clips {
                child_clip = Some(clipped.unwrap_or(EMPTY_CLIP_RECT));
            }
        }
        for &child in store.children(id) {
            stack.push((child, child_clip, effective_opacity_zero));
        }
    }
    acc.map(|(min_x, min_y, max_x, max_y)| LayoutRect {
        x: min_x,
        y: min_y,
        width: (max_x - min_x).max(0.0),
        height: (max_y - min_y).max(0.0),
    })
}

/// Captures the full Skia viewport with optional node exclusion masks into size-bounded
/// WebP / JPEG / PNG bytes.
pub fn capture_viewport<L: StoreLayoutEngine>(
    backend: &SkiaBackend<L>,
    store: &NodeStore,
    options: &CaptureOptions,
) -> Result<CaptureResult, CaptureError> {
    register_skia_image_encoder();
    let vp = backend.viewport();
    let requested_scale = resolve_scale(options.scale_factor, vp.scale_factor);
    let (phys_w, phys_h, scale) = fit_capture_pixels(vp.width, vp.height, requested_scale)?;
    let filter = ReplayFilter::with_excluded_in_store(store, &options.exclude_nodes);
    if let Some(para_node) = backend.has_excluded_folded_inline_run(filter) {
        return Err(CaptureError::Unsupported(format!(
            "cannot exclude folded inline text descendant inside paragraph {para_node:?}"
        )));
    }
    let rgba = backend
        .rasterize_filtered_rgba_with_store(
            store,
            filter,
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: vp.width,
                height: vp.height,
            },
            phys_w,
            phys_h,
            scale,
            options.effective_background(),
        )
        .map_err(|e| CaptureError::Raster(ImageRasterError::EncodeFailed(e.to_string())))?;
    encode_captured_rgba(phys_w, phys_h, rgba, options)
}

/// Captures a single connected node subtree (cropped cleanly to its visual bounds + optional
/// padding) with optional descendant exclusion masks into size-bounded WebP / JPEG / PNG bytes.
pub fn capture_subtree<L: StoreLayoutEngine>(
    backend: &SkiaBackend<L>,
    store: &NodeStore,
    root: NodeId,
    options: &CaptureOptions,
) -> Result<CaptureResult, CaptureError> {
    register_skia_image_encoder();
    if !store.is_connected(root) {
        return Err(CaptureError::NodeNotFound(root));
    }
    let Some(mut rect) = subtree_visual_bounds(backend, store, root, &options.exclude_nodes) else {
        return Err(CaptureError::EmptyBounds);
    };
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return Err(CaptureError::EmptyBounds);
    }
    let pad = if options.padding_px.is_finite() {
        options.padding_px.max(0.0)
    } else {
        0.0
    };
    rect.x -= pad;
    rect.y -= pad;
    rect.width += pad * 2.0;
    rect.height += pad * 2.0;

    let requested_scale = resolve_scale(options.scale_factor, backend.viewport().scale_factor);
    let (phys_w, phys_h, scale) = fit_capture_pixels(rect.width, rect.height, requested_scale)?;
    let filter = ReplayFilter::subtree_in_store(store, root, &options.exclude_nodes);
    if let Some(para_node) = backend.has_excluded_folded_inline_run(filter) {
        return Err(CaptureError::Unsupported(format!(
            "cannot exclude folded inline text descendant inside paragraph {para_node:?}"
        )));
    }
    let rgba = backend
        .rasterize_filtered_rgba_with_store(
            store,
            filter,
            rect,
            phys_w,
            phys_h,
            scale,
            options.effective_background(),
        )
        .map_err(|e| CaptureError::Raster(ImageRasterError::EncodeFailed(e.to_string())))?;
    encode_captured_rgba(phys_w, phys_h, rgba, options)
}

#[inline]
fn resolve_scale(override_scale: Option<f32>, viewport_scale: f32) -> f32 {
    let raw = override_scale.unwrap_or(viewport_scale);
    if raw.is_finite() && raw > 0.0 {
        raw.clamp(0.25, 4.0)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests;
