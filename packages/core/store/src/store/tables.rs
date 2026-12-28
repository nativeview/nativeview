//! Table introspection, dynamic table installation, schema hashing, published storage views,
//! and store statistics for [`NodeStore`].

use std::sync::Arc;

use nativeview_abi::table::{MAX_TABLE_SLOTS, Storage, TableDesc};

use crate::column::Column;
use crate::id::{NodeId, NodeIndex, ResourceId, TableSet};
use crate::store::{LIVE, NodeStore};
use super::types::{StoreStats, TableStorage};
use crate::table::{self, NvTable, OwnedTableDesc, TableMeta, TableSlot};

impl NodeStore {
    /// Monotonic commit epoch bumped whenever node lifecycle (`created` / `removed`), parent/child
    /// ordering (`reparented`), or derived `INLINE` flags change.
    #[inline]
    pub fn structure_epoch(&self) -> u64 {
        self.structure_epoch
    }

    /// Returns `true` when the currently open transaction has uncommitted node lifecycle or child
    /// ordering mutations (`created`, `removed`, or `reparented`).
    #[inline]
    pub fn has_pending_structure_changes(&self) -> bool {
        !self.created.is_empty() || !self.removed.is_empty() || !self.reparented.as_slice().is_empty()
    }

    /// Returns `true` when the currently open transaction has uncommitted row attaches, detaches,
    /// or word writes on table `slot`.
    #[inline]
    pub fn has_pending_table_changes(&self, slot: TableSlot) -> bool {
        self.columns
            .get(slot.0 as usize)
            .and_then(|c| c.as_ref())
            .is_some_and(|c| {
                c.attached_this_frame
                    || c.detached_this_frame
                    || c.written_words_this_frame != 0
                    || !c.dirty.as_slice().is_empty()
            })
    }

    /// Monotonic commit epoch bumped whenever any table carrying `table_flags::STACKING_CONTEXT`
    /// is attached or detached on any node.
    #[inline]
    pub fn stacking_context_tables_epoch(&self) -> u64 {
        self.stacking_context_tables_epoch
    }

    /// Monotonic commit epoch bumped whenever any ephemeral resource is defined or rewritten, or
    /// any live resource is redefined in place (e.g., via wire replica `Op::DefineResources`), so
    /// readers holding an unchanged `ResourceId` table word still observe payload mutations.
    #[inline]
    pub fn ephemeral_resource_epoch(&self) -> u64 {
        self.ephemeral_resource_epoch
    }

    /// Latest commit epoch at which table `slot` had any row attached, detached, or modified (`0` if never).
    #[inline]
    pub fn table_epoch(&self, slot: TableSlot) -> u64 {
        self.columns
            .get(slot.0 as usize)
            .and_then(|c| c.as_ref())
            .map_or(0, |c| c.epoch)
    }

    /// Latest commit epoch at which table `slot` had any row attached or detached (`0` if never).
    #[inline]
    pub fn table_attach_epoch(&self, slot: TableSlot) -> u64 {
        self.columns
            .get(slot.0 as usize)
            .and_then(|c| c.as_ref())
            .map_or(0, |c| c.attach_epoch)
    }

    /// Latest commit epoch at which table `slot` had any word selected by `word_mask` explicitly
    /// written or any live row detached (`0` if never). Attaching a row with defaults does not
    /// bump unwritten word epochs; callers sensitive to row attachment itself should also consult
    /// [`Self::table_attach_epoch`].
    #[inline]
    pub fn table_words_epoch(&self, slot: TableSlot, mut word_mask: u32) -> u64 {
        let Some(col) = self.columns.get(slot.0 as usize).and_then(|c| c.as_ref()) else {
            return 0;
        };
        let mut best = col.detach_epoch;
        while word_mask != 0 {
            let w = word_mask.trailing_zeros() as usize;
            let ep = col.word_epochs[w];
            if ep > best {
                best = ep;
            }
            word_mask &= word_mask - 1;
        }
        best
    }

    /// Word holding the `EventSet` listener bitmask for `slot`, or [`nativeview_abi::table::NO_VAL_WORD`]
    /// when `slot` has no events or is not installed in this store.
    #[inline]
    pub fn events_word(&self, slot: TableSlot) -> u8 {
        self.table_meta(slot)
            .map_or(nativeview_abi::table::NO_VAL_WORD, TableMeta::events_word)
    }

    /// Raw 32-bit `EventSet` listener bitmask on live node `id` for `slot` (`0` if absent or no
    /// events).
    #[inline]
    pub fn node_events_mask(&self, slot: TableSlot, id: NodeId) -> u32 {
        let ew = self.events_word(slot);
        if ew == nativeview_abi::table::NO_VAL_WORD {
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
                self.register_slot_flags(slot, desc.flags);
                let priority = desc.realization_priority;
                let key = desc.key;
                self.columns[slot_idx] = Some(Column::new(TableMeta::Dynamic(desc)));
                // Column was just created empty, so zero live nodes can carry `slot`.
                self.insert_realizing_slot(slot, priority, key);
                true
            }
            Some(col) => {
                matches!(&col.desc, TableMeta::Dynamic(existing) if existing.as_ref() == desc.as_ref())
            }
        }
    }

    /// Deterministic 64-bit XXH64 schema digest over `base_descs` unioned with every table
    /// actually attached to at least one live node in this store (both compiled static and
    /// wire-declared dynamic tables). Matches [`crate::tables_schema_hash`] when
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

    /// Invokes `f` once for every live row owner in `slot` (sparse or dense) storing a `ResourceId`
    /// matching `is_changed`. Uses `TableDesc::resource_words` when registered, falling back to
    /// scanning every word of the row when no descriptor exists (including rows wider than 32 words).
    pub fn for_each_owner_referencing_resources(
        &self,
        slot: TableSlot,
        mut is_changed: impl FnMut(ResourceId) -> bool,
        mut f: impl FnMut(NodeId),
    ) {
        let Some(TableStorage {
            rows,
            owners,
            row_count,
            ..
        }) = self.table_storage(slot)
        else {
            return;
        };
        if row_count == 0 {
            return;
        }
        let desc = self.table_desc(slot);
        let words_per_row = desc.map_or_else(|| rows.len() / row_count, |d| d.words());
        let res_mask = desc.map(|d| d.resource_words);
        if words_per_row == 0 || res_mask == Some(0) {
            return;
        }
        let max_bits = if words_per_row >= 32 {
            u32::MAX
        } else {
            (1u32 << words_per_row) - 1
        };
        let is_dense = owners.is_empty();
        for r in 0..row_count {
            let owner = if is_dense {
                let Some(id) = self.id_at(r) else {
                    continue;
                };
                if !self.has_slot(id, slot) {
                    continue;
                }
                id
            } else {
                let id = owners.get(r).copied().unwrap_or(NodeId::NULL);
                if id.is_null() || !self.is_live(id) {
                    continue;
                }
                id
            };
            let row_base = r * words_per_row;
            let hit = if let Some(mask) = res_mask {
                let mut m = mask & max_bits;
                let mut found = false;
                while m != 0 {
                    let w = m.trailing_zeros() as usize;
                    m &= m - 1;
                    if let Some(&word) = rows.get(row_base + w) {
                        let rid = ResourceId(word);
                        if !rid.is_none() && is_changed(rid) {
                            found = true;
                            break;
                        }
                    }
                }
                found
            } else {
                rows.get(row_base..row_base + words_per_row)
                    .is_some_and(|row| {
                        row.iter().any(|&word| {
                            let rid = ResourceId(word);
                            !rid.is_none() && is_changed(rid)
                        })
                    })
            };
            if hit {
                f(owner);
            }
        }
    }

    /// Visits every `(slot, owner)` across `slots` whose row references a resource in
    /// `changes.resources_defined` or `changes.resources_released`, automatically switching from
    /// linear scan (`<= 4` changed resources) to a `FastBuildHasher` set (`> 4`).
    pub fn for_each_slot_owner_referencing_changed_resources(
        &self,
        slots: &[TableSlot],
        changes: &crate::ChangeSet,
        mut f: impl FnMut(TableSlot, NodeId),
    ) {
        let total = changes.resources_defined.len() + changes.resources_released.len();
        if total == 0 || slots.is_empty() {
            return;
        }
        let changed_set = (total > 4).then(|| {
            let mut set = std::collections::HashSet::with_capacity_and_hasher(
                total,
                crate::lru::FastBuildHasher,
            );
            set.extend(changes.resources_defined.iter().copied());
            set.extend(changes.resources_released.iter().copied());
            set
        });
        for &slot in slots {
            self.for_each_owner_referencing_resources(
                slot,
                |rid| {
                    if let Some(ref set) = changed_set {
                        set.contains(&rid)
                    } else {
                        changes.resources_defined.contains(&rid)
                            || changes.resources_released.contains(&rid)
                    }
                },
                |owner| f(slot, owner),
            );
        }
    }

    /// A table's storage exactly as published in `NvTableView`.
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
    pub fn row_owners<T: NvTable>(&self) -> &[NodeId] {
        const { assert!(matches!(T::DESC.storage, Storage::Sparse), "row_owners needs a sparse table") };
        self.columns[T::slot().0 as usize]
            .as_ref()
            .map_or(&[], |c| c.owners.as_slice())
    }

    /// The owner of every row of the sparse table at `slot`, or an empty slice when `slot` is
    /// dense, unattached, or empty. O(rows) iteration for slot-indexed plugin registries.
    #[inline]
    pub fn slot_owners(&self, slot: TableSlot) -> &[NodeId] {
        self.columns
            .get(slot.0 as usize)
            .and_then(|c| c.as_ref())
            .map_or(&[], |c| c.owners.as_slice())
    }

    /// Computes a [`StoreStats`] snapshot of live counts and slab capacities.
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
