//! Frame close: drains per-frame tracking into a reusable [`ChangeSet`], derives host classes,
//! and recycles removed node / resource slots at the frame boundary.

use nativeview_abi::table::effect;

use crate::changes::ChangeSet;
use crate::id::{IndexVec, NodeId, NodeIndex, TableSet};
use crate::store::{
    NodeRow, NodeStore, CHILDREN_DIRTY, CREATED, DEAD_IN_FREE, DEAD_MASK, DEAD_PENDING_FREE,
    DEAD_RETIRED, INLINE, LIVE,
};
use crate::table::TableSlot;
use crate::tx::Transaction;

/// `true` when `row` establishes an inline formatting context (carries an `INLINE_CONTEXT` table
/// such as `TextContent` and does not carry a `NO_INLINE_CONTEXT` replaced-host table such as
/// `TextInput` or a module leaf). Independent of `primary_slot` so `Link` + `TextContent` boxes work.
#[inline(always)]
pub(crate) fn row_establishes_inline_context(
    row: &NodeRow,
    inline_slots: TableSet,
    non_inline_slots: TableSet,
) -> bool {
    (row.tables.0 & inline_slots.0) != 0 && (row.tables.0 & non_inline_slots.0) == 0
}

#[inline]
fn has_inline_ancestor(
    nodes: &IndexVec<NodeIndex, NodeRow>,
    inline_slots: TableSet,
    non_inline_slots: TableSet,
    index: NodeIndex,
) -> bool {
    let mut cur = nodes[index].parent;
    let limit = nodes.len();
    let mut hops = 0usize;
    while !cur.is_null() && hops < limit {
        let p_idx = cur.node_index();
        let Some(prow) = nodes.get(p_idx) else {
            break;
        };
        if (prow.flags & LIVE) == 0 || prow.generation != cur.generation() {
            break;
        }
        if row_establishes_inline_context(prow, inline_slots, non_inline_slots) {
            return true;
        }
        cur = prow.parent;
        hops += 1;
    }
    false
}

impl Transaction<'_> {
    /// Closes the frame: refills `changes` in place (zero steady-state allocations) and clears all
    /// per-frame tracking. Removed node indices and released resources are recycled afterwards, so
    /// ids seen in this frame never alias within it.
    pub fn commit_into(self, changes: &mut ChangeSet) {
        let s = self.core.store;
        changes.clear();
        s.frame += 1;
        changes.frame = s.frame;
        let tokens_changed = s.tokens.take_dirty();
        changes.tokens_changed = tokens_changed;
        let mut any_mutation = tokens_changed
            || !s.created.is_empty()
            || !s.removed.is_empty()
            || !s.reparented.as_slice().is_empty()
            || !s.touched.as_slice().is_empty()
            || !s.pending_free.is_empty()
            || !s.resources.defined.is_empty()
            || !s.resources.released.is_empty();

        for &id in &s.created {
            let row = &mut s.nodes[id.node_index()];
            if row.flags & LIVE != 0 && row.generation == id.generation() {
                row.flags &= !CREATED;
                changes.created.push(id);
            }
        }
        s.created.clear();
        changes.removed.append(&mut s.removed);

        for &index in s.reparented.as_slice() {
            let row = &mut s.nodes[index];
            if row.flags & LIVE != 0 {
                row.flags &= !CHILDREN_DIRTY;
                changes
                    .children
                    .push(NodeId::from_index(index, row.generation));
            }
        }
        s.reparented.clear();

        for &index in s.touched.as_slice() {
            let row = &mut s.nodes[index];
            if row.flags & LIVE != 0 && row.effects != 0 {
                if row.effects & effect::REALIZE != 0 {
                    row.primary_slot = s.realization.primary_slot(row.tables);
                }
                changes
                    .touched
                    .push(NodeId::from_index(index, row.generation));
                changes.effects.push(row.effects);
            }
            row.effects = 0;
        }
        s.touched.clear();

        for (slot, col) in s.columns.iter_mut().enumerate() {
            let Some(col) = col else { continue };
            let slot = TableSlot(slot as u8);
            if col.dirty.as_slice().is_empty() && col.detached.is_empty() {
                continue;
            }
            any_mutation = true;
            let t = changes.next_table(slot);
            let dirty_len = col.dirty.as_slice().len();
            if t.nodes.capacity() < dirty_len {
                t.nodes.reserve(dirty_len);
            }
            if t.masks.capacity() < dirty_len {
                t.masks.reserve(dirty_len);
            }
            for &index in col.dirty.as_slice() {
                let node = &s.nodes[index];
                let attached = node.flags & LIVE != 0 && node.tables.contains(slot);
                let Some(row) = col.find_row(index) else {
                    continue;
                };
                let m = col.masks[row];
                col.masks[row] = 0;
                if attached && m != 0 {
                    t.nodes.push(NodeId::from_index(index, node.generation));
                    t.masks.push(m);
                }
            }
            col.dirty.clear();
            if col.detached.len() > 1 {
                col.detached.sort_unstable_by_key(|id| id.raw());
                col.detached.dedup();
            }
            for id in col.detached.drain(..) {
                let node = &s.nodes[id.node_index()];
                if node.flags & LIVE != 0
                    && node.generation == id.generation()
                    && !node.tables.contains(slot)
                {
                    t.detached.push(id);
                }
            }
            changes.pop_empty_table();
        }

        s.sync_inline_flags(changes);

        let res = &mut s.resources;
        changes
            .resources_defined
            .extend(res.defined.iter().copied().filter(|&id| res.is_live(id)));
        changes
            .resources_released
            .extend(res.released.iter().copied().filter(|&id| !res.is_live(id)));
        res.end_frame();

        for index in s.pending_free.drain(..) {
            let row = &mut s.nodes[index];
            if row.flags & LIVE == 0 && (row.flags & DEAD_MASK) == DEAD_PENDING_FREE {
                if row.generation == u8::MAX {
                    // Permanently retire slot at generation 255 to prevent 8-bit ABA wraparound.
                    row.flags = DEAD_RETIRED;
                } else {
                    row.generation += 1;
                    row.flags = DEAD_IN_FREE;
                    s.free.push_back(index);
                }
            }
        }
        if any_mutation {
            s.commit_epoch = s.commit_epoch.wrapping_add(1).max(1);
        }
    }
}

impl NodeStore {
    /// Propagates updated `INLINE` bits down from `(parent_idx, child_want)` through `inline_stack`
    /// with zero heap allocations once warm. Stops descending whenever a child already matches.
    fn drain_inline_stack(&mut self) {
        let inline_slots = self.inline_context_slots;
        let non_inline_slots = self.non_inline_context_slots;
        while let Some((parent_idx, child_want)) = self.inline_stack.pop() {
            let span = self.nodes[parent_idx].children;
            let len = span.len as usize;
            let off = span.off as usize;
            for k in 0..len {
                let cid = self.children.data()[off + k];
                let cidx = cid.node_index();
                let crow = &mut self.nodes[cidx];
                if (crow.flags & LIVE) == 0 || crow.generation != cid.generation() {
                    continue;
                }
                let was_inline = (crow.flags & INLINE) != 0;
                if was_inline != child_want {
                    if child_want {
                        crow.flags |= INLINE;
                    } else {
                        crow.flags &= !INLINE;
                    }
                    if crow.children.len > 0 {
                        let next_want = child_want
                            || row_establishes_inline_context(crow, inline_slots, non_inline_slots);
                        self.inline_stack.push((cidx, next_want));
                    }
                }
            }
        }
    }

    /// Deterministically updates `NV_NODE_ROW_FLAG_INLINE` for every node affected by `changes`
    /// (O(dirty + flipped subtree), zero steady-state allocations, bit-identical across NV02).
    pub(crate) fn sync_inline_flags(&mut self, changes: &ChangeSet) {
        let inline_slots = self.inline_context_slots;
        let non_inline_slots = self.non_inline_context_slots;
        if inline_slots.is_empty() {
            return;
        }
        self.inline_stack.clear();

        // 1. Newly created nodes: compute exact ancestor-derived `INLINE`.
        for &id in &changes.created {
            let idx = id.node_index();
            let Some(row) = self.nodes.get(idx) else {
                continue;
            };
            if (row.flags & LIVE) == 0 || row.generation != id.generation() {
                continue;
            }
            let want = has_inline_ancestor(&self.nodes, inline_slots, non_inline_slots, idx);
            let row = &mut self.nodes[idx];
            if ((row.flags & INLINE) != 0) != want {
                if want {
                    row.flags |= INLINE;
                } else {
                    row.flags &= !INLINE;
                }
                if row.children.len > 0 {
                    let child_want = want
                        || row_establishes_inline_context(row, inline_slots, non_inline_slots);
                    self.inline_stack.push((idx, child_want));
                }
            }
        }
        self.drain_inline_stack();

        // 2. Parents whose child list changed: check every direct child (covers attach/reparent).
        for &parent in &changes.children {
            let pidx = parent.node_index();
            let Some(prow) = self.nodes.get(pidx) else {
                continue;
            };
            if (prow.flags & LIVE) == 0 || prow.generation != parent.generation() {
                continue;
            }
            let self_inline =
                has_inline_ancestor(&self.nodes, inline_slots, non_inline_slots, pidx);
            let prow = &mut self.nodes[pidx];
            if self_inline {
                prow.flags |= INLINE;
            } else {
                prow.flags &= !INLINE;
            }
            if prow.children.len > 0 {
                let child_want = self_inline
                    || row_establishes_inline_context(prow, inline_slots, non_inline_slots);
                self.inline_stack.push((pidx, child_want));
            }
        }
        self.drain_inline_stack();

        // 3. Touched nodes: detached inline subtrees (`parent == NULL`) and existing parents whose
        //    `INLINE_CONTEXT` / `NO_INLINE_CONTEXT` table attachment changed without child edits.
        for &id in &changes.touched {
            let idx = id.node_index();
            let Some(row) = self.nodes.get(idx) else {
                continue;
            };
            if (row.flags & LIVE) == 0 || row.generation != id.generation() {
                continue;
            }
            if row.parent.is_null() && (row.flags & INLINE) != 0 {
                let row = &mut self.nodes[idx];
                row.flags &= !INLINE;
                if row.children.len > 0 {
                    let child_want =
                        row_establishes_inline_context(row, inline_slots, non_inline_slots);
                    self.inline_stack.push((idx, child_want));
                }
            } else if row.children.len > 0 {
                let child_want = (row.flags & INLINE) != 0
                    || row_establishes_inline_context(row, inline_slots, non_inline_slots);
                let first_cid = self.children.data()[row.children.off as usize];
                if let Some(first_row) = self.nodes.get(first_cid.node_index())
                    && (first_row.flags & LIVE) != 0
                    && ((first_row.flags & INLINE) != 0) != child_want
                {
                    self.inline_stack.push((idx, child_want));
                }
            }
        }
        self.drain_inline_stack();
    }

    /// Recomputes `INLINE` across all live nodes (called only when `set_realization_order` changes).
    pub(crate) fn recompute_all_inline_flags(&mut self) {
        let inline_slots = self.inline_context_slots;
        let non_inline_slots = self.non_inline_context_slots;
        let n = self.nodes.len();
        for i in 1..n {
            let idx = NodeIndex(i as u32);
            if (self.nodes[idx].flags & LIVE) == 0 {
                continue;
            }
            let want = !inline_slots.is_empty()
                && has_inline_ancestor(&self.nodes, inline_slots, non_inline_slots, idx);
            if want {
                self.nodes[idx].flags |= INLINE;
            } else {
                self.nodes[idx].flags &= !INLINE;
            }
        }
    }
}

/// Deduplicates a sorted `NodeId` slice in-place with zero heap allocations; returns the unique length.
#[inline]
fn dedup_sorted_node_ids(slice: &mut [NodeId]) -> usize {
    if slice.len() <= 1 {
        return slice.len();
    }
    let mut write = 1usize;
    for read in 1..slice.len() {
        if slice[read] != slice[write - 1] {
            slice[write] = slice[read];
            write += 1;
        }
    }
    write
}

impl crate::store::NodeStore {
    /// Populates `out` with zero-copy [`nativeview_abi::table::NvTableView`] entries for every
    /// `PUBLISH_TO_SCENE` table currently allocated in this store — zero heap allocations when
    /// `out` and `owners_buf` have sufficient capacity.
    ///
    /// Both `dirty_owners` (from `TableChanges::nodes`, excluding swap-remove relocations) and
    /// `detached_owners` (from `TableChanges::detached`, live nodes that no longer carry the table)
    /// are sorted by raw `NodeId` and deduplicated per table inside `owners_buf` (which must live
    /// as long as `out` is read).
    ///
    /// `detached_owners` is an idempotent teardown signal: consumers must treat detaching an owner
    /// that was never mounted as a no-op (e.g. a same-frame attach+detach on an existing live node
    /// emits `detached_owners` on a direct store or merged `ChangeSet`, whereas an `NV02` replica
    /// that never observed the transient attach emits none).
    pub fn publish_table_views(
        &self,
        changes: &ChangeSet,
        out: &mut Vec<nativeview_abi::table::NvTableView>,
        owners_buf: &mut Vec<NodeId>,
    ) {
        out.clear();
        owners_buf.clear();
        let mut ranges =
            [(TableSlot(0), 0usize, 0usize, 0usize, 0usize); nativeview_abi::table::MAX_TABLE_SLOTS];
        let mut range_len = 0usize;
        for slot in self.table_slots() {
            let Some(col) = self.columns[slot.0 as usize].as_ref() else {
                continue;
            };
            if col.desc.flags() & nativeview_abi::table::table_flags::PUBLISH_TO_SCENE == 0 {
                continue;
            }
            let dirty_start = owners_buf.len();
            if let Some(tc) = changes.table(slot) {
                for &nid in &tc.nodes {
                    if self.is_live(nid)
                        && self.has_slot(nid, slot)
                        && col.find_row(nid.node_index()).is_some()
                    {
                        owners_buf.push(nid);
                    }
                }
            }
            if owners_buf.len() - dirty_start > 1 {
                let slice = &mut owners_buf[dirty_start..];
                slice.sort_unstable_by_key(|id| id.raw());
                let unique = dedup_sorted_node_ids(slice);
                owners_buf.truncate(dirty_start + unique);
            }
            let dirty_len = owners_buf.len() - dirty_start;

            let detached_start = owners_buf.len();
            if let Some(tc) = changes.table(slot) {
                for &nid in &tc.detached {
                    if self.is_live(nid) && !self.has_slot(nid, slot) {
                        owners_buf.push(nid);
                    }
                }
            }
            if owners_buf.len() - detached_start > 1 {
                let slice = &mut owners_buf[detached_start..];
                slice.sort_unstable_by_key(|id| id.raw());
                let unique = dedup_sorted_node_ids(slice);
                owners_buf.truncate(detached_start + unique);
            }
            let detached_len = owners_buf.len() - detached_start;

            ranges[range_len] = (slot, dirty_start, dirty_len, detached_start, detached_len);
            range_len += 1;
        }

        for &(slot, dirty_start, dirty_count, detached_start, detached_count) in
            &ranges[..range_len]
        {
            // Dense tables publish no owners or row index (row = node index) and only the rows of
            // node slots that exist; the column's power-of-two growth tail belongs to no node.
            let (Some(col), Some(t)) = (
                self.columns[slot.0 as usize].as_ref(),
                self.table_storage(slot),
            ) else {
                continue;
            };
            out.push(nativeview_abi::table::NvTableView {
                key_lo: col.desc.key().lo(),
                key_hi: col.desc.key().hi(),
                slot: slot.0 as u32,
                words: col.w as u32,
                row_count: t.row_count as u32,
                dirty_count: dirty_count as u32,
                detached_count: detached_count as u32,
                row_index_dir_len: t.row_index_dir.len() as u32,
                row_index_page_count: (t.row_index_pages.len()
                    / nativeview_abi::table::NV_ROW_INDEX_PAGE_LEN as usize)
                    as u32,
                _pad0: 0,
                rows: nativeview_abi::slab_ptr(t.rows),
                owners: nativeview_abi::slab_ptr(t.owners),
                dirty_owners: nativeview_abi::slab_ptr(&owners_buf[dirty_start..dirty_start + dirty_count]),
                detached_owners: nativeview_abi::slab_ptr(
                    &owners_buf[detached_start..detached_start + detached_count],
                ),
                row_index_dir: nativeview_abi::slab_ptr(t.row_index_dir),
                row_index_pages: nativeview_abi::slab_ptr(t.row_index_pages),
            });
        }
    }
}
