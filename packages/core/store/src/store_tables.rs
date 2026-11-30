//! Table introspection, dynamic table installation, schema hashing, published storage views,
//! and store statistics for [`NodeStore`].

use std::sync::Arc;

use nve_abi::table::{MAX_TABLE_SLOTS, Storage, TableDesc};

use crate::column::Column;
use crate::id::{NodeId, NodeIndex, TableSet};
use crate::store::{LIVE, NodeStore};
use crate::store_types::{StoreStats, TableStorage};
use crate::table::{self, NveTable, OwnedTableDesc, TableMeta, TableSlot};

impl NodeStore {
    /// Word holding the `EventSet` listener bitmask for `slot`, or [`nve_abi::table::NO_VAL_WORD`]
    /// when `slot` has no events or is not installed in this store.
    #[inline]
    pub fn events_word(&self, slot: TableSlot) -> u8 {
        self.table_meta(slot)
            .map_or(nve_abi::table::NO_VAL_WORD, TableMeta::events_word)
    }

    /// Raw 32-bit `EventSet` listener bitmask on live node `id` for `slot` (`0` if absent or no
    /// events).
    #[inline]
    pub fn node_events_mask(&self, slot: TableSlot, id: NodeId) -> u32 {
        let ew = self.events_word(slot);
        if ew == nve_abi::table::NO_VAL_WORD {
            return 0;
        }
        self.words(id, slot)
            .and_then(|w| w.get(ew as usize).copied())
            .unwrap_or(0)
    }

    /// Installs a session-scoped dynamic table column strictly in the dynamic slot partition
    /// (`MAX_STATIC_TABLE_SLOTS..MAX_TABLE_SLOTS`), returning `false` on slot-range violation or
    /// schema mismatch against an already-installed column at `slot`.
    pub(crate) fn install_dynamic_table(
        &mut self,
        slot: TableSlot,
        desc: Arc<OwnedTableDesc>,
    ) -> bool {
        let slot_idx = slot.0 as usize;
        if !(table::MAX_STATIC_TABLE_SLOTS..MAX_TABLE_SLOTS).contains(&slot_idx) {
            return false;
        }
        match &self.columns[slot_idx] {
            None => {
                if (desc.flags & nve_abi::table::table_flags::STACKING_CONTEXT) != 0 {
                    self.stacking_context_tables.insert(slot);
                }
                if (desc.flags & nve_abi::table::table_flags::INLINE_CONTEXT) != 0 {
                    self.inline_context_slots.insert(slot);
                }
                if (desc.flags & nve_abi::table::table_flags::NO_INLINE_CONTEXT) != 0 {
                    self.non_inline_context_slots.insert(slot);
                }
                self.columns[slot_idx] = Some(Column::new(TableMeta::Dynamic(desc)));
                true
            }
            Some(col) => {
                matches!(&col.desc, TableMeta::Dynamic(existing) if existing.as_ref() == desc.as_ref())
            }
        }
    }

    /// Deterministic 64-bit XXH64 schema digest over `base_descs` unioned with every table
    /// actually attached to at least one live node in this store (both compiled static and
    /// wire-declared dynamic tables). Matches [`crate::tables_schema_hash(base_descs)`] when
    /// only tables in `base_descs` are live.
    pub fn schema_hash_with_base(&self, base_descs: &[&'static TableDesc]) -> u64 {
        let mut live_bits = 0u128;
        for i in 1..self.nodes.len() {
            let row = self.nodes[NodeIndex(i as u32)];
            if row.flags & LIVE != 0 {
                live_bits |= row.tables.0;
            }
        }
        table::hash_table_schema_pairs(
            base_descs
                .iter()
                .map(|d| (d.key.0, d.schema_hash))
                .chain(
                    TableSet(live_bits)
                        .iter_slots()
                        .filter_map(|slot| self.table_meta(slot))
                        .map(|meta| (meta.key().0, meta.schema_hash())),
                ),
        )
    }

    /// Slots of every table that has a column in this store.
    pub fn table_slots(&self) -> impl Iterator<Item = TableSlot> + '_ {
        self.columns
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_some())
            .map(|(i, _)| TableSlot(i as u8))
    }

    /// A table's storage exactly as published in `NveTableView`.
    pub fn table_storage(&self, slot: TableSlot) -> Option<TableStorage<'_>> {
        let c = self.columns[slot.0 as usize].as_ref()?;
        let rc = c.published_row_count(self.capacity());
        if c.is_dense() {
            return Some(TableStorage {
                rows: &c.rows[..rc * c.w],
                owners: &[],
                row_count: rc,
                row_index_dir: &[],
                row_index_pages: &[],
            });
        }
        let (row_index_dir, row_index_pages) = c.row_index();
        Some(TableStorage {
            rows: &c.rows,
            owners: &c.owners,
            row_count: rc,
            row_index_dir,
            row_index_pages,
        })
    }

    /// The owner of every row of the sparse table `T`, in row order: rows swap-remove on detach,
    /// so each entry is a live node owning a `T` row. O(rows) iteration instead of a scan over
    /// every slot. A dense `T` is a compile error (it has no owner list).
    #[inline]
    pub fn row_owners<T: NveTable>(&self) -> &[NodeId] {
        const { assert!(matches!(T::DESC.storage, Storage::Sparse), "row_owners needs a sparse table") };
        self.columns[T::slot().0 as usize]
            .as_ref()
            .map_or(&[], |c| c.owners.as_slice())
    }

    pub fn stats(&self) -> StoreStats {
        let live_nodes = (1..self.nodes.len())
            .filter(|&i| self.nodes[NodeIndex(i as u32)].flags & LIVE != 0)
            .count();
        StoreStats {
            live_nodes,
            node_capacity: self.nodes.len(),
            children_live: self.children.live(),
            children_capacity: self.children.data().len(),
            text_live: self.text.live(),
            text_capacity: self.text.data().len(),
            resources_live: self.resources.live(),
            table_count: self.columns.iter().filter(|c| c.is_some()).count(),
        }
    }
}
