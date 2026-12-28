//! Sparse cross-platform table/grid ARIA & AccessKit metadata ([`TableSemantics`]),
//! deterministic hashing, and AccessKit projection.

use std::hash::Hasher;

use accesskit::{Node, SortDirection};
use nativeview_hash::Xxh64Hasher;
use nativeview_store::{NodeId, NodeStore, NvTable, WordEnum};

use crate::node_build::hash_u32;

/// WAI-ARIA `aria-sort` / AccessKit `SortDirection`; wrap in `Option<AriaSortDirection>` for unset.
///
/// Named `AriaSortDirection` (not `Table*`) so generated `NV_ARIA_SORT_DIRECTION_*` constants
/// stay outside the `NV_TABLE_*` key namespace if codegen is ever enabled for
/// `nativeview-accessibility`; aliased as [`TableSortDirection`] in Rust.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaSortDirection {
    /// No active sort applied (`aria-sort="none"`).
    None = 0,
    /// Items are sorted in ascending order (`aria-sort="ascending"`).
    Ascending = 1,
    /// Items are sorted in descending order (`aria-sort="descending"`).
    Descending = 2,
    /// Items are sorted using a custom algorithm (`aria-sort="other"`).
    Other = 3,
}

/// Rust alias for [`AriaSortDirection`].
pub type TableSortDirection = AriaSortDirection;

impl AriaSortDirection {
    /// Canonical WAI-ARIA `aria-sort` attribute token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Ascending => "ascending",
            Self::Descending => "descending",
            Self::Other => "other",
        }
    }
}

/// Ordered list of HTML ARIA attributes governed by [`TableSemantics`].
pub const ALL_TABLE_SEMANTICS_ATTRS: [&str; 7] = [
    "aria-rowcount",
    "aria-colcount",
    "aria-rowindex",
    "aria-colindex",
    "aria-rowspan",
    "aria-colspan",
    "aria-sort",
];

nativeview_store::word_newtype! {
    /// 1-based WAI-ARIA table row or column index (`0` = unset).
    pub struct AriaTableIndex(pub u32);
}

impl AriaTableIndex {
    /// Unset table coordinate (`0`).
    pub const UNSET: Self = Self(0);

    /// Returns the raw 1-based coordinate (`0` = unset).
    #[inline(always)]
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw 1-based coordinate (`0` = unset).
    #[inline(always)]
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Encodes the coordinate into its wire `u32` word representation.
    #[inline(always)]
    #[must_use]
    pub const fn to_word(self) -> u32 {
        self.0
    }
}

/// Cross-platform table/grid ARIA & AccessKit semantics (`nv.table_semantics`).
///
/// Kept separate from `nativeview_tables::tables::Accessibility` so non-table nodes carry zero table
/// coordinates or span fields. `row_index` and `col_index` use 1-based WAI-ARIA numbering
/// (`0` = unset); AccessKit maps non-zero values to 0-based `index - 1`.
#[derive(NvTable)]
#[nv_table(name = "nv.table_semantics", storage = "sparse", flags = "publish")]
pub struct TableSemantics {
    /// Total row count (`0` = unset; maps to `aria-rowcount` / AccessKit `row_count`).
    #[effect(semantics)]
    pub row_count: u32,
    /// Total column count (`0` = unset; maps to `aria-colcount` / AccessKit `column_count`).
    #[effect(semantics)]
    pub col_count: u32,
    /// 1-based row index (`0` = unset; maps to `aria-rowindex` / 0-based AccessKit `row_index`).
    #[effect(semantics)]
    pub row_index: AriaTableIndex,
    /// 1-based column index (`0` = unset; maps to `aria-colindex` / 0-based AccessKit `column_index`).
    #[effect(semantics)]
    pub col_index: AriaTableIndex,
    /// Row span (`0` or `1` = unset; maps to `aria-rowspan` / AccessKit `row_span`).
    #[effect(semantics)]
    pub row_span: u16,
    /// Column span (`0` or `1` = unset; maps to `aria-colspan` / AccessKit `column_span`).
    #[effect(semantics)]
    pub col_span: u16,
    /// Sort direction (`None` = unset; maps to `aria-sort` / AccessKit `sort_direction`).
    #[effect(semantics)]
    pub sort: Option<AriaSortDirection>,
}

impl TableSemanticsRef<'_> {
    /// Visits every present WAI-ARIA table attribute (`aria-rowcount`, `aria-colcount`,
    /// `aria-rowindex`, `aria-colindex`, `aria-rowspan`, `aria-colspan`, `aria-sort`) in
    /// canonical order with zero heap allocations.
    pub fn visit_aria_attrs(&self, mut emit: impl FnMut(&'static str, &str)) {
        let mut buf = [0u8; 24];
        for (attr, val) in [
            ("aria-rowcount", self.row_count()),
            ("aria-colcount", self.col_count()),
            ("aria-rowindex", self.row_index().raw()),
            ("aria-colindex", self.col_index().raw()),
        ] {
            if val > 0 {
                emit(attr, nativeview_abi::num::format_u64(&mut buf, u64::from(val)));
            }
        }
        for (attr, val) in [
            ("aria-rowspan", self.row_span()),
            ("aria-colspan", self.col_span()),
        ] {
            if val > 1 {
                emit(attr, nativeview_abi::num::format_u64(&mut buf, u64::from(val)));
            }
        }
        if let Some(sort) = self.sort() {
            emit("aria-sort", sort.as_aria_str());
        }
    }
}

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
    let ri = ts.row_index().raw();
    if ri > 0 {
        node.set_row_index((ri - 1) as usize);
        h.write(&[44]);
        hash_u32(h, ri);
    }
    let ci = ts.col_index().raw();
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
        None | Some(AriaSortDirection::None) => {}
        Some(AriaSortDirection::Ascending) => {
            node.set_sort_direction(SortDirection::Ascending);
            h.write(&[48, 1]);
        }
        Some(AriaSortDirection::Descending) => {
            node.set_sort_direction(SortDirection::Descending);
            h.write(&[48, 2]);
        }
        Some(AriaSortDirection::Other) => {
            node.set_sort_direction(SortDirection::Other);
            h.write(&[48, 3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use accesskit::SortDirection;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{Accessibility, AriaRole, CORE_TABLE_DESCS};

    use super::{AriaSortDirection, AriaTableIndex, TableSemantics, TableSortDirection};
    use crate::geometry::A11yGeometryProvider;
    use crate::{AccessKitTreeBridge, StoreEpoch};

    struct EmptyGeo;
    impl A11yGeometryProvider for EmptyGeo {
        fn layout_rect(&self, _id: NodeId) -> Option<nativeview_engine::LayoutRect> {
            None
        }
    }

    #[test]
    fn table_semantics_is_sparse_module_table_outside_core_and_keeps_accessibility_compact() {
        assert_eq!(Accessibility::DESC.defaults.len(), 15);
        assert!(
            !CORE_TABLE_DESCS.iter().any(|d| d.key == TableSemantics::KEY),
            "TableSemantics must live in nativeview-accessibility, not CORE_TABLE_DESCS"
        );
        assert_eq!(TableSemantics::DESC.name, "nv.table_semantics");

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<TableSemantics>(n)
                .row_count(10)
                .col_count(4)
                .row_index(AriaTableIndex(2))
                .col_index(AriaTableIndex(3))
                .row_span(2)
                .col_span(3)
                .sort(Some(AriaSortDirection::Ascending));
            tx.commit_into(&mut changes);
            n
        };

        let row = store.try_row::<TableSemantics>(n).expect("TableSemantics row");
        assert_eq!(row.row_count(), 10);
        assert_eq!(row.col_count(), 4);
        assert_eq!(row.row_index(), AriaTableIndex(2));
        assert_eq!(row.col_index(), AriaTableIndex(3));
        assert_eq!(row.row_span(), 2);
        assert_eq!(row.col_span(), 3);
        assert_eq!(row.sort(), Some(AriaSortDirection::Ascending));
        assert_eq!(TableSortDirection::None.as_aria_str(), "none");
        assert_eq!(TableSortDirection::Ascending.as_aria_str(), "ascending");
        assert_eq!(TableSortDirection::Descending.as_aria_str(), "descending");
        assert_eq!(TableSortDirection::Other.as_aria_str(), "other");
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
            tx.edit::<TableSemantics>(row).row_index(AriaTableIndex(1));

            let th = tx.create();
            tx.edit::<Accessibility>(th).role(Some(AriaRole::ColumnHeader));
            tx.edit::<TableSemantics>(th)
                .row_index(AriaTableIndex(1))
                .col_index(AriaTableIndex(2))
                .row_span(2)
                .col_span(3)
                .sort(Some(AriaSortDirection::Ascending));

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
                .sort(Some(AriaSortDirection::Descending));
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

        // Reset sort to AriaSortDirection::None & spans to 1 -> cleared on AccessKit node.
        {
            let mut tx = store.tx();
            tx.edit::<TableSemantics>(th)
                .row_span(1)
                .col_span(0)
                .sort(Some(AriaSortDirection::None));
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
