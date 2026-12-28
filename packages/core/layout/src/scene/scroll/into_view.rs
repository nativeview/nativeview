//! Ancestor scroll-into-view geometry over [`super::LaidOutScene`] (accounting for
//! `scroll_padding_*`, RTL horizontal scrollports, `RevealAlign`, `virtual_top_spacer`,
//! `Position::Sticky`, and live `Transform2D` overrides).

use nativeview_abi::keyboard::{keyboard_reveal_limit, KeyboardInsets};
use nativeview_abi::reveal::{RevealAlign, inset_scroll_padding, reveal_delta_aligned};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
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
        apply_scroll: impl FnMut(&mut Self, NodeId, f32, f32) -> (f32, f32),
        scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        self.scroll_into_view_box_aligned(
            store,
            box_node,
            box_rect,
            target_rect,
            RevealAlign::Nearest,
            RevealAlign::Nearest,
            resolve_transform,
            resolve_rect,
            apply_scroll,
            scrolled_containers,
        )
    }

    /// Like [`Self::scroll_into_view_box_with_overrides`], with explicit `(inline_align, block_align)`
    /// alignment, respecting each ancestor `Scroll` row's `scroll_padding_{top,right,bottom,left}`,
    /// `Scroll::axes`, and RTL horizontal scroll coordinates (`[-max_x, 0.0]`).
    #[allow(clippy::too_many_arguments)]
    pub fn scroll_into_view_box_aligned(
        &mut self,
        store: &NodeStore,
        box_node: NodeId,
        box_rect: LayoutRect,
        target_rect: LayoutRect,
        inline_align: RevealAlign,
        block_align: RevealAlign,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
        apply_scroll: impl FnMut(&mut Self, NodeId, f32, f32) -> (f32, f32),
        scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        self.scroll_into_view_inner(
            store,
            box_node,
            box_rect,
            target_rect,
            inline_align,
            block_align,
            true,
            None,
            resolve_transform,
            resolve_rect,
            apply_scroll,
            scrolled_containers,
        )
    }

    /// Scrolls enclosing vertical `Scroll` ancestors of `focused_node` so its box stays above an
    /// overlaying soft keyboard (`keyboard_reveal_limit(viewport_height, keyboard)`), leaving
    /// horizontal scroll positions untouched. Returns `true` if any scroll offset moved.
    #[allow(clippy::too_many_arguments)]
    pub fn reveal_focused_above_keyboard(
        &mut self,
        store: &NodeStore,
        focused_node: NodeId,
        viewport_height: f32,
        keyboard: KeyboardInsets,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
        apply_scroll: impl FnMut(&mut Self, NodeId, f32, f32) -> (f32, f32),
        scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        if keyboard.os_adjusts_resize() {
            return false;
        }
        let Some(limit_y) = keyboard_reveal_limit(viewport_height, keyboard) else {
            return false;
        };
        let Some(box_rect) = resolve_rect(focused_node, self.layout_of(focused_node)) else {
            return false;
        };
        self.scroll_into_view_inner(
            store,
            focused_node,
            box_rect,
            box_rect,
            RevealAlign::Nearest,
            RevealAlign::Nearest,
            false,
            Some(limit_y),
            resolve_transform,
            resolve_rect,
            apply_scroll,
            scrolled_containers,
        )
    }

    /// Shared O(depth) ancestor reveal walk supporting optional inline suppression and an optional
    /// surface-space bottom viewport limit (mapped top-down through ancestor transforms, sticky
    /// offsets, and outer scroll shifts in a single O(depth) pass).
    #[allow(clippy::too_many_arguments)]
    fn scroll_into_view_inner(
        &mut self,
        store: &NodeStore,
        box_node: NodeId,
        box_rect: LayoutRect,
        target_rect: LayoutRect,
        inline_align: RevealAlign,
        block_align: RevealAlign,
        allow_inline: bool,
        viewport_bottom_limit: Option<f32>,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
        mut apply_scroll: impl FnMut(&mut Self, NodeId, f32, f32) -> (f32, f32),
        mut scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        if self.overlays.get(box_node).is_some() {
            return false;
        }
        let mut ancestors = [NodeId::NULL; MAX_TREE_DEPTH];
        let mut anc_len = 0usize;
        let mut cur_anc = store.parent(box_node);
        while let Some(pid) = cur_anc {
            if anc_len >= MAX_TREE_DEPTH {
                break;
            }
            ancestors[anc_len] = pid;
            anc_len += 1;
            if self.overlays.get(pid).is_some() {
                break;
            }
            cur_anc = store.parent(pid);
        }

        // Single O(depth) top-down pass mapping surface-space `viewport_bottom_limit` into each
        // ancestor's pre-sticky, pre-transform, post-ancestor-scroll viewport space (zero heap alloc).
        let mut per_anc_limit = [f32::NAN; MAX_TREE_DEPTH];
        if let Some(surface_limit_y) = viewport_bottom_limit {
            let mut cur_limit = Some(surface_limit_y);
            for idx in (0..anc_len).rev() {
                let pid = ancestors[idx];
                let (stx, sty) = self.compute_sticky_delta(store, pid);
                if let Some(lim) = cur_limit {
                    let unmapped = if let Some(tf) =
                        resolve_transform(pid, self.effective_transform(store, pid))
                        && !tf.is_identity()
                        && let Some(p_rect) = resolve_rect(pid, self.layout_of(pid))
                    {
                        let m = tf.to_surface_matrix_2d(
                            p_rect.x + stx,
                            p_rect.y + sty,
                            p_rect.width,
                            p_rect.height,
                        );
                        if m[1].abs() <= 1e-4 && m[3] > 1e-4 {
                            Some((lim - m[5]) / m[3] - sty)
                        } else {
                            None
                        }
                    } else {
                        Some(lim - sty)
                    };
                    if let Some(y) = unmapped {
                        per_anc_limit[idx] = y;
                    }
                    let outer_scroll_y = if self.scroll_axes_allow(store, pid).1 {
                        self.visual_scroll_shift(store, pid).1
                    } else {
                        0.0
                    };
                    cur_limit = unmapped.map(|y| y + outer_scroll_y);
                }
            }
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

        for (idx, &pid) in ancestors[..anc_len].iter().enumerate() {
            let (raw_allow_x, allow_y) = self.scroll_axes_allow(store, pid);
            let allow_x = allow_inline && raw_allow_x;
            if (raw_allow_x || allow_y)
                && let Some(view) = resolve_rect(pid, self.layout_of(pid))
            {
                let is_rtl = self.style_cascade().is_rtl(store, pid);
                let spacer = store
                    .try_row::<Scroll>(pid)
                    .and_then(|s| s.virtual_top_spacer())
                    .filter(|&v| v.is_finite() && v > 0.0)
                    .unwrap_or(0.0);
                let [pad_t, pad_r, pad_b, pad_l] = self.style_cascade().scroll_padding(store, pid);
                let (sx, sy) = self.scroll_offset(pid);
                let (shift_x, shift_y) = self.visual_scroll_shift(store, pid);
                let (vis_x0, vis_x1) = (cur_x0 - shift_x, cur_x1 - shift_x);
                let (vis_y0, vis_y1) = (cur_y0 - shift_y, cur_y1 - shift_y);

                let (view_x0, view_x1) =
                    inset_scroll_padding(view.x, view.x + view.width, pad_l, pad_r);
                let (view_y0, raw_view_y1) =
                    inset_scroll_padding(view.y, view.y + view.height, pad_t, pad_b);
                // A scroller wholly below the keyboard limit (or with an unmappable one) still
                // reveals the target inside its own viewport; outer ancestors then lift the
                // scroller itself above the keyboard.
                let lim = per_anc_limit[idx];
                let view_y1 = if lim.is_finite() && lim > view_y0 {
                    raw_view_y1.min(lim)
                } else {
                    raw_view_y1
                };

                let dx = if allow_x {
                    reveal_delta_aligned(vis_x0, vis_x1, view_x0, view_x1, inline_align, is_rtl)
                } else {
                    0.0
                };
                let dy = if allow_y {
                    reveal_delta_aligned(vis_y0, vis_y1, view_y0, view_y1, block_align, false)
                } else {
                    0.0
                };

                if dx.abs() > 1e-3 || dy.abs() > 1e-3 {
                    let target_x = if dx.abs() > 1e-3 {
                        if is_rtl {
                            (sx + dx).min(0.0)
                        } else {
                            (sx + dx).max(0.0)
                        }
                    } else {
                        sx
                    };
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
        }
        changed
    }
}

#[cfg(test)]
mod keyboard_reveal_tests {
    use nativeview_abi::keyboard::{KeyboardInsetFlags, KeyboardInsets, KEYBOARD_REVEAL_MARGIN_PX};
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        FlexDirection, Layout, Position, Scroll, ScrollAxes, register_core_tables,
    };
    use nativeview_tables::transform::Transform2D;

    use crate::{LaidOutScene, TaffyStoreLayout};

    #[test]
    fn reveal_focused_above_keyboard_scrolls_covered_input_and_preserves_horizontal_offset() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (scroller, field) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(800.0))
                .flex_direction(FlexDirection::Column);
            let scroller = tx.create();
            tx.edit::<Layout>(scroller)
                .width(Length::points(400.0))
                .height(Length::points(800.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(scroller).axes(ScrollAxes::Both);
            let content = tx.create();
            tx.edit::<Layout>(content)
                .width(Length::points(800.0))
                .height(Length::points(1400.0))
                .flex_shrink(0.0);
            let field = tx.create();
            tx.edit::<Layout>(field)
                .position(Position::Absolute)
                .inset_left(Length::points(20.0))
                .inset_top(Length::points(600.0))
                .width(Length::points(300.0))
                .height(Length::points(44.0));
            tx.set_children(NodeId::ROOT, &[scroller]);
            tx.set_children(scroller, &[content]);
            tx.set_children(content, &[field]);
            tx.commit_into(&mut changes);
            (scroller, field)
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 400.0, height: 800.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        let _ = scene.set_scroll_offset_clamped(&store, scroller, 50.0, 0.0);

        // Hidden keyboard does nothing.
        let mut scrolled = Vec::new();
        let moved_hidden = scene.reveal_focused_above_keyboard(
            &store,
            field,
            800.0,
            KeyboardInsets::HIDDEN,
            |_, tf| tf,
            |_, r| r,
            |s, id, x, y| {
                let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
                (cx, cy)
            },
            Some(&mut scrolled),
        );
        assert!(!moved_hidden);
        assert!(scrolled.is_empty());

        // Overlaying 300px keyboard: limit = 800 - 300 - 8 = 492; field bottom = 644 -> dy = 152.
        let overlay = KeyboardInsets::new(300.0, 200, KeyboardInsetFlags::VISIBLE);
        let moved = scene.reveal_focused_above_keyboard(
            &store,
            field,
            800.0,
            overlay,
            |_, tf| tf,
            |_, r| r,
            |s, id, x, y| {
                let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
                (cx, cy)
            },
            Some(&mut scrolled),
        );
        assert!(moved);
        assert_eq!(scrolled, vec![scroller]);
        let (sx, sy) = scene.scroll_offset(scroller);
        assert!((sx - 50.0).abs() < 1e-3, "horizontal scroll must stay untouched, got {sx}");
        let expected_y = 644.0 - (800.0 - 300.0 - KEYBOARD_REVEAL_MARGIN_PX);
        assert!((sy - expected_y).abs() < 1e-2, "expected scroll_y={expected_y}, got {sy}");

        // Second pass with same keyboard is a no-op.
        let moved_again = scene.reveal_focused_above_keyboard(
            &store,
            field,
            800.0,
            overlay,
            |_, tf| tf,
            |_, r| r,
            |s, id, x, y| {
                let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
                (cx, cy)
            },
            None,
        );
        assert!(!moved_again);

        // Transformed ancestor (`translateY(40)`) shifts screen limit up by 40px -> scrolls 40px more.
        let _ = scene.set_scroll_offset_clamped(&store, scroller, 50.0, 0.0);
        let shifted = Transform2D::translate(0.0, 40.0);
        let moved_tf = scene.reveal_focused_above_keyboard(
            &store,
            field,
            800.0,
            overlay,
            |nid, tf| if nid == scroller { Some(shifted) } else { tf },
            |_, r| r,
            |s, id, x, y| {
                let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
                (cx, cy)
            },
            None,
        );
        assert!(moved_tf);
        let (_, sy_tf) = scene.scroll_offset(scroller);
        assert!((sy_tf - (expected_y + 40.0)).abs() < 1e-2, "expected {}, got {sy_tf}", expected_y + 40.0);

        // OS-resized surface already fits field within viewport -> no redundant scroll.
        let _ = scene.set_scroll_offset_clamped(&store, scroller, 50.0, 0.0);
        let resized = KeyboardInsets::new(
            300.0,
            200,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        );
        let moved_resized = scene.reveal_focused_above_keyboard(
            &store,
            field,
            800.0,
            resized,
            |_, tf| tf,
            |_, r| r,
            |s, id, x, y| {
                let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
                (cx, cy)
            },
            None,
        );
        assert!(!moved_resized);
    }

    /// An inner scroller lying wholly below the keyboard limit must still reveal the field
    /// inside its own viewport, so the outer scroller's lift leaves the field visible.
    #[test]
    fn reveal_above_keyboard_scrolls_inner_scroller_wholly_below_limit() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let col = |tx: &mut nativeview_store::Transaction<'_>, id: NodeId, h: f32| {
            tx.edit::<Layout>(id)
                .width(Length::points(400.0))
                .height(Length::points(h))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Column);
        };
        let (outer, inner, field) = {
            let mut tx = store.tx();
            col(&mut tx, NodeId::ROOT, 800.0);
            let [outer, outer_content, spacer, inner, inner_content, inner_spacer, field] =
                std::array::from_fn(|_| tx.create());
            for (id, h) in [(outer, 800.0), (outer_content, 1600.0), (spacer, 600.0), (inner, 150.0)] {
                col(&mut tx, id, h);
            }
            for (id, h) in [(inner_content, 600.0), (inner_spacer, 400.0), (field, 44.0)] {
                col(&mut tx, id, h);
            }
            tx.edit::<Scroll>(outer).axes(ScrollAxes::Vertical);
            tx.edit::<Scroll>(inner).axes(ScrollAxes::Vertical);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.set_children(outer, &[outer_content]);
            tx.set_children(outer_content, &[spacer, inner]);
            tx.set_children(inner, &[inner_content]);
            tx.set_children(inner_content, &[inner_spacer, field]);
            tx.commit_into(&mut changes);
            (outer, inner, field)
        };
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 400.0, height: 800.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);

        let mut scrolled = Vec::new();
        let moved = scene.reveal_focused_above_keyboard(
            &store,
            field,
            800.0,
            KeyboardInsets::new(300.0, 200, KeyboardInsetFlags::VISIBLE),
            |_, tf| tf,
            |_, r| r,
            |s, id, x, y| {
                let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
                (cx, cy)
            },
            Some(&mut scrolled),
        );
        assert!(moved);
        assert_eq!(scrolled, vec![inner, outer]);
        // Inner viewport 600..750 holds the field at 1000..1044 -> inner scrolls 294.
        let (_, inner_y) = scene.scroll_offset(inner);
        assert!((inner_y - 294.0).abs() < 1e-2, "inner scroll_y={inner_y}");
        // The field now ends at 750; the outer lifts it to the keyboard limit.
        let limit = 800.0 - 300.0 - KEYBOARD_REVEAL_MARGIN_PX;
        let (_, outer_y) = scene.scroll_offset(outer);
        assert!((outer_y - (750.0 - limit)).abs() < 1e-2, "outer scroll_y={outer_y}");
    }
}
