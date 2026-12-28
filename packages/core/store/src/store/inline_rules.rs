//! Inline formatting rules derived from installed table flags: which tables establish an inline
//! formatting context (`INLINE_CONTEXT`), suppress one (`NO_INLINE_CONTEXT`), or take their node
//! out of any ancestor's (`OUT_OF_FLOW`).

use core::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::table::table_flags;

use super::NodeStore;
use crate::column::Column;
use crate::id::{NodeId, NodeIndex, TableSet};
use crate::node::row::NodeRow;
use crate::table::TableSlot;

/// Process-global packed inline-box classification rule (e.g. `Layout::DISPLAY in {InlineBlock, InlineFlex}`),
/// keeping `nativeview-store` 100% table-agnostic while letting every `NodeStore` classify inline-level
/// embedded widget boxes (`WidgetSpan`) automatically with a single relaxed atomic load.
static INLINE_BOX_RULE_PACKED: AtomicU64 = AtomicU64::new(0);

/// Unpacked inline-box rule matching a bitfield enum inside a registered table column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InlineBoxRule {
    pub(crate) slot: TableSlot,
    pub(crate) word: usize,
    pub(crate) shift: u8,
    pub(crate) field_mask: u32,
    pub(crate) allowed_values_mask: u16,
}

impl InlineBoxRule {
    #[inline(always)]
    pub(crate) fn load() -> Option<Self> {
        let bits = INLINE_BOX_RULE_PACKED.load(Ordering::Relaxed);
        if (bits & 1) == 0 {
            return None;
        }
        Some(Self {
            slot: TableSlot(((bits >> 1) & 0x7F) as u8),
            word: ((bits >> 8) & 0x1F) as usize,
            shift: ((bits >> 13) & 0x1F) as u8,
            field_mask: ((bits >> 18) & 0xFF) as u32,
            allowed_values_mask: ((bits >> 26) & 0xFFFF) as u16,
        })
    }

    #[inline(always)]
    pub(crate) fn matches(self, columns: &[Option<Column>], row: &NodeRow, idx: NodeIndex) -> bool {
        if !row.tables.contains(self.slot) {
            return false;
        }
        let Some(Some(col)) = columns.get(self.slot.0 as usize) else {
            return false;
        };
        let Some(row_idx) = col.find_row(idx) else {
            return false;
        };
        let base = row_idx * col.w;
        let w = col.rows.get(base + self.word).copied().unwrap_or(0);
        let val = (w >> self.shift) & self.field_mask;
        val < 16 && ((u32::from(self.allowed_values_mask) >> val) & 1) != 0
    }
}

/// Registers the process-global table-agnostic rule identifying inline-level embedded widget boxes
/// (nodes inside an inline formatting context that keep their own box subtree instead of becoming
/// `INLINE` runs, e.g. `Display::InlineBlock` / `Display::InlineFlex`).
pub fn register_inline_box_rule(
    slot: TableSlot,
    word: usize,
    shift: u8,
    field_mask: u32,
    allowed_values_mask: u16,
) {
    debug_assert!(
        (slot.0 as usize) < 128 && word < 32 && shift < 32 && field_mask != 0 && field_mask <= 0xFF
    );
    let packed = 1u64
        | ((u64::from(slot.0) & 0x7F) << 1)
        | (((word as u64) & 0x1F) << 8)
        | ((u64::from(shift) & 0x1F) << 13)
        | ((u64::from(field_mask) & 0xFF) << 18)
        | ((u64::from(allowed_values_mask) & 0xFFFF) << 26);
    INLINE_BOX_RULE_PACKED.store(packed, Ordering::Relaxed);
}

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

    /// Slots carrying `NO_INLINE_CONTEXT`.
    #[inline(always)]
    pub(crate) fn no_context_slots(&self) -> TableSet {
        self.no_context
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
    pub(crate) fn want(
        &self,
        columns: &[Option<Column>],
        row: &NodeRow,
        idx: NodeIndex,
        parent_want: bool,
    ) -> bool {
        parent_want
            && !self.is_out_of_flow(row)
            && !InlineBoxRule::load().is_some_and(|r| r.matches(columns, row, idx))
    }

    /// What `row` (with `INLINE` = `row_inline`) passes to its children.
    #[inline(always)]
    pub(crate) fn child_want(&self, row: &NodeRow, row_inline: bool) -> bool {
        row_inline || self.establishes(row)
    }
}

impl NodeStore {
    /// Registers the process-global table-agnostic rule identifying inline-level embedded widget
    /// boxes (nodes inside an inline formatting context that keep their own box subtree instead of
    /// becoming `INLINE` runs, e.g. `Display::InlineBlock` / `Display::InlineFlex`).
    pub fn register_inline_box_rule(
        slot: TableSlot,
        word: usize,
        shift: u8,
        field_mask: u32,
        allowed_values_mask: u16,
    ) {
        register_inline_box_rule(slot, word, shift, field_mask, allowed_values_mask);
    }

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

    /// `true` when live node `id` matches the registered inline-box rule (e.g.
    /// `Display::InlineBlock` / `Display::InlineFlex`), making it an inline-level embedded widget
    /// box (`WidgetSpan`) when placed inside an inline formatting context.
    #[inline(always)]
    pub fn is_inline_box(&self, id: NodeId) -> bool {
        let Some(rule) = InlineBoxRule::load() else {
            return false;
        };
        let Some(n) = self.get(id) else {
            return false;
        };
        rule.matches(&self.columns, n.raw_row(), id.node_index())
    }

    /// Calls `f` with every live child of `id` that generates a box, descending through inline
    /// runs: a box's children directly, and for a paragraph root (or an inline run) the
    /// out-of-flow roots nested in its runs, e.g. an open `nv.overlay` card under a link. Box tree
    /// walkers push these instead of stopping at paragraph roots. Yields in reverse document
    /// order, ready for a DFS stack; zero allocations.
    pub fn for_each_box_child_rev(&self, id: NodeId, mut f: impl FnMut(NodeId)) {
        fn walk(store: &NodeStore, id: NodeId, depth: usize, f: &mut impl FnMut(NodeId)) {
            for &c in store.children(id).iter().rev() {
                let Some(n) = store.get(c) else { continue };
                if !n.is_inline() {
                    f(c);
                } else if depth < crate::MAX_TREE_DEPTH {
                    walk(store, c, depth + 1, f);
                }
            }
        }
        walk(self, id, 0, &mut f);
    }

    /// `true` when live `id` is a box, or an inline run with out-of-flow roots nested in it: an
    /// inherited-style edit on it (typography, direction) must re-inherit into boxes, not only
    /// recompile its paragraph.
    pub fn inherits_into_boxes(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(|n| !n.is_inline() || self.has_box_child(id))
    }

    /// `true` when [`Self::for_each_box_child_rev`] would yield anything for `id` (stops at the
    /// first box child).
    pub fn has_box_child(&self, id: NodeId) -> bool {
        fn walk(store: &NodeStore, id: NodeId, depth: usize) -> bool {
            store.children(id).iter().any(|&c| {
                store.get(c).is_some_and(|n| {
                    !n.is_inline() || (depth < crate::MAX_TREE_DEPTH && walk(store, c, depth + 1))
                })
            })
        }
        walk(self, id, 0)
    }

    /// `true` when a child-list edit on `id` (from `ChangeSet::children`) reshapes the box tree:
    /// `id` is a box that is not a paragraph root (or no longer live), or a paragraph root /
    /// inline run that now holds out-of-flow roots (an overlay card mounted or reparented under
    /// a link). Edits that only rearrange inline runs stay paragraph-local.
    pub fn child_edit_reaches_boxes(&self, id: NodeId) -> bool {
        !(self.is_inline(id) || self.is_inline_context_root(id)) || self.has_box_child(id)
    }
}
