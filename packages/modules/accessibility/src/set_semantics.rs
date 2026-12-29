//! Sparse cross-platform collection/set ARIA & AccessKit metadata ([`SetSemantics`]) for
//! `aria-posinset` and `aria-setsize` on tree items, list options, and menu items.

use std::hash::Hasher;

use accesskit::Node;
use nativeview_hash::Xxh64Hasher;
use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_tables::tables::list_marker::list_item_position_with;

use crate::geometry::{
    is_node_excluded, is_node_visibility_hidden, A11yGeometryProvider,
};
use crate::node_build::hash_u32;

/// `true` when `id` is hidden from the accessibility tree (dead, `display: none`, `aria-hidden`,
/// `hidden="until-found"`, `inert`, hidden input, or `visibility: hidden`) and therefore excluded
/// from list `posinset`/`setsize` counting.
#[inline]
pub(crate) fn is_a11y_list_item_hidden(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
) -> bool {
    is_node_excluded(store, geo, id) || is_node_visibility_hidden(store, geo, id)
}

/// Ordered list of HTML ARIA attributes governed by [`SetSemantics`].
pub const ALL_SET_SEMANTICS_ATTRS: [&str; 2] = ["aria-posinset", "aria-setsize"];

/// Cross-platform collection set-position ARIA & AccessKit metadata (`nv.set_semantics`).
///
/// Kept separate from `nativeview_tables::tables::Accessibility` so non-collection nodes carry
/// zero set-position fields. `pos_in_set` uses 1-based WAI-ARIA numbering (`0` = unset); AccessKit
/// maps non-zero values to 0-based `pos_in_set - 1`.
#[derive(NvTable)]
#[nv_table(name = "nv.set_semantics", storage = "sparse", flags = "publish")]
pub struct SetSemantics {
    /// 1-based position within the sibling set (`0` = unset; maps to `aria-posinset` / 0-based
    /// AccessKit `position_in_set`).
    #[effect(semantics)]
    pub pos_in_set: u32,
    /// Total sibling count in the set (`0` = unset; maps to `aria-setsize` / AccessKit
    /// `size_of_set`).
    #[effect(semantics)]
    pub set_size: u32,
}

impl SetSemanticsRef<'_> {
    /// Visits every present WAI-ARIA set attribute (`aria-posinset`, `aria-setsize`) in canonical
    /// order with zero heap allocations.
    pub fn visit_aria_attrs(&self, mut emit: impl FnMut(&'static str, &str)) {
        let mut buf = [0u8; 24];
        let pos = self.pos_in_set();
        if pos > 0 {
            emit(
                "aria-posinset",
                nativeview_abi::num::format_u64(&mut buf, u64::from(pos)),
            );
        }
        let size = self.set_size();
        if size > 0 {
            emit(
                "aria-setsize",
                nativeview_abi::num::format_u64(&mut buf, u64::from(size)),
            );
        }
    }
}

/// Projects `id`'s set position onto `node` and updates `h`: its [`SetSemantics`] row when
/// attached, else, for a list item, its position among its list's counted items (what browsers
/// derive for `<li>`, so native screen readers announce "2 of 5" too).
///
/// `pos_in_set` is stored 1-based (WAI-ARIA convention, `0` = unset) and mapped to AccessKit's
/// 0-based `pos_in_set - 1`.
pub(crate) fn apply_set_semantics(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
    node: &mut Node,
    h: &mut Xxh64Hasher,
) {
    let (mut pos, mut size) = store
        .try_row::<SetSemantics>(id)
        .map_or((0, 0), |ss| (ss.pos_in_set(), ss.set_size()));
    if (pos == 0 || size == 0)
        && let Some((ordinal, count)) =
            list_item_position_with(store, id, |n| is_a11y_list_item_hidden(store, geo, n))
    {
        if pos == 0 {
            pos = ordinal.saturating_add(1);
        }
        if size == 0 {
            size = count;
        }
    }
    if pos == 0 && size == 0 {
        return;
    }
    if pos > 0 {
        node.set_position_in_set((pos - 1) as usize);
        h.write(&[49]);
        hash_u32(h, pos);
    }
    if size > 0 {
        node.set_size_of_set(size as usize);
        h.write(&[50]);
        hash_u32(h, size);
    }
}

#[cfg(test)]
mod tests {
    use accesskit::Role;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{Accessibility, AriaRole, AriaTriState, CORE_TABLE_DESCS};

    use super::SetSemantics;
    use crate::geometry::A11yGeometryProvider;
    use crate::AccessKitTreeBridge;

    struct EmptyGeo;
    impl A11yGeometryProvider for EmptyGeo {
        fn layout_rect(&self, _id: NodeId) -> Option<nativeview_engine::LayoutRect> {
            None
        }
    }

    #[test]
    fn set_semantics_projects_tree_item_posinset_setsize_and_targeted_dirty_updates() {
        assert_eq!(Accessibility::DESC.defaults.len(), 15);
        assert!(
            !CORE_TABLE_DESCS.iter().any(|d| d.key == SetSemantics::KEY),
            "SetSemantics must live in nativeview-accessibility, not CORE_TABLE_DESCS"
        );

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (tree, item) = {
            let mut tx = store.tx();
            let tree = tx.create();
            let item = tx.create();
            tx.set_children(NodeId::ROOT, &[tree]);
            tx.set_children(tree, &[item]);
            tx.edit::<Accessibility>(tree)
                .role(Some(AriaRole::Tree))
                .label("Files");
            tx.edit::<Accessibility>(item)
                .role(Some(AriaRole::TreeItem))
                .level(Some(2))
                .expanded(Some(AriaTriState::True))
                .label("src");
            tx.edit::<SetSemantics>(item).pos_in_set(3).set_size(7);
            tx.commit_into(&mut changes);
            (tree, item)
        };

        let mut bridge = AccessKitTreeBridge::new();
        bridge.activate();
        let full = bridge.build_full_tree_update(&store, &EmptyGeo, "App");
        let tree_ak = bridge.encode_store_node_id(tree);
        let item_ak = bridge.encode_store_node_id(item);

        let tree_node = full
            .nodes
            .iter()
            .find(|(id, _)| *id == tree_ak)
            .map(|(_, n)| n)
            .expect("tree node");
        assert_eq!(tree_node.role(), Role::Tree);

        let item_node = full
            .nodes
            .iter()
            .find(|(id, _)| *id == item_ak)
            .map(|(_, n)| n)
            .expect("treeitem node");
        assert_eq!(item_node.role(), Role::TreeItem);
        assert_eq!(item_node.level(), Some(1));
        assert_eq!(item_node.is_expanded(), Some(true));
        // ARIA posinset=3 -> AccessKit 0-based position_in_set=2; setsize=7 -> size_of_set=7.
        assert_eq!(item_node.position_in_set(), Some(2));
        assert_eq!(item_node.size_of_set(), Some(7));

        // O(dirty) targeted update on SetSemantics::pos_in_set emits only the mutated item.
        {
            let mut tx = store.tx();
            tx.edit::<SetSemantics>(item).pos_in_set(4);
            tx.commit_into(&mut changes);
        }
        let delta = bridge
            .sync_changes(&store, &changes, &EmptyGeo, "App", false)
            .expect("targeted SetSemantics update");
        assert_eq!(delta.nodes.len(), 1);
        assert_eq!(delta.nodes[0].0, item_ak);
        assert_eq!(delta.nodes[0].1.position_in_set(), Some(3));
        assert_eq!(delta.nodes[0].1.size_of_set(), Some(7));

        // Clearing fields to 0 removes position_in_set / size_of_set via targeted delta.
        {
            let mut tx = store.tx();
            tx.edit::<SetSemantics>(item).pos_in_set(0).set_size(0);
            tx.commit_into(&mut changes);
        }
        let cleared = bridge
            .sync_changes(&store, &changes, &EmptyGeo, "App", false)
            .expect("clearing SetSemantics update");
        assert_eq!(cleared.nodes.len(), 1);
        assert_eq!(cleared.nodes[0].0, item_ak);
        assert_eq!(cleared.nodes[0].1.position_in_set(), None);
        assert_eq!(cleared.nodes[0].1.size_of_set(), None);

        // Re-populate then detach SetSemantics -> clears AccessKit properties cleanly.
        {
            let mut tx = store.tx();
            tx.edit::<SetSemantics>(item).pos_in_set(2).set_size(5);
            tx.commit_into(&mut changes);
        }
        let repop = bridge
            .sync_changes(&store, &changes, &EmptyGeo, "App", false)
            .expect("repopulate SetSemantics");
        assert_eq!(repop.nodes[0].1.position_in_set(), Some(1));
        assert_eq!(repop.nodes[0].1.size_of_set(), Some(5));

        {
            let mut tx = store.tx();
            tx.detach::<SetSemantics>(item);
            tx.commit_into(&mut changes);
        }
        let detached = bridge
            .sync_changes(&store, &changes, &EmptyGeo, "App", false)
            .expect("detach SetSemantics update");
        assert_eq!(detached.nodes.len(), 1);
        assert_eq!(detached.nodes[0].0, item_ak);
        assert_eq!(detached.nodes[0].1.position_in_set(), None);
        assert_eq!(detached.nodes[0].1.size_of_set(), None);
    }
}
