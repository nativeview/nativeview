//! Scroll container string attribute parsing and clearing (`overscroll-behavior*`,
//! `overflow-anchor`) for [`StoreMutationTx`].

use nve_store::NodeId;
use nve_tables::tables::{OverflowAnchor, OverscrollBehavior, Scroll};

use super::StoreMutationTx;

impl StoreMutationTx<'_, '_> {
    pub(super) fn apply_scroll_str_attr(
        &mut self,
        node: NodeId,
        name: &str,
        value: &str,
    ) -> bool {
        match name {
            "overscrollBehavior" | "overscroll-behavior" | "overscroll_behavior" => {
                let mut toks = value.split_ascii_whitespace();
                if let Some(first) = toks.next().and_then(OverscrollBehavior::parse) {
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
                if let Some(mode) = OverscrollBehavior::parse(value) {
                    self.tx.edit::<Scroll>(node).overscroll_behavior_x(mode);
                }
                true
            }
            "overscrollBehaviorY" | "overscroll-behavior-y" | "overscroll_behavior_y" => {
                if let Some(mode) = OverscrollBehavior::parse(value) {
                    self.tx.edit::<Scroll>(node).overscroll_behavior_y(mode);
                }
                true
            }
            "overflowAnchor" | "overflow-anchor" | "overflow_anchor" => {
                if let Some(mode) = OverflowAnchor::parse(value) {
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
