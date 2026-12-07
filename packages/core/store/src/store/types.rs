//! Public helper types paired with [`crate::NodeStore`]: [`RealizationOrder`], [`StoreStats`],
//! and [`TableStorage`].

use nativeview_abi::table::Word;

use crate::id::{NodeId, TableSet};
use crate::table::{NvTable, TableSlot};

/// Ordered realization priority list: the first attached [`TableSlot`] in `slots` becomes the
/// node's `primary_slot`; nodes with none of them get [`TableSlot::NONE`] (plain container).
#[derive(Debug, Clone, Default)]
pub struct RealizationOrder {
    /// Table slots ordered from highest to lowest realization priority.
    pub slots: Vec<TableSlot>,
}

impl RealizationOrder {
    /// Creates an empty realization order (all nodes default to [`TableSlot::NONE`]).
    pub const fn new() -> Self {
        Self { slots: Vec::new() }
    }

    /// Appends table `T` at the next (lower) realization priority.
    pub fn with<T: NvTable>(mut self) -> Self {
        self.slots.push(T::slot());
        self
    }

    /// Appends an arbitrary [`TableSlot`] at the next (lower) realization priority.
    pub fn with_slot(mut self, slot: TableSlot) -> Self {
        self.slots.push(slot);
        self
    }

    /// Resolves the highest-priority realizing slot present in `tables` (or [`TableSlot::NONE`]).
    #[inline]
    pub fn primary_slot(&self, tables: TableSet) -> TableSlot {
        self.slots
            .iter()
            .copied()
            .find(|&slot| tables.contains(slot))
            .unwrap_or(TableSlot::NONE)
    }
}

/// Memory and live-count snapshot of a [`crate::NodeStore`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreStats {
    /// Number of currently live nodes (including [`NodeId::ROOT`]).
    pub live_nodes: usize,
    /// Total node slot capacity (including slot 0 and recycled free slots).
    pub node_capacity: usize,
    /// Number of live child `NodeId` entries across all parent spans.
    pub children_live: usize,
    /// Total capacity of the child `SpanPool` slab in elements.
    pub children_capacity: usize,
    /// Number of live UTF-8 bytes occupied in the string arena.
    pub text_live: usize,
    /// Total backing capacity of the string arena in bytes.
    pub text_capacity: usize,
    /// Number of currently live deduplicated resources.
    pub resources_live: usize,
    /// Number of installed table columns in the store.
    pub table_count: usize,
}

/// One table's storage exactly as published in `NvTableView`.
#[derive(Debug, Clone, Copy)]
pub struct TableStorage<'a> {
    /// `row_count * words` row words (dense: indexed by node index).
    pub rows: &'a [Word],
    /// Sparse: raw owner `NodeId` per row. Dense: empty (row = node index, at most `capacity()`).
    pub owners: &'a [NodeId],
    /// Number of rows stored in [`Self::rows`].
    pub row_count: usize,
    /// Sparse: page per `NV_ROW_INDEX_PAGE_LEN` node indices (`NV_ROW_INDEX_NO_PAGE` = none).
    pub row_index_dir: &'a [u32],
    /// Sparse: flattened pages of `row + 1` per node index (`0` = no row).
    pub row_index_pages: &'a [u32],
}
