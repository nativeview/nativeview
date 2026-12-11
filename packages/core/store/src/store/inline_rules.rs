//! Inline formatting rules derived from installed table flags: which tables establish an inline
//! formatting context (`INLINE_CONTEXT`), suppress one (`NO_INLINE_CONTEXT`), or take their node
//! out of any ancestor's (`OUT_OF_FLOW`).

use nativeview_abi::table::table_flags;

use super::NodeStore;
use crate::id::{NodeId, TableSet};
use crate::node::row::NodeRow;
use crate::table::TableSlot;

/// Which installed table slots shape inline formatting contexts.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct InlineRules {
    context: TableSet,
    no_context: TableSet,
    out_of_flow: TableSet,
}

impl InlineRules {
    /// `true` once any table can establish an inline formatting context.
    #[inline(always)]
    pub(crate) fn is_active(&self) -> bool {
        !self.context.is_empty()
    }

    /// Slots carrying `INLINE_CONTEXT`.
    #[inline(always)]
    pub(crate) fn context_slots(&self) -> TableSet {
        self.context
    }

    /// Slots carrying `OUT_OF_FLOW`.
    #[inline(always)]
    pub(crate) fn out_of_flow_slots(&self) -> TableSet {
        self.out_of_flow
    }

    /// `row` establishes an inline formatting context for its children (carries an
    /// `INLINE_CONTEXT` table such as `TextContent` and no `NO_INLINE_CONTEXT` replaced-host table).
    #[inline(always)]
    pub(crate) fn establishes(&self, row: &NodeRow) -> bool {
        (row.tables.0 & self.context.0) != 0 && (row.tables.0 & self.no_context.0) == 0
    }

    /// `row` leaves every ancestor inline formatting context: it is never `INLINE` and its
    /// subtree is laid out as boxes (e.g. a top-layer `nv.overlay` root inside a paragraph).
    #[inline(always)]
    pub(crate) fn is_out_of_flow(&self, row: &NodeRow) -> bool {
        (row.tables.0 & self.out_of_flow.0) != 0
    }

    /// `INLINE` of `row` when its parent passes `parent_want` (the parent is inline or
    /// establishes a context).
    #[inline(always)]
    pub(crate) fn want(&self, row: &NodeRow, parent_want: bool) -> bool {
        parent_want && !self.is_out_of_flow(row)
    }

    /// What `row` (with `INLINE` = `row_inline`) passes to its children.
    #[inline(always)]
    pub(crate) fn child_want(&self, row: &NodeRow, row_inline: bool) -> bool {
        row_inline || self.establishes(row)
    }
}

impl NodeStore {
    /// Records the store-level behavior a table's `DeclareTables` flags select for `slot`.
    pub(crate) fn register_slot_flags(&mut self, slot: TableSlot, flags: u16) {
        let has = |bit: u16| (flags & bit) != 0;
        if has(table_flags::STACKING_CONTEXT) {
            self.stacking_context_tables.insert(slot);
        }
        if has(table_flags::INLINE_CONTEXT) {
            self.inline_rules.context.insert(slot);
        }
        if has(table_flags::NO_INLINE_CONTEXT) {
            self.inline_rules.no_context.insert(slot);
        }
        if has(table_flags::OUT_OF_FLOW) {
            self.inline_rules.out_of_flow.insert(slot);
        }
        if has(table_flags::INHERITS_TYPOGRAPHY) {
            self.inherits_typography_slots.insert(slot);
        }
    }

    /// Bitset of table slots installed in this store that carry `table_flags::INLINE_CONTEXT`.
    #[inline(always)]
    pub fn inline_context_slots(&self) -> TableSet {
        self.inline_rules.context_slots()
    }

    /// `true` when live non-inline node `id` establishes an inline formatting context (paragraph root).
    #[inline(always)]
    pub fn is_inline_context_root(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(|n| {
            let r = n.raw_row();
            (r.flags & super::INLINE) == 0 && self.inline_rules.establishes(r)
        })
    }

    /// `true` when live node `id` carries an `OUT_OF_FLOW` table: it leaves any ancestor inline
    /// formatting context (paragraph compilation skips its subtree, layout treats it as a box).
    #[inline(always)]
    pub fn is_out_of_flow(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(|n| self.inline_rules.is_out_of_flow(n.raw_row()))
    }
}
