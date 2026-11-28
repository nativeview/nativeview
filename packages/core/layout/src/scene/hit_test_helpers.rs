//! Iterative hit-stack, DOM ancestor bubbling, and Step 7 foreground text hit-rect helpers for
//! [`super::hit_test`].

use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore};
use nve_tables::tables::{Layout as NveLayout, TextAlign, TextContent, Typography, Visual};

use crate::{MAX_TREE_DEPTH, ResolvedTextStyle, TextMeasurer, resolve_inherited_text};

use super::stacking::{ClipScrollIdx, ScopeIdx};

const MAX_INLINE_HIT_DEPTH: usize = 64;

#[derive(Clone, Copy)]
pub(super) struct HitFrame {
    pub(super) scope_idx: ScopeIdx,
    pub(super) cursor: u32,
    pub(super) stop_at: u32,
    pub(super) entry_clip: ClipScrollIdx,
    pub(super) entry_offset: (f32, f32),
    pub(super) scope_point: (f32, f32),
    pub(super) own_offset: Option<(f32, f32)>,
    pub(super) depth: u16,
    pub(super) checked_fg: bool,
}

const EMPTY_HIT_FRAME: HitFrame = HitFrame {
    scope_idx: ScopeIdx::NONE,
    cursor: 0,
    stop_at: 0,
    entry_clip: ClipScrollIdx::NONE,
    entry_offset: (0.0, 0.0),
    scope_point: (0.0, 0.0),
    own_offset: None,
    depth: 0,
    checked_fg: false,
};

pub(super) struct HitStack {
    inline: [HitFrame; MAX_INLINE_HIT_DEPTH],
    len: usize,
    overflow: Vec<HitFrame>,
}

impl HitStack {
    #[inline]
    pub(super) fn new() -> Self {
        Self {
            inline: [EMPTY_HIT_FRAME; MAX_INLINE_HIT_DEPTH],
            len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    pub(super) fn push(&mut self, f: HitFrame) {
        if self.len < MAX_INLINE_HIT_DEPTH {
            self.inline[self.len] = f;
        } else {
            self.overflow.push(f);
        }
        self.len += 1;
    }

    #[inline]
    pub(super) fn top_mut(&mut self) -> Option<&mut HitFrame> {
        if self.len == 0 {
            None
        } else if self.len <= MAX_INLINE_HIT_DEPTH {
            Some(&mut self.inline[self.len - 1])
        } else {
            self.overflow.last_mut()
        }
    }

    #[inline]
    pub(super) fn pop(&mut self) -> Option<HitFrame> {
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

/// Walks DOM ancestors from `hit_box` up to `stop_inclusive` (or `NodeId::ROOT` when `None`),
/// returning the first node accepted by `accepts` (`display: contents` wrappers are included!).
#[inline]
pub(super) fn bubble_dom_ancestors(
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

/// Returns `true` when `pt` falls inside the measured Step 7 [`TextContent`] foreground rect of
/// `id` inside its world-space `rect` at `(wx, wy)`. Zero heap allocations.
pub(super) fn point_in_text_foreground(
    store: &NodeStore,
    measurer: &dyn TextMeasurer,
    id: NodeId,
    wx: f32,
    wy: f32,
    rect: LayoutRect,
    pt: (f32, f32),
) -> bool {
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
    let mut align = TextAlign::Left;
    for &anc in chain[..len].iter().rev() {
        resolved = resolve_inherited_text(store, anc, resolved);
        if let Some(ty) = store.try_row::<Typography>(anc)
            && ty.is_text_align_explicit()
        {
            align = ty.text_align();
        }
    }
    let (tw, th) = measurer.measure(text, &resolved.in_store(store), Some(rect.width));
    if !(tw > 0.0 && th > 0.0) {
        return false;
    }
    let cw = tw.min(rect.width);
    let ch = th.min(rect.height);
    let tx = match align {
        TextAlign::Center => wx + (rect.width - cw) * 0.5,
        TextAlign::Right => wx + (rect.width - cw),
        _ => wx,
    };
    pt.0 >= tx && pt.0 <= tx + cw && pt.1 >= wy && pt.1 <= wy + ch
}

/// Returns `(left, top, right, bottom)` content insets (`padding + border_width`) of paragraph
/// box `id` at width `box_w`, shared identically across hit-testing, Skia paint, and a11y bounds.
#[inline]
pub fn paragraph_content_insets(store: &NodeStore, id: NodeId, box_w: f32) -> (f32, f32, f32, f32) {
    let bw = store.try_row::<Visual>(id).map_or(0.0, |v| {
        let w = v.border_width();
        if w.is_finite() && w > 0.0 { w } else { 0.0 }
    });
    let (pl, pt, pr, pb) = store
        .try_row::<NveLayout>(id)
        .map_or((0.0, 0.0, 0.0, 0.0), |l| {
            let res = |len: nve_store::Length| len.resolve(box_w).unwrap_or(0.0).max(0.0);
            (
                res(l.padding_left()),
                res(l.padding_top()),
                res(l.padding_right()),
                res(l.padding_bottom()),
            )
        });
    (pl + bw, pt + bw, pr + bw, pb + bw)
}

#[cfg(test)]
mod tests {
    use nve_abi::InteractionEvent;
    use nve_engine::Viewport;
    use nve_store::{ChangeSet, Length, NodeId, NodeStore};
    use nve_tables::tables::{EventSet, Interaction, Layout, Scroll};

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
        assert!(scene.commit(&store, &changes));

        // Inside the 120x80 scroll viewport hits the interactive child.
        assert_eq!(scene.hit_test(&store, 40.0, 40.0), Some(child));
        // Below the 80px scroll viewport (inside child's 200px overflow) MUST be clipped.
        assert_eq!(scene.hit_test(&store, 40.0, 140.0), None);
        assert_eq!(
            scene.hit_test_scroll_container(&store, 40.0, 40.0),
            Some(scroller)
        );
    }
}
