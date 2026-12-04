//! Standalone semantic toggle switch capability (`packages/modules/toggle`).
//!
//! Pure-spec root crate with zero backend, Dioxus, or `nativeview-ui` dependencies: defines [`Toggle`]
//! (`#[derive(NvTable)]`, `nv.toggle`) and [`ToggleRow`]. Carrying `label: Str` directly on the
//! table lets widget lowerers read all toggle data in O(1) and skip fallback visual children.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_store::{NodeId, NvTable, Rgba, Str, Transaction};

/// Semantic toggle switch node table (`nv.toggle`).
#[derive(NvTable)]
#[nv_table(name = "nv.toggle", storage = "sparse", flags = "publish", priority = 95)]
pub struct Toggle {
    #[effect(paint)]
    pub checked: bool,
    #[effect(paint)]
    pub disabled: bool,
    #[effect(paint)]
    pub label: Str,
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Authored values of one [`Toggle`] row, compared by value for zero-churn table writes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ToggleRow {
    pub checked: bool,
    pub disabled: bool,
    pub label: String,
    pub tint: Option<Rgba>,
}

impl ToggleRow {
    /// Writes `row` into the [`Toggle`] table of `node`.
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<Toggle>(node)
            .checked(row.checked)
            .disabled(row.disabled)
            .label(&row.label)
            .tint(row.tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn toggle_table_defaults_and_row_roundtrip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<Toggle>(def_n);
        let authored = ToggleRow {
            checked: true,
            disabled: true,
            label: "Airplane Mode".to_owned(),
            tint: Some(Rgba::rgb(52, 199, 89)),
        };
        ToggleRow::write(&mut tx, n, &authored);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let def_row = store.try_row::<Toggle>(def_n).expect("default toggle row");
        assert!(!def_row.checked());
        assert!(!def_row.disabled());
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<Toggle>(n).expect("written toggle row");
        assert!(row.checked());
        assert!(row.disabled());
        assert_eq!(row.label(), "Airplane Mode");
        assert_eq!(row.tint(), Some(Rgba::rgb(52, 199, 89)));
    }
}
