//! Sparse cross-platform table/grid ARIA & AccessKit metadata (`TableSemantics`).

use nve_store::{NveTable, WordEnum};

/// WAI-ARIA `aria-sort` / AccessKit `SortDirection`; wrap in `Option<AriaSortDirection>` for unset.
///
/// Named `AriaSortDirection` (not `Table*`) so generated `NVE_ARIA_SORT_DIRECTION_*` constants
/// stay outside the `NVE_TABLE_*` key namespace; aliased as [`TableSortDirection`] in Rust.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaSortDirection {
    None = 0,
    Ascending = 1,
    Descending = 2,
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

/// Cross-platform table/grid ARIA & AccessKit semantics (`nve.table_semantics`).
///
/// Kept separate from [`super::Accessibility`] so non-table nodes carry zero table coordinates
/// or span fields. `row_index` and `col_index` use 1-based WAI-ARIA numbering (`0` = unset);
/// AccessKit maps non-zero values to 0-based `index - 1`.
#[derive(NveTable)]
#[nve_table(name = "nve.table_semantics", storage = "sparse", flags = "publish")]
pub struct TableSemantics {
    /// Total row count (`0` = unset; maps to `aria-rowcount` / AccessKit `row_count`).
    #[effect(semantics)]
    pub row_count: u32,
    /// Total column count (`0` = unset; maps to `aria-colcount` / AccessKit `column_count`).
    #[effect(semantics)]
    pub col_count: u32,
    /// 1-based row index (`0` = unset; maps to `aria-rowindex` / 0-based AccessKit `row_index`).
    #[effect(semantics)]
    pub row_index: u32,
    /// 1-based column index (`0` = unset; maps to `aria-colindex` / 0-based AccessKit `column_index`).
    #[effect(semantics)]
    pub col_index: u32,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::{register_core_tables, Accessibility, CORE_TABLE_DESCS};
    use nve_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn table_semantics_is_sparse_registered_and_keeps_accessibility_compact() {
        register_core_tables();
        assert_eq!(Accessibility::DESC.defaults.len(), 12);
        assert!(
            CORE_TABLE_DESCS.iter().any(|d| d.key == TableSemantics::KEY),
            "TableSemantics must be registered in CORE_TABLE_DESCS"
        );
        assert_eq!(TableSemantics::DESC.name, "nve.table_semantics");

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<TableSemantics>(n)
                .row_count(10)
                .col_count(4)
                .row_index(2)
                .col_index(3)
                .row_span(2)
                .col_span(3)
                .sort(Some(TableSortDirection::Ascending));
            tx.commit_into(&mut changes);
            n
        };

        let row = store.try_row::<TableSemantics>(n).expect("TableSemantics row");
        assert_eq!(row.row_count(), 10);
        assert_eq!(row.col_count(), 4);
        assert_eq!(row.row_index(), 2);
        assert_eq!(row.col_index(), 3);
        assert_eq!(row.row_span(), 2);
        assert_eq!(row.col_span(), 3);
        assert_eq!(row.sort(), Some(TableSortDirection::Ascending));
        assert_eq!(TableSortDirection::None.as_aria_str(), "none");
        assert_eq!(TableSortDirection::Ascending.as_aria_str(), "ascending");
        assert_eq!(TableSortDirection::Descending.as_aria_str(), "descending");
        assert_eq!(TableSortDirection::Other.as_aria_str(), "other");
    }
}
