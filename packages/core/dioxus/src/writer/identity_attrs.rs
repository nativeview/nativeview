//! Identity (`DebugId`: `testID`/`id`/`slot`) string attributes.

use nativeview_tables::tables::DebugId;
use nativeview_store::NodeId;

use super::StoreMutationTx;

impl StoreMutationTx<'_, '_> {
    /// Sets (`Some`) or clears (`None`) an identity string attribute.
    /// Returns `false` when `name` is not one of them. Clearing never attaches a missing table.
    pub(super) fn apply_identity_attr(
        &mut self,
        node: NodeId,
        name: &str,
        value: Option<&str>,
    ) -> bool {
        let v = value.unwrap_or("");
        match name {
            "testID" | "data-testid" | "test_id" | "id" | "slot" => {
                if value.is_none() && !self.tx.store().has::<DebugId>(node) {
                    return true;
                }
                let row = self.tx.edit::<DebugId>(node);
                match name {
                    "id" => row.id(v),
                    "slot" => row.slot(v),
                    _ => row.test_id(v),
                };
            }
            _ => return false,
        }
        true
    }
}
