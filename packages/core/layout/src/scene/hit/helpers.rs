//! Iterative hit-stack, DOM ancestor bubbling, and Step 7 foreground text hit-rect helpers for
//! [`super::hit_test`].

use std::cell::Cell;

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{TextAlign, TextContent, Typography};
use nativeview_tables::transform::Mat4;

use crate::{MAX_TREE_DEPTH, ResolvedTextStyle, TextMeasurer, resolve_inherited_text};

use super::super::stacking::{ClipScrollIdx, ScopeIdx};

const MAX_INLINE_HIT_DEPTH: usize = 64;
const MAX_INLINE_SPATIAL_CANDS: usize = 64;

#[derive(Clone, Copy)]
pub(crate) struct HitFrame {
    pub(crate) scope_idx: ScopeIdx,
    pub(crate) cursor: u32,
    pub(crate) stop_at: u32,
    pub(crate) spatial_start: u32,
    pub(crate) spatial_cursor: u32,
    pub(crate) entry_clip: ClipScrollIdx,
    pub(crate) entry_offset: (f32, f32),
    pub(crate) scope_point: (f32, f32),
    pub(crate) own_offset: Option<(f32, f32)>,
    pub(crate) child_mat: Mat4,
    pub(crate) depth: u16,
    pub(crate) checked_fg: bool,
    pub(crate) use_spatial: bool,
    pub(crate) has_3d: bool,
    pub(crate) own_hidden_backface: bool,
}

const EMPTY_HIT_FRAME: HitFrame = HitFrame {
    scope_idx: ScopeIdx::NONE,
    cursor: 0,
    stop_at: 0,
    spatial_start: 0,
    spatial_cursor: 0,
    entry_clip: ClipScrollIdx::NONE,
    entry_offset: (0.0, 0.0),
    scope_point: (0.0, 0.0),
    own_offset: None,
    child_mat: Mat4::IDENTITY,
    depth: 0,
    checked_fg: false,
    use_spatial: false,
    has_3d: false,
    own_hidden_backface: false,
};

/// Reusable heap scratch for deep (> 64) hit-test stacks, clip chains, spatial-grid candidates,
/// and clipping-descendant walks on [`super::super::LaidOutScene`]. Retains capacities across
/// calls for 0 steady-state heap allocations even on arbitrarily deep trees.
#[derive(Default)]
pub(crate) struct HitScratch {
    pub(crate) hit_overflow: Vec<HitFrame>,
    pub(crate) clip_chain: Vec<ClipScrollIdx>,
    pub(crate) clip_descendants: Vec<NodeId>,
    pub(crate) spatial_candidates: Vec<u32>,
}

/// Panic-safe RAII borrow of [`HitScratch`] out of a `Cell<HitScratch>`.
pub(crate) struct HitScratchGuard<'a> {
    cell: &'a Cell<HitScratch>,
    pub(crate) scratch: HitScratch,
}

impl<'a> HitScratchGuard<'a> {
    #[inline]
    pub(crate) fn take(cell: &'a Cell<HitScratch>) -> Self {
        Self { cell, scratch: cell.take() }
    }
}

impl Drop for HitScratchGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.scratch.hit_overflow.clear();
        self.scratch.clip_chain.clear();
        self.scratch.clip_descendants.clear();
        self.scratch.spatial_candidates.clear();
        self.cell.set(std::mem::take(&mut self.scratch));
    }
}

pub(crate) struct HitStack<'a> {
    inline: [HitFrame; MAX_INLINE_HIT_DEPTH],
    len: usize,
    overflow: &'a mut Vec<HitFrame>,
}

impl<'a> HitStack<'a> {
    #[inline]
    pub(crate) fn new(overflow: &'a mut Vec<HitFrame>) -> Self {
        overflow.clear();
        Self {
            inline: [EMPTY_HIT_FRAME; MAX_INLINE_HIT_DEPTH],
            len: 0,
            overflow,
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, f: HitFrame) {
        if self.len < MAX_INLINE_HIT_DEPTH {
            self.inline[self.len] = f;
        } else {
            self.overflow.push(f);
        }
        self.len += 1;
    }

    #[inline]
    pub(crate) fn top_mut(&mut self) -> Option<&mut HitFrame> {
        if self.len == 0 {
            None
        } else if self.len <= MAX_INLINE_HIT_DEPTH {
            Some(&mut self.inline[self.len - 1])
        } else {
            self.overflow.last_mut()
        }
    }

    #[inline]
    pub(crate) fn pop(&mut self) -> Option<HitFrame> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        if self.len < MAX_INLINE_HIT_DEPTH {
            Some(self.inline[self.len])
        } else {
            self.overflow.pop()
        }
    }
}

/// LIFO stack of candidate `ordered_items` indices for active spatial-grid [`HitFrame`]s.
/// Keeps up to `MAX_INLINE_SPATIAL_CANDS` entries inline on the stack (0 heap allocations even
/// on cold scratch) and spills seamlessly into reusable `HitScratch::spatial_candidates`.
pub(crate) struct SpatialCandStack<'a> {
    inline: [u32; MAX_INLINE_SPATIAL_CANDS],
    len: usize,
    use_overflow: bool,
    overflow: &'a mut Vec<u32>,
}

impl<'a> SpatialCandStack<'a> {
    #[inline]
    pub(crate) fn new(overflow: &'a mut Vec<u32>) -> Self {
        overflow.clear();
        Self {
            inline: [0; MAX_INLINE_SPATIAL_CANDS],
            len: 0,
            use_overflow: false,
            overflow,
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        if self.use_overflow {
            self.overflow.len()
        } else {
            self.len
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, val: u32) {
        if !self.use_overflow {
            if self.len < MAX_INLINE_SPATIAL_CANDS {
                self.inline[self.len] = val;
                self.len += 1;
            } else {
                self.overflow.clear();
                self.overflow.extend_from_slice(&self.inline[..self.len]);
                self.overflow.push(val);
                self.use_overflow = true;
            }
        } else {
            self.overflow.push(val);
        }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[u32] {
        if self.use_overflow {
            self.overflow.as_slice()
        } else {
            &self.inline[..self.len]
        }
    }

    #[inline]
    pub(crate) fn as_mut_slice(&mut self) -> &mut [u32] {
        if self.use_overflow {
            self.overflow.as_mut_slice()
        } else {
            &mut self.inline[..self.len]
        }
    }

    #[inline]
    pub(crate) fn truncate(&mut self, new_len: usize) {
        if self.use_overflow {
            self.overflow.truncate(new_len);
        } else {
            self.len = self.len.min(new_len);
        }
    }
}

/// Walks DOM ancestors from `hit_box` up to `stop_inclusive` (or `NodeId::ROOT` when `None`),
/// returning the first node accepted by `accepts` (`display: contents` wrappers are included!).
#[inline]
pub(crate) fn bubble_dom_ancestors(
    store: &NodeStore,
    hit_box: NodeId,
    stop_inclusive: Option<NodeId>,
    accepts: &impl Fn(NodeId) -> bool,
) -> Option<NodeId> {
    let mut cur = Some(hit_box);
    for _ in 0..=MAX_TREE_DEPTH {
        let id = cur?;
        if accepts(id) {
            return Some(id);
        }
        if stop_inclusive == Some(id) {
            return None;
        }
        cur = store.parent(id).filter(|&p| p != id);
    }
    None
}

#[inline]
fn aligned_text_x(align: TextAlign, is_rtl: bool, origin: f32, avail: f32, text_w: f32) -> f32 {
    match align {
        TextAlign::Center => origin + (avail - text_w) * 0.5,
        TextAlign::Right => origin + (avail - text_w),
        TextAlign::End if !is_rtl => origin + (avail - text_w),
        TextAlign::Start if is_rtl => origin + (avail - text_w),
        _ => origin,
    }
}

/// Returns `true` when `pt` falls inside the measured Step 7 [`TextContent`] foreground rect of
/// `id` inside its world-space `rect` at `(wx, wy)`, resolving typography through the compiled
/// [`crate::ParagraphStore`] or [`crate::StyleCascade`]. Zero heap allocations.
#[allow(clippy::too_many_arguments)]
pub(crate) fn point_in_text_foreground<R: crate::scene::ResponsivePatches + ?Sized>(
    store: &NodeStore,
    measurer: &dyn TextMeasurer,
    paragraphs: Option<&crate::ParagraphStore>,
    cascade: &crate::scene::StyleCascade<'_, R>,
    id: NodeId,
    wx: f32,
    wy: f32,
    rect: LayoutRect,
    pt: (f32, f32),
) -> bool {
    if let Some(para) = paragraphs.and_then(|p| p.paragraph_view(store, id)) {
        if para.text.len == 0 || para.run_count == 0 {
            return false;
        }
        let (cl, ct, cr, cb) = cascade.paragraph_content_insets(store, id, rect.width);
        let content_w = (rect.width - cl - cr).max(0.0);
        let content_h = (rect.height - ct - cb).max(0.0);
        let (tw, th) = measurer.measure_paragraph(&para, Some(content_w));
        if !(tw > 0.0 && th > 0.0) {
            return false;
        }
        let cw = tw.min(content_w);
        let ch = th.min(content_h);
        let align = TextAlign::from_word(u32::from(para.text_align));
        let is_rtl = para.base_direction == nativeview_abi::NV_BASE_DIR_RTL;
        let tx = aligned_text_x(align, is_rtl, wx + cl, content_w, cw);
        let ty = wy + ct;
        return pt.0 >= tx && pt.0 <= tx + cw && pt.1 >= ty && pt.1 <= ty + ch;
    }
    let Some(text) = store
        .try_row::<TextContent>(id)
        .map(|t| t.text())
        .filter(|t| !t.is_empty())
    else {
        return false;
    };
    let mut chain = [NodeId::NULL; 32];
    let mut len = 0usize;
    let mut cur = Some(id);
    while let Some(n) = cur {
        if len >= chain.len() {
            break;
        }
        chain[len] = n;
        len += 1;
        cur = store.parent(n).filter(|&p| p != n);
    }
    let mut resolved = ResolvedTextStyle::default();
    let mut align = TextAlign::Start;
    for &anc in chain[..len].iter().rev() {
        resolved = resolve_inherited_text(store, anc, resolved);
        if let Some(ty) = store.try_row::<Typography>(anc)
            && ty.is_text_align_explicit()
        {
            align = ty.text_align();
        }
        cascade.visit(store, anc, |_, pv| {
            crate::responsive::text::apply_patch_to_resolved_text_style(store, anc, pv, &mut resolved);
            if let Some(a) = pv.get_prop(Typography::TEXT_ALIGN) {
                align = a;
            }
        });
    }
    let (tw, th) = measurer.measure(text, &resolved.in_store(store), Some(rect.width));
    if !(tw > 0.0 && th > 0.0) {
        return false;
    }
    let cw = tw.min(rect.width);
    let ch = th.min(rect.height);
    let tx = aligned_text_x(align, cascade.is_rtl(store, id), wx, rect.width, cw);
    pt.0 >= tx && pt.0 <= tx + cw && pt.1 >= wy && pt.1 <= wy + ch
}

#[cfg(all(test, feature = "taffy"))]
mod tests {
    use nativeview_abi::InteractionEvent;
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
    use nativeview_tables::interaction::{FocusModality, InteractionState};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{
        EventSet, Interaction, Layout, Position, Responsive, Scroll, Visual,
    };

    use crate::{LaidOutScene, TaffyStoreLayout};

    #[test]
    fn scroll_table_clips_hit_tests_without_explicit_visual_overflow() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (scroller, child) = {
            let mut tx = store.tx();
            let scroller = tx.create();
            tx.edit::<Layout>(scroller)
                .width(Length::points(120.0))
                .height(Length::points(80.0));
            // Attach `Scroll` with NO `Visual` row — matches Skia's `should_clip_children`.
            tx.edit::<Scroll>(scroller);

            let child = tx.create();
            tx.edit::<Layout>(child)
                .width(Length::points(120.0))
                .height(Length::points(200.0));
            tx.edit::<Interaction>(child)
                .listeners(EventSet::one(InteractionEvent::Press));

            tx.set_children(scroller, &[child]);
            tx.set_children(NodeId::ROOT, &[scroller]);
            tx.commit_into(&mut changes);
            (scroller, child)
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        });
        assert!(scene.commit_frame(&store, &changes).layout_ran);

        // Inside the 120x80 scroll viewport hits the interactive child.
        assert_eq!(scene.hit_test(&store, 40.0, 40.0), Some(child));
        // Below the 80px scroll viewport (inside child's 200px overflow) MUST be clipped.
        assert_eq!(scene.hit_test(&store, 40.0, 140.0), None);
        assert_eq!(
            scene.hit_test_scroll_container(&store, 40.0, 40.0),
            Some(scroller)
        );
    }

    #[test]
    fn set_focus_in_store_and_pointer_leave_in_store_invalidate_stacking_cache() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (back_box, front_box) = {
            let mut tx = store.tx();
            let back = tx.create();
            let front = tx.create();
            for n in [back, front] {
                tx.edit::<Layout>(n)
                    .position(Position::Absolute)
                    .inset_left(Length::points(0.0))
                    .inset_top(Length::points(0.0))
                    .width(Length::points(100.0))
                    .height(Length::points(100.0));
                tx.edit::<Interaction>(n)
                    .listeners(EventSet::one(InteractionEvent::Press))
                    .focusable(true);
            }
            tx.edit::<Visual>(back).z_index(Some(1));
            tx.edit::<Visual>(front).z_index(Some(2));

            // Focusing or hovering `back` raises its z-index above `front` (z=10 > z=2).
            let mut z_patch = RowPatch::new();
            z_patch.set(Visual::Z_INDEX, Some(10));
            tx.set_resource(
                back,
                Responsive::STYLE_RULES,
                Some(&StyleRules::new(vec![
                    StyleRule::new(RulePredicate::state(InteractionState::FOCUS), z_patch.clone()),
                    StyleRule::new(RulePredicate::state(InteractionState::HOVER), z_patch),
                ])),
            );

            tx.set_children(NodeId::ROOT, &[back, front]);
            tx.commit_into(&mut changes);
            (back, front)
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 200.0,
            height: 200.0,
            scale_factor: 1.0,
        });
        assert!(scene.commit_frame(&store, &changes).layout_ran);

        // Baseline: `front` (z=2) wins over `back` (z=1) and populates `stacking_cache`.
        assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(front_box));

        // Focus `back` via `set_focus_in_store`: `stacking_cache` MUST invalidate so `back` (z=10) wins!
        let _ = scene.set_focus_in_store(&store, Some(back_box), FocusModality::Keyboard);
        assert_eq!(
            scene.hit_test(&store, 50.0, 50.0),
            Some(back_box),
            "set_focus_in_store must invalidate stacking_cache on :focus z-index change"
        );

        // Hover `back` (now on top) then clear focus via `set_focus_in_store(None)` -> `:hover` keeps `back` on top.
        scene.hover_for_test(&store, Some(back_box), false);
        let _ = scene.set_focus_in_store(&store, None, FocusModality::Keyboard);
        assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(back_box));

        // Leave via `pointer_leave_in_store`: `stacking_cache` MUST invalidate so `front` (z=2) wins again!
        scene.hover_for_test(&store, None, false);
        assert_eq!(
            scene.hit_test(&store, 50.0, 50.0),
            Some(front_box),
            "pointer_leave_in_store must invalidate stacking_cache on :hover exit"
        );
    }

    #[test]
    fn pointer_events_none_passes_through_and_explicit_auto_child_opts_back_in() {
        use nativeview_tables::tables::PointerEvents;

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (under_btn, overlay_pill, hud_btn) = {
            let mut tx = store.tx();
            let under_btn = tx.create();
            tx.edit::<Layout>(under_btn)
                .position(Position::Absolute)
                .inset_left(Length::points(0.0))
                .inset_top(Length::points(0.0))
                .width(Length::points(120.0))
                .height(Length::points(120.0));
            tx.edit::<Interaction>(under_btn)
                .listeners(EventSet::one(InteractionEvent::Press));

            // Floating z=500 overlay with `PointerEvents::None`, containing a plain label
            // (inherits None) and an explicit `PointerEvents::Auto` HUD button.
            let overlay = tx.create();
            tx.edit::<Layout>(overlay)
                .position(Position::Absolute)
                .inset_left(Length::points(0.0))
                .inset_top(Length::points(0.0))
                .width(Length::points(120.0))
                .height(Length::points(120.0));
            tx.edit::<Visual>(overlay).z_index(Some(500));
            tx.edit::<Interaction>(overlay)
                .pointer_events(Some(PointerEvents::None));

            let overlay_pill = tx.create();
            tx.edit::<Layout>(overlay_pill)
                .position(Position::Absolute)
                .inset_left(Length::points(10.0))
                .inset_top(Length::points(10.0))
                .width(Length::points(50.0))
                .height(Length::points(30.0));

            let hud_btn = tx.create();
            tx.edit::<Layout>(hud_btn)
                .position(Position::Absolute)
                .inset_left(Length::points(70.0))
                .inset_top(Length::points(70.0))
                .width(Length::points(40.0))
                .height(Length::points(40.0));
            tx.edit::<Interaction>(hud_btn)
                .listeners(EventSet::one(InteractionEvent::Press))
                .pointer_events(Some(PointerEvents::Auto));

            tx.set_children(overlay, &[overlay_pill, hud_btn]);
            tx.set_children(NodeId::ROOT, &[under_btn, overlay]);
            tx.commit_into(&mut changes);
            (under_btn, overlay_pill, hud_btn)
        };
        let _ = overlay_pill;

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 200.0,
            height: 200.0,
            scale_factor: 1.0,
        });
        assert!(scene.commit_frame(&store, &changes).layout_ran);

        // Clicking over the `pointer-events: none` pill passes straight through to `under_btn`.
        assert_eq!(scene.hit_test(&store, 25.0, 20.0), Some(under_btn));
        // Clicking over the explicit `PointerEvents::Auto` child hits `hud_btn`.
        assert_eq!(scene.hit_test(&store, 85.0, 85.0), Some(hud_btn));
    }

    #[test]
    fn hit_test_3d_card_flip_unprojects_perspective_and_culls_hidden_backface() {
        use nativeview_tables::tables::{BackfaceVisibility, Transform, TransformStyle};

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (_stage, flipper, front_btn, back_btn) = {
            let mut tx = store.tx();
            let stage = tx.create();
            tx.edit::<Layout>(stage)
                .position(Position::Absolute)
                .inset_left(Length::points(100.0))
                .inset_top(Length::points(50.0))
                .width(Length::points(200.0))
                .height(Length::points(100.0));
            tx.edit::<Transform>(stage).perspective(800.0);

            let flipper = tx.create();
            tx.edit::<Layout>(flipper)
                .position(Position::Absolute)
                .inset_left(Length::points(0.0))
                .inset_top(Length::points(0.0))
                .width(Length::points(200.0))
                .height(Length::points(100.0));
            tx.edit::<Transform>(flipper)
                .transform_style(TransformStyle::Preserve3d)
                .rotate_y(0.0);

            let front = tx.create();
            tx.edit::<Layout>(front)
                .position(Position::Absolute)
                .inset_left(Length::points(0.0))
                .inset_top(Length::points(0.0))
                .width(Length::points(200.0))
                .height(Length::points(100.0));
            tx.edit::<Transform>(front)
                .backface_visibility(BackfaceVisibility::Hidden);

            let front_btn = tx.create();
            tx.edit::<Layout>(front_btn)
                .position(Position::Absolute)
                .inset_left(Length::points(20.0))
                .inset_top(Length::points(20.0))
                .width(Length::points(160.0))
                .height(Length::points(60.0));
            tx.edit::<Interaction>(front_btn)
                .listeners(EventSet::one(InteractionEvent::Press));

            let back = tx.create();
            tx.edit::<Layout>(back)
                .position(Position::Absolute)
                .inset_left(Length::points(0.0))
                .inset_top(Length::points(0.0))
                .width(Length::points(200.0))
                .height(Length::points(100.0));
            tx.edit::<Transform>(back)
                .rotate_y(180.0)
                .backface_visibility(BackfaceVisibility::Hidden);

            let back_btn = tx.create();
            tx.edit::<Layout>(back_btn)
                .position(Position::Absolute)
                .inset_left(Length::points(20.0))
                .inset_top(Length::points(20.0))
                .width(Length::points(160.0))
                .height(Length::points(60.0));
            tx.edit::<Interaction>(back_btn)
                .listeners(EventSet::one(InteractionEvent::Press));

            tx.set_children(front, &[front_btn]);
            tx.set_children(back, &[back_btn]);
            // Note: `front` is AFTER `back` in DOM order so without backface culling `front` would
            // ALWAYS win and steal clicks from `back`!
            tx.set_children(flipper, &[back, front]);
            tx.set_children(stage, &[flipper]);
            tx.set_children(NodeId::ROOT, &[stage]);
            tx.commit_into(&mut changes);
            (stage, flipper, front_btn, back_btn)
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
        assert!(scene.commit_frame(&store, &changes).layout_ran);

        // At 0 deg: front faces viewer, back is backface-culled -> hits `front_btn`.
        assert_eq!(scene.hit_test(&store, 200.0, 100.0), Some(front_btn));

        // Rotate flipper to 45 deg: front is foreshortened horizontally (~cos(45)*100 = 70px from center).
        {
            let mut tx = store.tx();
            tx.edit::<Transform>(flipper).rotate_y(45.0);
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        assert_eq!(scene.hit_test(&store, 200.0, 100.0), Some(front_btn));
        // Right edge recedes in perspective so x=295 is now outside the projected card!
        assert_eq!(scene.hit_test(&store, 295.0, 100.0), None);

        // Rotate flipper to 90 deg: both faces are edge-on -> neither hits.
        {
            let mut tx = store.tx();
            tx.edit::<Transform>(flipper).rotate_y(90.0);
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        assert_eq!(scene.hit_test(&store, 200.0, 100.0), None);

        // Rotate flipper to 180 deg: front is backface-culled even though it is later in DOM order,
        // and back (180 + 180 = 360 deg) faces viewer -> hits `back_btn`!
        let mut tx = store.tx();
        tx.edit::<Transform>(flipper).rotate_y(180.0);
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        assert_eq!(
            scene.hit_test(&store, 200.0, 100.0),
            Some(back_btn),
            "flipped card's hidden front face must never steal clicks from visible back face"
        );
    }
}
