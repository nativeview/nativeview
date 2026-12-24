//! Platform-agnostic interaction visual-effect filtering shared by retained scene backends.

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::Interaction;

/// Summary bits indicating a state rule can alter painted/layout/interaction output (excluding
/// pure `AFFECTS_MOTION`-only rules, which are reconciled by `MotionDriver` without needing a
/// Skia paint-node rebuild on pointer enter/leave).
const VISUAL_INTERACTION_EFFECT_MASK: RuleSummaryMask = RuleSummaryMask::from_bits_truncate(
    RuleSummaryMask::AFFECTS_VISUAL.bits()
        | RuleSummaryMask::AFFECTS_LAYOUT.bits()
        | RuleSummaryMask::AFFECTS_BOX.bits()
        | RuleSummaryMask::AFFECTS_TRANSFORM.bits()
        | RuleSummaryMask::AFFECTS_TYPOGRAPHY.bits()
        | RuleSummaryMask::AFFECTS_DIRECTION.bits()
        | RuleSummaryMask::HAS_STATE_SCROLL.bits()
        | RuleSummaryMask::HAS_STATE_STACKING.bits()
        | RuleSummaryMask::HAS_STATE_FACTS.bits(),
);

/// Returns `true` when an interaction state change (`:hover`/`:active`/`:focus`/`:disabled`) on
/// `id` can actually alter painted output (either `id` is an inline node lifted to a paragraph,
/// a dirty paragraph root, carries `StateRules`, or can draw a focus ring / text caret).
///
/// Filtering out plain ancestor containers (e.g. `NodeId::ROOT` or wrapper `view {}` nodes with no
/// `StateRules`) keeps inline `:hover` toggles strictly on the O(1) zero-allocation
/// `try_update_paragraphs_in_place` fast path.
#[inline]
pub fn has_visual_interaction_effect(
    store: &NodeStore,
    id: NodeId,
    dirty_paint_paras: &[NodeId],
) -> bool {
    if !store.is_live(id) {
        return false;
    }
    if dirty_paint_paras.contains(&id) {
        return true;
    }
    if store.is_inline(id) {
        return !dirty_paint_paras.is_empty();
    }
    style_rules_of(store, id).is_some_and(|r| {
        let m = r.summary_mask();
        m.has_any_state_dep() && m.intersects(VISUAL_INTERACTION_EFFECT_MASK)
    }) || store.try_row::<Interaction>(id).is_some_and(|i| {
        i.focusable() || i.captures_text_keys() || i.tab_index().is_some()
    })
}

/// Stack-first inline-32 buffer of nodes whose paint can change under interaction pseudo-state
/// transitions (0 heap allocations for `<= 32` dirty nodes; spills to `Vec` only above 32).
pub enum VisualInteractionDirty {
    /// Stack-allocated inline buffer holding up to 32 dirty node IDs.
    Inline {
        /// Fixed backing array (only `..len` entries are initialized).
        buf: [NodeId; 32],
        /// Number of valid entries in [`Self::Inline::buf`].
        len: usize,
    },
    /// Heap-allocated fallback used when more than 32 nodes are dirty in one transition.
    Heap(Vec<NodeId>),
}

impl VisualInteractionDirty {
    /// Returns the slice of visually affected dirty node IDs.
    #[inline]
    pub fn as_slice(&self) -> &[NodeId] {
        match self {
            Self::Inline { buf, len } => &buf[..*len],
            Self::Heap(v) => v.as_slice(),
        }
    }

    /// Returns `true` when zero nodes require visual repaint for this interaction change.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }
}

/// Filters `dirty` to nodes that can visually change under interaction pseudo-state transitions
/// with zero heap allocations for `<= 32` dirty nodes.
#[inline]
pub fn filter_visual_interaction_dirty(
    store: &NodeStore,
    dirty: &[NodeId],
    dirty_paint_paras: &[NodeId],
) -> VisualInteractionDirty {
    if dirty.len() <= 32 {
        let mut buf = [NodeId::ROOT; 32];
        let mut len = 0usize;
        for &id in dirty {
            if has_visual_interaction_effect(store, id, dirty_paint_paras) {
                buf[len] = id;
                len += 1;
            }
        }
        VisualInteractionDirty::Inline { buf, len }
    } else {
        let paint_nodes: Vec<NodeId> = dirty
            .iter()
            .copied()
            .filter(|&id| has_visual_interaction_effect(store, id, dirty_paint_paras))
            .collect();
        VisualInteractionDirty::Heap(paint_nodes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;

    #[test]
    fn plain_container_has_no_visual_interaction_effect_while_focusable_does() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (plain, focusable) = {
            let mut tx = store.tx();
            let plain = tx.create();
            let focusable = tx.create();
            tx.edit::<Interaction>(focusable).focusable(true);
            tx.set_children(NodeId::ROOT, &[plain, focusable]);
            tx.commit_into(&mut changes);
            (plain, focusable)
        };
        assert!(!has_visual_interaction_effect(&store, plain, &[]));
        assert!(has_visual_interaction_effect(&store, focusable, &[]));
        assert!(has_visual_interaction_effect(&store, plain, &[plain]));

        assert!(filter_visual_interaction_dirty(&store, &[], &[]).is_empty());
        let inline = filter_visual_interaction_dirty(&store, &[plain, focusable], &[]);
        assert_eq!(inline.as_slice(), &[focusable]);
        let many = vec![focusable; 40];
        let heap = filter_visual_interaction_dirty(&store, &many, &[]);
        assert_eq!(heap.as_slice().len(), 40);
    }

    #[test]
    fn motion_only_hover_rule_has_no_visual_interaction_effect() {
        use nativeview_abi::Key64;
        use nativeview_store::{RowPatch, RowPatchView};
        use nativeview_tables::interaction::InteractionState;
        use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
        use nativeview_tables::tables::{Responsive, Visual};

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (motion_only, visual_hover) = {
            let mut tx = store.tx();
            let motion_only = tx.create();
            let visual_hover = tx.create();
            tx.set_children(NodeId::ROOT, &[motion_only, visual_hover]);

            // Pure `nv.motion` patch under `:hover` (e.g. `hover:transition-all`).
            let k = Key64::of("nv.motion").0;
            let raw = [1u32, k as u32, (k >> 32) as u32, 1, 0, u32::MAX, 1];
            let view = RowPatchView::from_words(&raw).expect("valid motion RowPatchView");
            let mut m_patch = RowPatch::new();
            m_patch.merge_view(view);
            let m_rules = StyleRules::new([StyleRule {
                predicate: RulePredicate::default().with_self_state(InteractionState::HOVER),
                patch: m_patch,
            }]);
            tx.edit::<Responsive>(motion_only).style_rules(Some(&m_rules));

            // Visual `:hover` patch (e.g. `hover:opacity-50`).
            let mut v_patch = RowPatch::new();
            v_patch.set(Visual::OPACITY, 0.5);
            let v_rules = StyleRules::new([StyleRule {
                predicate: RulePredicate::default().with_self_state(InteractionState::HOVER),
                patch: v_patch,
            }]);
            tx.edit::<Responsive>(visual_hover).style_rules(Some(&v_rules));

            tx.commit_into(&mut changes);
            (motion_only, visual_hover)
        };

        assert!(
            !has_visual_interaction_effect(&store, motion_only, &[]),
            "motion-only hover rule must not trigger unnecessary paint-node rebuilds"
        );
        assert!(
            has_visual_interaction_effect(&store, visual_hover, &[]),
            "visual hover rule must trigger paint-node rebuilds"
        );
    }
}
