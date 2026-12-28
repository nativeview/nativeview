//! Transform-aware visual-rect and point-containment queries for top-layer [`ResolvedOverlay`]s
//! and their anchor nodes on [`LaidOutScene`].

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::transform::{Transform2D, affine_map_aabb};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::LaidOutScene;
use super::resolved::ResolvedOverlay;

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Returns `true` when viewport-space `(x, y)` lies inside the transform-aware visual box of
    /// open top-layer overlay `ro`.
    pub fn overlay_contains_point(
        &self,
        store: &NodeStore,
        ro: ResolvedOverlay,
        x: f32,
        y: f32,
    ) -> bool {
        self.overlay_contains_point_with_transform(store, ro, x, y, |_, base| base)
    }

    /// Like [`Self::overlay_contains_point`], resolving live animated transforms through
    /// `resolve_transform` (e.g., `SkiaBackend`'s `MotionDriver`).
    pub fn overlay_contains_point_with_transform(
        &self,
        store: &NodeStore,
        ro: ResolvedOverlay,
        x: f32,
        y: f32,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> bool {
        let (px, py) = match resolve_transform(ro.node, self.effective_transform(store, ro.node)) {
            Some(tf) if !tf.is_identity() => {
                let Some(p) = tf.inverse_map_surface_point(
                    x,
                    y,
                    ro.origin_x,
                    ro.origin_y,
                    ro.width,
                    ro.height,
                ) else {
                    return false;
                };
                p
            }
            _ => (x, y),
        };
        ro.box_contains(px, py)
    }

    /// Computes the visual (scroll-shifted, sticky-clamped, `Transform2D`-mapped,
    /// top-layer-adjusted) bounding rectangle of `node_id` in logical viewport coordinates.
    pub fn visual_rect_of(&self, store: &NodeStore, node_id: NodeId) -> Option<LayoutRect> {
        self.visual_rect_of_with_transform(store, node_id, |_, base| base)
    }

    /// Resolves `(box_node, target_rect, transform_origin_rect)` for either a box node or an
    /// inline descendant inside a paragraph, resolving live publish-time / animated layout
    /// rect overrides through `resolve_rect` (0 heap allocations).
    pub(crate) fn resolve_box_and_target_rect_with_rect(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        resolve_rect: &impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
    ) -> Option<(NodeId, LayoutRect, LayoutRect)> {
        if let Some(rect) = resolve_rect(node_id, self.layout.layout_of(node_id)) {
            return Some((node_id, rect, rect));
        }
        if !store.is_inline(node_id) {
            return None;
        }
        let paras = self.paragraphs()?;
        let pid = paras.owner_paragraph(node_id)?;
        let p_rect = resolve_rect(pid, self.layout.layout_of(pid))?;
        let para = paras.paragraph_view(store, pid)?;
        let (cl, ct, cr, _) = self.paragraph_content_insets(store, pid, p_rect.width);
        let cw = (p_rect.width - cl - cr).max(0.0);
        let (rx, ry, rw, rh) =
            self.text_measurer()
                .paragraph_run_bounds(&para, cw, node_id, store)?;
        let inline_rect = LayoutRect {
            x: p_rect.x + cl + rx,
            y: p_rect.y + ct + ry,
            width: rw,
            height: rh,
        };
        Some((pid, inline_rect, p_rect))
    }

    /// Like [`Self::visual_rect_of`], allowing backends with live animated transforms (such as
    /// `SkiaBackend`'s `MotionDriver`) to supply the effective [`Transform2D`] per node.
    pub fn visual_rect_of_with_transform(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> Option<LayoutRect> {
        self.visual_rect_of_with_overrides(store, node_id, resolve_transform, |_, base| base)
    }

    /// Viewport-space top-layer box of `id` promoted at paint time (`OVERRIDE_TOP_LAYER_PROMOTE`),
    /// the one definition shared by runtime publication, the compositor, and hit-testing:
    ///
    /// - `own_rect` (the node's own `OVERRIDE_RECT`, sanitized) is already viewport-space and
    ///   wins as-is: a flying element stays put while the container it left scrolls.
    /// - Otherwise its (`resolve_rect`-overridden) layout box carried by its ancestors' scroll,
    ///   sticky, and enclosing-overlay offsets, without transforms: where it painted before
    ///   promotion.
    pub fn promoted_box(
        &self,
        store: &NodeStore,
        id: NodeId,
        own_rect: Option<LayoutRect>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
    ) -> Option<LayoutRect> {
        if let Some(r) = own_rect.and_then(LayoutRect::sanitized) {
            return Some(r);
        }
        self.visual_rect_of_with_overrides(store, id, |_, _| None, resolve_rect)
    }

    /// Like [`Self::visual_rect_of_with_transform`], also resolving live publish-time / animated
    /// layout rect overrides via `resolve_rect`.
    pub fn visual_rect_of_with_overrides(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
    ) -> Option<LayoutRect> {
        self.visual_rect_with_promotions(store, node_id, resolve_transform, resolve_rect, |_| None)
    }

    /// Computes viewport geometry through the nearest native overlay or promoted root.
    /// The top-layer box replaces all transforms and scroll above that root, while the
    /// root's own transform still applies to it and its descendants.
    pub fn visual_rect_with_promotions(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
        promoted: impl Fn(NodeId) -> Option<LayoutRect>,
    ) -> Option<LayoutRect> {
        let top = |id| self.overlays.get(id).map(|ro| LayoutRect {
            x: ro.origin_x, y: ro.origin_y, width: ro.width, height: ro.height,
        }).or_else(|| promoted(id));
        if let Some(ro) = top(node_id) {
            let (mut x0, mut y0) = (ro.x, ro.y);
            let (mut x1, mut y1) = (x0 + ro.width, y0 + ro.height);
            if let Some(tf) = resolve_transform(node_id, self.effective_transform(store, node_id))
                && !tf.is_identity()
            {
                let m = tf.to_surface_matrix_2d(ro.x, ro.y, ro.width, ro.height);
                (x0, y0, x1, y1) = affine_map_aabb(&m, x0, y0, x1, y1);
            }
            return Some(LayoutRect {
                x: x0,
                y: y0,
                width: (x1 - x0).max(0.0),
                height: (y1 - y0).max(0.0),
            });
        }
        let (box_node, base_rect, tf_origin_rect) =
            self.resolve_box_and_target_rect_with_rect(store, node_id, &resolve_rect)?;
        let (own_sx, own_sy) = self.compute_sticky_delta(store, box_node);
        let mut x0 = base_rect.x + own_sx;
        let mut y0 = base_rect.y + own_sy;
        let mut x1 = x0 + base_rect.width;
        let mut y1 = y0 + base_rect.height;
        if let Some(tf) = resolve_transform(box_node, self.effective_transform(store, box_node))
            && !tf.is_identity()
        {
            let m = tf.to_surface_matrix_2d(
                tf_origin_rect.x + own_sx,
                tf_origin_rect.y + own_sy,
                tf_origin_rect.width,
                tf_origin_rect.height,
            );
            (x0, y0, x1, y1) = affine_map_aabb(&m, x0, y0, x1, y1);
        }
        let mut ancestor = store.parent(box_node);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(pid) = ancestor else {
                break;
            };
            let (sx, sy) = self.compositor_scroll_shift(store, pid);
            x0 -= sx;
            x1 -= sx;
            y0 -= sy;
            y1 -= sy;
            if let Some(ro) = top(pid) {
                if let Some(base) = resolve_rect(pid, self.layout.layout_of(pid)) {
                    let dx = ro.x - base.x;
                    let dy = ro.y - base.y;
                    x0 += dx;
                    x1 += dx;
                    y0 += dy;
                    y1 += dy;
                }
                if let Some(tf) = resolve_transform(pid, self.effective_transform(store, pid))
                    && !tf.is_identity()
                {
                    let m = tf.to_surface_matrix_2d(ro.x, ro.y, ro.width, ro.height);
                    (x0, y0, x1, y1) = affine_map_aabb(&m, x0, y0, x1, y1);
                }
                break;
            }
            let (stx, sty) = self.compute_sticky_delta(store, pid);
            x0 += stx;
            x1 += stx;
            y0 += sty;
            y1 += sty;
            if let Some(tf) = resolve_transform(pid, self.effective_transform(store, pid))
                && !tf.is_identity()
                && let Some(p_rect) = resolve_rect(pid, self.layout.layout_of(pid))
            {
                let m = tf.to_surface_matrix_2d(
                    p_rect.x + stx,
                    p_rect.y + sty,
                    p_rect.width,
                    p_rect.height,
                );
                (x0, y0, x1, y1) = affine_map_aabb(&m, x0, y0, x1, y1);
            }
            ancestor = store.parent(pid).filter(|&p| p != pid);
        }
        Some(LayoutRect {
            x: x0,
            y: y0,
            width: (x1 - x0).max(0.0),
            height: (y1 - y0).max(0.0),
        })
    }

    /// Inverse-maps surface point `(x, y)` into `node_id`'s untransformed local layout space,
    /// returning `(box_rect, local_x, local_y)` with zero heap allocations.
    ///
    /// Exact inverse of [`Self::visual_rect_of`] across ancestor transforms, scroll shifts, sticky
    /// offsets, and top-layer overlay positioning; returns `None` when `node_id` has no layout box
    /// or any transform along its ancestor chain is singular.
    pub fn surface_point_to_local_box(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        x: f32,
        y: f32,
    ) -> Option<(LayoutRect, f32, f32)> {
        self.surface_point_to_local_box_with_transform(store, node_id, x, y, |_, base| base)
    }

    /// Like [`Self::surface_point_to_local_box`], resolving live animated transforms through
    /// `resolve_transform`.
    pub fn surface_point_to_local_box_with_transform(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        x: f32,
        y: f32,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> Option<(LayoutRect, f32, f32)> {
        self.surface_point_to_local_box_with_overrides(
            store,
            node_id,
            x,
            y,
            resolve_transform,
            |_, base| base,
        )
    }

    /// Like [`Self::surface_point_to_local_box_with_transform`], also resolving live publish-time
    /// / animated layout rect overrides via `resolve_rect`.
    pub fn surface_point_to_local_box_with_overrides(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        x: f32,
        y: f32,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
    ) -> Option<(LayoutRect, f32, f32)> {
        if let Some(ro) = self.overlays.get(node_id) {
            let (px, py) =
                match resolve_transform(node_id, self.effective_transform(store, node_id)) {
                    Some(tf) if !tf.is_identity() => tf.inverse_map_surface_point(
                        x,
                        y,
                        ro.origin_x,
                        ro.origin_y,
                        ro.width,
                        ro.height,
                    )?,
                    _ => (x, y),
                };
            let rect = LayoutRect {
                x: ro.origin_x,
                y: ro.origin_y,
                width: ro.width,
                height: ro.height,
            };
            return Some((rect, px, py));
        }

        let base_rect = resolve_rect(node_id, self.layout.layout_of(node_id))?;
        let mut chain = [NodeId::NULL; MAX_TREE_DEPTH];
        let mut depth = 0usize;
        let mut ancestor = store.parent(node_id).filter(|&p| p != node_id);
        while let Some(pid) = ancestor {
            if depth >= MAX_TREE_DEPTH {
                break;
            }
            chain[depth] = pid;
            depth += 1;
            if self.overlays.get(pid).is_some() {
                break;
            }
            ancestor = store.parent(pid).filter(|&p| p != pid);
        }

        let (mut px, mut py) = (x, y);
        for i in (0..depth).rev() {
            let pid = chain[i];
            if let Some(ro) = self.overlays.get(pid) {
                if let Some(tf) = resolve_transform(pid, self.effective_transform(store, pid))
                    && !tf.is_identity()
                {
                    (px, py) = tf.inverse_map_surface_point(
                        px,
                        py,
                        ro.origin_x,
                        ro.origin_y,
                        ro.width,
                        ro.height,
                    )?;
                }
                if let Some(base) = resolve_rect(pid, self.layout.layout_of(pid)) {
                    px -= ro.origin_x - base.x;
                    py -= ro.origin_y - base.y;
                }
            } else {
                let (stx, sty) = self.compute_sticky_delta(store, pid);
                if let Some(tf) = resolve_transform(pid, self.effective_transform(store, pid))
                    && !tf.is_identity()
                    && let Some(p_rect) = resolve_rect(pid, self.layout.layout_of(pid))
                {
                    (px, py) = tf.inverse_map_surface_point(
                        px,
                        py,
                        p_rect.x + stx,
                        p_rect.y + sty,
                        p_rect.width,
                        p_rect.height,
                    )?;
                }
                px -= stx;
                py -= sty;
            }
            let (sx, sy) = self.compositor_scroll_shift(store, pid);
            px += sx;
            py += sy;
        }

        let (own_sx, own_sy) = self.compute_sticky_delta(store, node_id);
        if let Some(tf) = resolve_transform(node_id, self.effective_transform(store, node_id))
            && !tf.is_identity()
        {
            (px, py) = tf.inverse_map_surface_point(
                px,
                py,
                base_rect.x + own_sx,
                base_rect.y + own_sy,
                base_rect.width,
                base_rect.height,
            )?;
        }
        px -= own_sx;
        py -= own_sy;
        Some((base_rect, px, py))
    }
}
