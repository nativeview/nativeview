//! Scroll container string attribute parsing and clearing (`overscroll-behavior*`,
//! `overflow-anchor`) for [`StoreMutationTx`].

use nativeview_store::NodeId;
use nativeview_tables::tables::{Overflow, OverflowAnchor, OverscrollBehavior, Scroll, ScrollAxes, Visual};

use super::StoreMutationTx;

impl StoreMutationTx<'_, '_> {
    /// Ensures `Scroll` is already attached (or attaches it with `axes` derived from scrollable
    /// `Visual::overflow_{x,y}`); returns `false` for plain non-scrolling nodes so scroll-behavior
    /// attributes never silently convert a `view` into a vertical `ScrollView`.
    fn ensure_scrollable_row(&mut self, node: NodeId) -> bool {
        if self.tx.store().has::<Scroll>(node) {
            return true;
        }
        let Some(axes) = self.tx.store().try_row::<Visual>(node).and_then(|v| {
            let sx = matches!(v.overflow_x(), Overflow::Scroll | Overflow::Auto);
            let sy = matches!(v.overflow_y(), Overflow::Scroll | Overflow::Auto);
            match (sx, sy) {
                (true, true) => Some(ScrollAxes::Both),
                (true, false) => Some(ScrollAxes::Horizontal),
                (false, true) => Some(ScrollAxes::Vertical),
                (false, false) => None,
            }
        }) else {
            return false;
        };
        let _ = self.tx.edit::<Scroll>(node).axes(axes);
        true
    }

    pub(super) fn apply_scroll_str_attr(
        &mut self,
        node: NodeId,
        name: &str,
        value: &str,
    ) -> bool {
        match name {
            "overscrollBehavior" | "overscroll-behavior" | "overscroll_behavior" => {
                let mut toks = value.split_ascii_whitespace();
                if let Some(first) = toks.next().and_then(OverscrollBehavior::parse)
                    && self.ensure_scrollable_row(node)
                {
                    let second = toks
                        .next()
                        .and_then(OverscrollBehavior::parse)
                        .unwrap_or(first);
                    self.tx
                        .edit::<Scroll>(node)
                        .overscroll_behavior_x(first)
                        .overscroll_behavior_y(second);
                }
                true
            }
            "overscrollBehaviorX" | "overscroll-behavior-x" | "overscroll_behavior_x" => {
                if let Some(mode) = OverscrollBehavior::parse(value)
                    && self.ensure_scrollable_row(node)
                {
                    self.tx.edit::<Scroll>(node).overscroll_behavior_x(mode);
                }
                true
            }
            "overscrollBehaviorY" | "overscroll-behavior-y" | "overscroll_behavior_y" => {
                if let Some(mode) = OverscrollBehavior::parse(value)
                    && self.ensure_scrollable_row(node)
                {
                    self.tx.edit::<Scroll>(node).overscroll_behavior_y(mode);
                }
                true
            }
            "overflowAnchor" | "overflow-anchor" | "overflow_anchor" => {
                if let Some(mode) = OverflowAnchor::parse(value)
                    && self.ensure_scrollable_row(node)
                {
                    self.tx.edit::<Scroll>(node).overflow_anchor(mode);
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn clear_scroll_attr(&mut self, node: NodeId, name: &str) -> bool {
        match name {
            "overscrollBehavior" | "overscroll-behavior" | "overscroll_behavior" => {
                if self.tx.store().has::<Scroll>(node) {
                    self.tx
                        .edit::<Scroll>(node)
                        .overscroll_behavior_x(OverscrollBehavior::Auto)
                        .overscroll_behavior_y(OverscrollBehavior::Auto);
                }
                true
            }
            "overscrollBehaviorX" | "overscroll-behavior-x" | "overscroll_behavior_x" => {
                if self.tx.store().has::<Scroll>(node) {
                    self.tx
                        .edit::<Scroll>(node)
                        .overscroll_behavior_x(OverscrollBehavior::Auto);
                }
                true
            }
            "overscrollBehaviorY" | "overscroll-behavior-y" | "overscroll_behavior_y" => {
                if self.tx.store().has::<Scroll>(node) {
                    self.tx
                        .edit::<Scroll>(node)
                        .overscroll_behavior_y(OverscrollBehavior::Auto);
                }
                true
            }
            "overflowAnchor" | "overflow-anchor" | "overflow_anchor" => {
                if self.tx.store().has::<Scroll>(node) {
                    self.tx
                        .edit::<Scroll>(node)
                        .overflow_anchor(OverflowAnchor::Auto);
                }
                true
            }
            _ => false,
        }
    }
}
