//! `Scroll` table content bounds, O(1) clamped offset updates, `scroll_into_view`, and
//! virtualized scroll reconciliation for [`crate::SkiaBackend`], backed directly by
//! [`nativeview_layout::LaidOutScene`].

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::NodeStore;

use nativeview_compositor::is_subtree_display_none_effective;
use crate::{SkiaBackend, MAX_HIT_TEST_DEPTH};

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns the current clamped `(scroll_x, scroll_y)` offset of `node_id`.
    #[inline]
    pub fn scroll_offset(&self, node_id: NodeId) -> (f32, f32) {
        self.layout_tree.scene().scroll_offset(node_id)
    }

    /// Returns the scrollable `(content_width, content_height)` of `node_id`, if it is a scroll container.
    pub fn scroll_content_size(&self, store: &NodeStore, node_id: NodeId) -> Option<(f32, f32)> {
        if let Some((_, _, cw, ch)) = self.scene.cached_scroll_bounds(node_id) {
            return Some((cw, ch));
        }
        self.layout_tree.scene().scroll_content_size(store, node_id)
    }

    /// Sets the scroll offset of `node_id`, clamping against `[0..=content - viewport]` in O(1)
    /// when `CompositorScene` has cached scroll bounds, and mutating the retained scroll property
    /// node in O(1) (0 allocs) without re-emitting paint ops.
    pub fn set_scroll_offset(
        &mut self,
        store: &NodeStore,
        node_id: NodeId,
        x: f32,
        y: f32,
    ) -> (f32, f32) {
        let (clamped_x, clamped_y, changed) =
            if let Some((vw, vh, cw, ch)) = self.scene.cached_scroll_bounds(node_id) {
                self.layout_tree.scene_mut().set_scroll_offset_clamped_with_bounds(
                    store, node_id, x, y, vw, vh, cw, ch,
                )
            } else {
                self.layout_tree
                    .scene_mut()
                    .set_scroll_offset_clamped(store, node_id, x, y)
            };
        if changed {
            self.reconcile_overlays_if_open(store);
            self.update_scene_scroll(store, node_id, clamped_x, clamped_y);
        }
        (clamped_x, clamped_y)
    }

    /// Applies a relative `(dx, dy)` scroll delta to `node_id` and returns the new clamped offset.
    pub fn apply_scroll_delta(
        &mut self,
        store: &NodeStore,
        node_id: NodeId,
        dx: f32,
        dy: f32,
    ) -> (f32, f32) {
        let (cur_x, cur_y) = self.scroll_offset(node_id);
        let nx = cur_x + if dx.is_finite() { dx } else { 0.0 };
        let ny = cur_y + if dy.is_finite() { dy } else { 0.0 };
        self.set_scroll_offset(store, node_id, nx, ny)
    }

    /// Scrolls every ancestor `Scroll` container minimally so `node_id` becomes visible within its
    /// viewport (accounting for `virtual_top_spacer`, `Position::Sticky`, and `Transform` deltas,
    /// and rejecting `display: none` subtrees). Returns `true` if any scroll offset changed.
    pub fn scroll_into_view(&mut self, store: &NodeStore, node_id: NodeId) -> bool {
        self.scroll_into_view_collecting(store, node_id, None)
    }

    /// Like [`Self::scroll_into_view`], optionally pushing every scrolled ancestor container
    /// [`NodeId`] into `scrolled_containers` so hosts can emit `ScrollEvent::Scroll` and update
    /// AccessKit in O(1).
    pub fn scroll_into_view_collecting(
        &mut self,
        store: &NodeStore,
        node_id: NodeId,
        scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        if !store.is_live(node_id)
            || is_subtree_display_none_effective(store, self.layout_tree.scene(), node_id)
        {
            return false;
        }
        let (box_node, box_rect, target_rect) = if store.is_inline(node_id) {
            let owner = self.owner_paragraph(node_id).or_else(|| {
                let mut cur = store.parent(node_id);
                for _ in 0..MAX_HIT_TEST_DEPTH {
                    let nid = cur?;
                    if !store.is_inline(nid) {
                        return Some(nid);
                    }
                    cur = store.parent(nid);
                }
                None
            });
            let Some(owner_id) = owner else {
                return false;
            };
            let Some(para_rect) = self.layout_tree.layout_of(owner_id) else {
                return false;
            };
            let (cl, ct, cr, _) = self
                .layout_tree
                .scene()
                .paragraph_content_insets(store, owner_id, para_rect.width);
            let content_w = (para_rect.width - cl - cr).max(0.0);
            let rect = self
                .layout_tree
                .scene()
                .paragraphs()
                .and_then(|p| p.paragraph_view(store, owner_id))
                .and_then(|view| {
                    self.text_engine
                        .inline_node_bounds(&view, content_w, node_id, store)
                })
                .map_or(para_rect, |local| LayoutRect {
                    x: para_rect.x + cl + local.x,
                    y: para_rect.y + ct + local.y,
                    width: local.width,
                    height: local.height,
                });
            (owner_id, para_rect, rect)
        } else {
            let Some(rect) = self.layout_tree.layout_of(node_id) else {
                return false;
            };
            (node_id, rect, rect)
        };
        let mut moved_buf = [(NodeId::NULL, 0.0f32, 0.0f32); 16];
        let mut moved_len = 0usize;
        let mut moved_overflow = Vec::new();
        let frame_hooks = &self.frame_hooks;
        let changed = self.layout_tree.scene_mut().scroll_into_view_box_with_transform(
            store,
            box_node,
            box_rect,
            target_rect,
            |nid, base| frame_hooks.resolve_transform(nid, base),
            |scene, pid, tx, ty| {
                let (cx, cy, ch) = scene.set_scroll_offset_clamped(store, pid, tx, ty);
                if ch {
                    if moved_len < moved_buf.len() {
                        moved_buf[moved_len] = (pid, cx, cy);
                        moved_len += 1;
                    } else {
                        moved_overflow.push((pid, cx, cy));
                    }
                }
                (cx, cy)
            },
            scrolled_containers,
        );
        if changed {
            self.reconcile_overlays_if_open(store);
            for &(pid, cx, cy) in moved_buf[..moved_len].iter().chain(&moved_overflow) {
                self.update_scene_scroll(store, pid, cx, cy);
            }
        }
        changed
    }

    /// Scrolls enclosing vertical `Scroll` ancestors of `node_id` so it stays above an overlaying
    /// soft keyboard, keeping retained compositor scroll offsets, transforms, and overlays in sync.
    pub fn reveal_focused_above_keyboard(
        &mut self,
        store: &NodeStore,
        node_id: NodeId,
        viewport_height: f32,
        keyboard: nativeview_abi::KeyboardInsets,
        scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let mut moved_buf = [(NodeId::NULL, 0.0f32, 0.0f32); 16];
        let mut moved_len = 0usize;
        let mut moved_overflow = Vec::new();
        let frame_hooks = &self.frame_hooks;
        let changed = self.layout_tree.scene_mut().reveal_focused_above_keyboard(
            store,
            node_id,
            viewport_height,
            keyboard,
            |nid, base| frame_hooks.resolve_transform(nid, base),
            |_, r| r,
            |scene, pid, tx, ty| {
                let (cx, cy, ch) = scene.set_scroll_offset_clamped(store, pid, tx, ty);
                if ch {
                    if moved_len < moved_buf.len() {
                        moved_buf[moved_len] = (pid, cx, cy);
                        moved_len += 1;
                    } else {
                        moved_overflow.push((pid, cx, cy));
                    }
                }
                (cx, cy)
            },
            scrolled_containers,
        );
        if changed {
            self.reconcile_overlays_if_open(store);
            for &(pid, cx, cy) in moved_buf[..moved_len].iter().chain(&moved_overflow) {
                self.update_scene_scroll(store, pid, cx, cy);
            }
        }
        changed
    }

    /// Returns the cumulative visual scroll shift applied to `id` (including overscroll).
    #[inline]
    pub fn visual_scroll_shift(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        self.layout_tree.scene().visual_scroll_shift(store, id)
    }

    /// Returns the compositor-space scroll shift applied to `id`.
    #[inline]
    pub fn compositor_scroll_shift(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        self.layout_tree.scene().compositor_scroll_shift(store, id)
    }

}
