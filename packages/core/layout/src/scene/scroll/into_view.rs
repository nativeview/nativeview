//! Minimal ancestor scroll-into-view geometry over [`super::LaidOutScene`] (accounting for
//! `virtual_top_spacer`, `Position::Sticky`, and live `Transform2D` overrides).

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_abi::reveal::reveal_delta;
use nativeview_tables::tables::Scroll;
use nativeview_tables::transform::{Transform2D, affine_map_aabb};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::LaidOutScene;

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Computes minimal scroll target `(next_x, next_y)` for each enclosing `Scroll` ancestor of
    /// `box_node` so `target_rect` becomes visible, invoking `apply_scroll(scroll_id, tx, ty)`
    /// (which returns the clamped `(x, y)` actually applied) and `resolve_transform` for live
    /// animated transforms. Stops at an open top-layer root, like wheel scroll chaining. Returns
    /// `true` if any scroll offset moved.
    #[allow(clippy::too_many_arguments)]
    pub fn scroll_into_view_box_with_transform(
        &mut self,
        store: &NodeStore,
        box_node: NodeId,
        box_rect: LayoutRect,
        target_rect: LayoutRect,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        apply_scroll: impl FnMut(&mut Self, NodeId, f32, f32) -> (f32, f32),
        scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        self.scroll_into_view_box_with_overrides(
            store,
            box_node,
            box_rect,
            target_rect,
            resolve_transform,
            |_, base| base,
            apply_scroll,
            scrolled_containers,
        )
    }

    /// Like [`Self::scroll_into_view_box_with_transform`], also resolving live publish-time /
    /// animated layout rect overrides via `resolve_rect`.
    #[allow(clippy::too_many_arguments)]
    pub fn scroll_into_view_box_with_overrides(
        &mut self,
        store: &NodeStore,
        box_node: NodeId,
        box_rect: LayoutRect,
        target_rect: LayoutRect,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
        mut apply_scroll: impl FnMut(&mut Self, NodeId, f32, f32) -> (f32, f32),
        mut scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        if self.overlays.get(box_node).is_some() {
            return false;
        }
        let mut changed = false;
        let (own_stx, own_sty) = self.compute_sticky_delta(store, box_node);
        let mut cur_x0 = target_rect.x + own_stx;
        let mut cur_y0 = target_rect.y + own_sty;
        let mut cur_x1 = cur_x0 + target_rect.width;
        let mut cur_y1 = cur_y0 + target_rect.height;
        if let Some(tf) = resolve_transform(box_node, self.effective_transform(store, box_node))
            && !tf.is_identity()
        {
            let m = tf.to_surface_matrix_2d(
                box_rect.x + own_stx,
                box_rect.y + own_sty,
                box_rect.width,
                box_rect.height,
            );
            (cur_x0, cur_y0, cur_x1, cur_y1) = affine_map_aabb(&m, cur_x0, cur_y0, cur_x1, cur_y1);
        }

        let mut ancestor = store.parent(box_node);
        let mut depth = 0usize;
        while let Some(pid) = ancestor {
            if depth > MAX_TREE_DEPTH {
                break;
            }
            depth += 1;
            if let Some(scroll) = store.try_row::<Scroll>(pid)
                && let Some(view) = resolve_rect(pid, self.layout_of(pid))
            {
                let spacer = scroll
                    .virtual_top_spacer()
                    .filter(|&v| v.is_finite() && v > 0.0)
                    .unwrap_or(0.0);
                let (sx, sy) = self.scroll_offset(pid);
                let (shift_x, shift_y) = self.visual_scroll_shift(store, pid);
                let (vis_x0, vis_x1) = (cur_x0 - shift_x, cur_x1 - shift_x);
                let (vis_y0, vis_y1) = (cur_y0 - shift_y, cur_y1 - shift_y);

                let dx = reveal_delta(vis_x0, vis_x1, view.x, view.x + view.width);
                let dy = reveal_delta(vis_y0, vis_y1, view.y, view.y + view.height);

                if dx.abs() > 1e-3 || dy.abs() > 1e-3 {
                    let target_x = (sx + dx).max(0.0);
                    let target_y = if dy > 1e-3 {
                        if spacer > 0.0 {
                            spacer + shift_y + dy
                        } else {
                            (shift_y + dy).max(0.0)
                        }
                    } else if dy < -1e-3 {
                        (sy + dy).max(0.0)
                    } else {
                        sy
                    };
                    let next = apply_scroll(self, pid, target_x, target_y);
                    if (sx - next.0).abs() > 1e-4 || (sy - next.1).abs() > 1e-4 {
                        changed = true;
                        if let Some(out) = scrolled_containers.as_deref_mut() {
                            out.push(pid);
                        }
                    }
                }
                let (new_shift_x, new_shift_y) = self.visual_scroll_shift(store, pid);
                cur_x0 -= new_shift_x;
                cur_x1 -= new_shift_x;
                cur_y0 -= new_shift_y;
                cur_y1 -= new_shift_y;
            }
            let (stx, sty) = self.compute_sticky_delta(store, pid);
            cur_x0 += stx;
            cur_x1 += stx;
            cur_y0 += sty;
            cur_y1 += sty;
            if let Some(tf) = resolve_transform(pid, self.effective_transform(store, pid))
                && !tf.is_identity()
                && let Some(p_rect) = resolve_rect(pid, self.layout_of(pid))
            {
                let m = tf.to_surface_matrix_2d(
                    p_rect.x + stx,
                    p_rect.y + sty,
                    p_rect.width,
                    p_rect.height,
                );
                (cur_x0, cur_y0, cur_x1, cur_y1) =
                    affine_map_aabb(&m, cur_x0, cur_y0, cur_x1, cur_y1);
            }
            // A top-layer root is placed over the page: scrolling what it is declared in moves the
            // page behind it, never the target.
            if self.overlays.get(pid).is_some() {
                break;
            }
            ancestor = store.parent(pid);
        }
        changed
    }
}
