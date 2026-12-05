//! Standalone semantic toggle switch capability (`packages/modules/toggle`).
//!
//! Pure-spec root crate with zero backend or `nativeview-ui` dependencies: defines [`Toggle`]
//! (`#[derive(NvTable)]`, `nv.toggle`) and [`ToggleValue`]. Carrying `label: Str` directly on the
//! table lets widget lowerers read all toggle data in O(1) and skip fallback visual children.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_store::{NvTable, Rgba, Str};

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

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn toggle_table_defaults_and_row_roundtrip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<Toggle>(def_n);
        let authored = ToggleValue {
            checked: true,
            disabled: true,
            label: "Airplane Mode".to_owned(),
            tint: Some(Rgba::rgb(52, 199, 89)),
        };
        authored.write(&mut tx, n);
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
