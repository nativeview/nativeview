//! The room inside a box: its border box less padding and border, for the texts laid out in it.

use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{BorderStyle, BoxBorders, Display, Layout, Visual};

use super::super::cascade_support::ResponsivePatches;
use super::StyleCascade;

impl<R: ResponsivePatches + ?Sized> StyleCascade<'_, R> {
    /// `(left, top, width)` of the content box of text `id` inside its border box: where its
    /// lines start and the room they have. `width` is `NaN` for a text without a box.
    ///
    /// `outer_width_of` gives border-box widths as they were laid out, not as they were snapped
    /// to physical pixels: snapping can take up to a pixel from a box that fits its text exactly.
    pub fn paragraph_content_box(
        &self,
        store: &NodeStore,
        id: NodeId,
        viewport_width: Option<f32>,
        outer_width_of: impl Fn(NodeId) -> Option<f32>,
    ) -> (f32, f32, f32) {
        let Some(outer) = outer_width_of(id) else { return (0.0, 0.0, f32::NAN) };
        let basis = self.containing_block_content_width(store, id, viewport_width.unwrap_or(outer), outer_width_of);
        let (left, top, right, _) = self.paragraph_content_insets(store, id, basis);
        (left, top, outer - left - right)
    }

    /// Resolves the CSS containing-block content-box width for `id` (walking up through inline
    /// wrappers and `display: contents`, subtracting each box ancestor's horizontal padding +
    /// border insets top-down, falling back to `fallback_w` for root). Zero heap allocations.
    #[inline]
    pub fn containing_block_content_width(
        &self,
        store: &NodeStore,
        id: NodeId,
        fallback_w: f32,
        outer_width_of: impl Fn(NodeId) -> Option<f32>,
    ) -> f32 {
        let mut chain = [NodeId::NULL; crate::MAX_TREE_DEPTH];
        let mut len = 0usize;
        let mut cur = store.parent(id);
        while let Some(p) = cur.filter(|&p| store.is_live(p)) {
            if len >= chain.len() { break; }
            if !store.is_inline(p) && self.display(store, p) != Display::Contents {
                chain[len] = p;
                len += 1;
            }
            cur = store.parent(p).filter(|&gp| gp != p);
        }
        let mut cb_w = if fallback_w.is_finite() && fallback_w >= 0.0 { fallback_w } else { 0.0 };
        for &p in chain[..len].iter().rev() {
            let outer_w = outer_width_of(p).filter(|w| w.is_finite() && *w >= 0.0).unwrap_or(cb_w);
            let (pl, _, pr, _) = self.paragraph_content_insets(store, p, cb_w);
            cb_w = (outer_w - pl - pr).max(0.0);
        }
        cb_w
    }

    /// Returns resolved `(left, top, right, bottom)` padding + border insets for paragraph box `id`.
    #[inline]
    pub fn paragraph_content_insets(&self, store: &NodeStore, id: NodeId, box_w: f32) -> (f32, f32, f32, f32) {
        let (mut bw, mut bs, mut pl, mut pt, mut pr, mut pb, mut logical, mut ex_l, mut ex_r) = if store.is_live(id) {
            let (v, l) = (store.row::<Visual>(id), store.row::<Layout>(id));
            (
                v.border_width(), v.border_style(), l.padding_left(), l.padding_top(), l.padding_right(), l.padding_bottom(),
                l.padding_inline_logical(), l.padding_phys_left(), l.padding_phys_right(),
            )
        } else {
            (0.0, BorderStyle::Solid, Length::ZERO, Length::ZERO, Length::ZERO, Length::ZERO, false, 0.0, 0.0)
        };
        self.visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop(Visual::BORDER_WIDTH) { bw = v; }
            if let Some(v) = pv.get_prop(Visual::BORDER_STYLE) { bs = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_LEFT) { pl = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_TOP) { pt = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_RIGHT) { pr = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_BOTTOM) { pb = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_INLINE_LOGICAL) { logical = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_PHYS_LEFT) { ex_l = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_PHYS_RIGHT) { ex_r = v; }
        });
        let is_rtl = self.is_rtl(store, id);
        if logical && is_rtl { core::mem::swap(&mut pl, &mut pr); }
        let bb = self.effective_box_borders(store, id);
        let [bt, br, bbot, bl] = BoxBorders::resolve_layout_widths(bw, bs, bb.as_ref(), is_rtl);
        let (cq_w, cq_h) = self.responsive.committed_cq_basis(id);
        let res = |len: Length| len.resolve_with_container(box_w, cq_w, cq_h).unwrap_or(0.0).max(0.0);
        let add_phys = |len: Length, ex: f32| match (ex.is_finite() && ex > 0.0, len.is_points(), len.is_auto()) {
            (true, true, _) => Length::points(len.value() + ex),
            (true, false, true) => Length::points(ex),
            _ => len,
        };
        (res(add_phys(pl, ex_l)) + bl, res(pt) + bt, res(add_phys(pr, ex_r)) + br, res(pb) + bbot)
    }
}
