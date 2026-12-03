//! AccessKit projection and deterministic hashing for sparse [`TableSemantics`].

use std::hash::Hasher;

use accesskit::{Node, SortDirection};
use nve_hash::Xxh64Hasher;
use nve_store::{NodeId, NodeStore};
use nve_tables::tables::{TableSemantics, TableSortDirection};

use crate::node_build::hash_u32;

/// Projects `id`'s [`TableSemantics`] row (if attached) onto `node` and updates `h`.
///
/// `row_index` and `col_index` are stored 1-based (WAI-ARIA convention, `0` = unset) and mapped
/// to AccessKit's 0-based `index - 1`.
pub(crate) fn apply_table_semantics(
    store: &NodeStore,
    id: NodeId,
    node: &mut Node,
    h: &mut Xxh64Hasher,
) {
    let Some(ts) = store.try_row::<TableSemantics>(id) else {
        return;
    };
    let rc = ts.row_count();
    if rc > 0 {
        node.set_row_count(rc as usize);
        h.write(&[42]);
        hash_u32(h, rc);
    }
    let cc = ts.col_count();
    if cc > 0 {
        node.set_column_count(cc as usize);
        h.write(&[43]);
        hash_u32(h, cc);
    }
    let ri = ts.row_index();
    if ri > 0 {
        node.set_row_index((ri - 1) as usize);
        h.write(&[44]);
        hash_u32(h, ri);
    }
    let ci = ts.col_index();
    if ci > 0 {
        node.set_column_index((ci - 1) as usize);
        h.write(&[45]);
        hash_u32(h, ci);
    }
    let rs = ts.row_span();
    if rs > 1 {
        node.set_row_span(usize::from(rs));
        h.write(&[46]);
        hash_u32(h, u32::from(rs));
    }
    let cs = ts.col_span();
    if cs > 1 {
        node.set_column_span(usize::from(cs));
        h.write(&[47]);
        hash_u32(h, u32::from(cs));
    }
    match ts.sort() {
        None | Some(TableSortDirection::None) => {}
        Some(TableSortDirection::Ascending) => {
            node.set_sort_direction(SortDirection::Ascending);
            h.write(&[48, 1]);
        }
        Some(TableSortDirection::Descending) => {
            node.set_sort_direction(SortDirection::Descending);
            h.write(&[48, 2]);
        }
        Some(TableSortDirection::Other) => {
            node.set_sort_direction(SortDirection::Other);
            h.write(&[48, 3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use accesskit::SortDirection;
    use nve_store::{ChangeSet, NodeId, NodeStore};
    use nve_tables::tables::{Accessibility, AriaRole, TableSemantics, TableSortDirection};

    use crate::geometry::A11yGeometryProvider;
    use crate::{AccessKitTreeBridge, StoreEpoch};

    struct EmptyGeo;
    impl A11yGeometryProvider for EmptyGeo {
        fn layout_rect(&self, _id: NodeId) -> Option<nve_engine::LayoutRect> {
            None
        }
    }

    #[test]
    fn table_semantics_projects_zero_based_indices_spans_counts_sort_and_targeted_dirty() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (table, row, th) = {
            let mut tx = store.tx();
            let table = tx.create();
            tx.edit::<Accessibility>(table).role(Some(AriaRole::Table));
            tx.edit::<TableSemantics>(table).row_count(5).col_count(3);

            let row = tx.create();
            tx.edit::<Accessibility>(row).role(Some(AriaRole::Row));
            tx.edit::<TableSemantics>(row).row_index(1);

            let th = tx.create();
            tx.edit::<Accessibility>(th).role(Some(AriaRole::ColumnHeader));
            tx.edit::<TableSemantics>(th)
                .row_index(1)
                .col_index(2)
                .row_span(2)
                .col_span(3)
                .sort(Some(TableSortDirection::Ascending));

            tx.set_children(row, &[th]);
            tx.set_children(table, &[row]);
            tx.set_children(NodeId::ROOT, &[table]);
            tx.commit_into(&mut changes);
            (table, row, th)
        };

        let mut bridge = AccessKitTreeBridge::new();
        let epoch = StoreEpoch::INITIAL;
        let update = bridge.build_full_tree_update(&store, &EmptyGeo, "Tables");

        fn find_node(
            upd: &accesskit::TreeUpdate,
            epoch: StoreEpoch,
            nid: NodeId,
        ) -> &accesskit::Node {
            let ak_id = crate::encode_store_node_id(epoch, nid);
            upd.nodes
                .iter()
                .find(|(id, _)| *id == ak_id)
                .map(|(_, n)| n)
                .expect("expected AccessKit node")
        }

        let ak_table = find_node(&update, epoch, table);
        assert_eq!(ak_table.row_count(), Some(5));
        assert_eq!(ak_table.column_count(), Some(3));

        let ak_row = find_node(&update, epoch, row);
        assert_eq!(ak_row.row_index(), Some(0));

        let ak_th = find_node(&update, epoch, th);
        assert_eq!(ak_th.row_index(), Some(0));
        assert_eq!(ak_th.column_index(), Some(1));
        assert_eq!(ak_th.row_span(), Some(2));
        assert_eq!(ak_th.column_span(), Some(3));
        assert_eq!(ak_th.sort_direction(), Some(SortDirection::Ascending));

        // Mutate ONLY TableSemantics::sort -> targeted O(dirty) update emits Descending.
        {
            let mut tx = store.tx();
            tx.edit::<TableSemantics>(th)
                .sort(Some(TableSortDirection::Descending));
            tx.commit_into(&mut changes);
        }
        let upd2 = bridge
            .sync_changes(&store, &changes, &EmptyGeo, "Tables", false)
            .expect("targeted sort update");
        assert_eq!(upd2.nodes.len(), 1, "expected O(dirty) single-node update");
        assert_eq!(
            find_node(&upd2, epoch, th).sort_direction(),
            Some(SortDirection::Descending)
        );

        // Reset sort to TableSortDirection::None & spans to 1 -> cleared on AccessKit node.
        {
            let mut tx = store.tx();
            tx.edit::<TableSemantics>(th)
                .row_span(1)
                .col_span(0)
                .sort(Some(TableSortDirection::None));
            tx.commit_into(&mut changes);
        }
        let upd3 = bridge
            .sync_changes(&store, &changes, &EmptyGeo, "Tables", false)
            .expect("clear sort/span update");
        let ak_th3 = find_node(&upd3, epoch, th);
        assert_eq!(ak_th3.row_span(), None);
        assert_eq!(ak_th3.column_span(), None);
        assert_eq!(ak_th3.sort_direction(), None);
    }
}
