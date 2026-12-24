//! Fields whose color comes from the theme, seen one by one (`devtools` feature).
//!
//! The row of such a field holds the color of the theme it was written in. What the screen shows is
//! the color that the theme active at the node has for the bound role.

use nativeview_abi::table::TableDesc;

use super::SemanticColorSlot;
use crate::id::NodeId;
use crate::store::NodeStore;
use crate::tx::{semantic_channel_for, TxCore};
use crate::value::Rgba;

impl NodeStore {
    /// The color that `word` of `table` shows on `node`, when it comes from the theme.
    pub(crate) fn bound_color(&self, node: NodeId, table: &TableDesc, word: u8) -> Option<Rgba> {
        let mut bindings = self.semantic_color_bindings(node)?;
        let slot = *semantic_channel_for(table, usize::from(word))?.of(&mut bindings);
        self.resolve_semantic_color(node, slot).map(Rgba::from)
    }
}

impl TxCore<'_> {
    /// Binds `word` of `table` on `node` to `slot`, and returns what it was bound to. `None` when the
    /// field cannot come from the theme, or nothing changes.
    pub(crate) fn bind_color(
        &mut self,
        node: NodeId,
        table: &TableDesc,
        word: u8,
        slot: SemanticColorSlot,
    ) -> Option<SemanticColorSlot> {
        let channel = semantic_channel_for(table, usize::from(word))?;
        let mut bindings = self.store().semantic_color_bindings(node).unwrap_or_default();
        let before = core::mem::replace(channel.of(&mut bindings), slot);
        if before == slot {
            return None;
        }
        self.set_semantic_colors(node, bindings);
        Some(before)
    }
}
