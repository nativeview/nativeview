//! Frame close: drains per-frame tracking into a reusable [`ChangeSet`], derives host classes,
//! and recycles removed node / resource slots at the frame boundary.

use nativeview_abi::table::effect;

use crate::changes::ChangeSet;
use crate::column::Column;
use crate::id::{IndexVec, NodeId, NodeIndex, TableSet};
use crate::store::{
    InlineBoxRule, InlineRules, NodeRow, NodeStore, CHILDREN_DIRTY, CREATED, DEAD_IN_FREE,
    DEAD_MASK, DEAD_PENDING_FREE, DEAD_RETIRED, INLINE, LIVE, MOVED,
};
use crate::table::TableSlot;
use crate::tx::Transaction;

/// Exact `INLINE` of `index`: some ancestor establishes an inline formatting context and neither
/// the node nor any ancestor below that context root is out of flow or an inline-level widget box.
#[inline]
fn has_inline_ancestor(
    nodes: &IndexVec<NodeIndex, NodeRow>,
    columns: &[Option<Column>],
    rules: &InlineRules,
    index: NodeIndex,
) -> bool {
    let ib_rule = InlineBoxRule::load();
    if rules.is_out_of_flow(&nodes[index])
        || ib_rule.is_some_and(|r| r.matches(columns, &nodes[index], index))
    {
        return false;
    }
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
        if rules.establishes(prow) {
            return true;
        }
        if rules.is_out_of_flow(prow)
            || ib_rule.is_some_and(|r| r.matches(columns, prow, p_idx))
        {
            return false;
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
        {
            let nodes = &s.nodes;
            s.tokens.drain_dirty_bindings(
                |id| {
                    nodes.get(id.node_index()).is_some_and(|r| {
                        (r.flags & LIVE) != 0 && r.generation == id.generation()
                    })
                },
                &mut changes.token_bindings_dirty,
            );
        }
        if let Some(vis) = s.visibility_observers.as_deref_mut() {
            vis.drain_dirty(&mut changes.visibility_observer_dirty);
        }
        changes.suppress_transitions = std::mem::take(&mut s.suppress_transitions);
        let next_epoch = s.commit_epoch.wrapping_add(1).max(1);
        let has_structural = !s.created.is_empty()
            || !s.removed.is_empty()
            || !s.reparented.as_slice().is_empty();
        if has_structural {
            s.structure_epoch = next_epoch;
        }
        let mut any_mutation = tokens_changed
            || !changes.token_bindings_dirty.is_empty()
            || !changes.visibility_observer_dirty.is_empty()
            || has_structural
            || !s.touched.as_slice().is_empty()
            || !s.pending_free.is_empty()
            || !s.resources.defined.is_empty()
            || !s.resources.released.is_empty()
            || s.resources.redefined_live;

        for &id in &s.created {
            let row = &mut s.nodes[id.node_index()];
            if row.flags & LIVE != 0 && row.generation == id.generation() {
                row.flags &= !CREATED;
                changes.created.push(id);
            }
        }
        s.created.clear();
        changes.removed.append(&mut s.removed);
        for id in s.moved.drain(..) {
            let row = &mut s.nodes[id.node_index()];
            if row.flags & LIVE != 0 && row.generation == id.generation() {
                row.flags &= !MOVED;
                changes.moved.push(id);
            }
        }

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
            let had_attach = std::mem::take(&mut col.attached_this_frame);
            let detached_this_frame = std::mem::take(&mut col.detached_this_frame);
            let written_words = std::mem::take(&mut col.written_words_this_frame);
            if !had_attach
                && !detached_this_frame
                && written_words == 0
                && col.dirty.as_slice().is_empty()
                && col.detached.is_empty()
            {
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
            let had_detach = !t.detached.is_empty() || detached_this_frame;
            if had_attach || had_detach {
                col.attach_epoch = next_epoch;
                if s.stacking_context_tables.contains(slot) {
                    s.stacking_context_tables_epoch = next_epoch;
                }
            }
            if had_detach {
                col.detach_epoch = next_epoch;
            }
            if had_attach || had_detach || written_words != 0 {
                col.epoch = next_epoch;
            }
            let mut wmask = written_words;
            while wmask != 0 {
                let w = wmask.trailing_zeros() as usize;
                col.word_epochs[w] = next_epoch;
                wmask &= wmask - 1;
            }
            changes.pop_empty_table();
        }

        if s.sync_inline_flags(changes) {
            s.structure_epoch = next_epoch;
            any_mutation = true;
        }

        let mut ephemeral_defined = false;
        let res = &mut s.resources;
        let redefined_live = std::mem::take(&mut res.redefined_live);
        for &id in &res.defined {
            if res.is_live(id) {
                changes.resources_defined.push(id);
                if res.is_ephemeral(id) {
                    ephemeral_defined = true;
                }
            }
        }
        changes
            .resources_released
            .extend(res.released.iter().copied().filter(|&id| !res.is_live(id)));
        res.end_frame();
        if ephemeral_defined || redefined_live {
            s.ephemeral_resource_epoch = next_epoch;
        }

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
            s.commit_epoch = next_epoch;
        }
    }
}

impl NodeStore {
    /// Sets the exact ancestor-derived `INLINE` of `idx`; returns `true` when it flipped and
    /// queues its children.
    fn resync_own_inline(&mut self, idx: NodeIndex) -> bool {
        let rules = self.inline_rules;
        let want = has_inline_ancestor(&self.nodes, &self.columns, &rules, idx);
        let row = &mut self.nodes[idx];
        if ((row.flags & INLINE) != 0) == want {
            return false;
        }
        if want {
            row.flags |= INLINE;
        } else {
            row.flags &= !INLINE;
        }
        if row.children.len > 0 {
            self.inline_stack.push((idx, rules.child_want(row, want)));
        }
        true
    }

    /// Propagates updated `INLINE` bits down from `(parent_idx, child_want)` through `inline_stack`
    /// with zero heap allocations once warm. Stops descending whenever a child already matches.
    /// Returns `true` when at least one descendant's `INLINE` bit flipped.
    fn drain_inline_stack(&mut self) -> bool {
        let rules = self.inline_rules;
        let mut flipped = false;
        while let Some((parent_idx, parent_want)) = self.inline_stack.pop() {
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
                let want = rules.want(&self.columns, crow, cidx, parent_want);
                if was_inline != want {
                    flipped = true;
                    if want {
                        crow.flags |= INLINE;
                    } else {
                        crow.flags &= !INLINE;
                    }
                    if crow.children.len > 0 {
                        self.inline_stack.push((cidx, rules.child_want(crow, want)));
                    }
                }
            }
        }
        flipped
    }

    /// Deterministically updates `NV_NODE_ROW_FLAG_INLINE` for every node affected by `changes`
    /// (O(dirty + flipped subtree), zero steady-state allocations, bit-identical across NV02).
    /// Returns `true` when any live node's `INLINE` flag flipped.
    pub(crate) fn sync_inline_flags(&mut self, changes: &ChangeSet) -> bool {
        let rules = self.inline_rules;
        if !rules.is_active() {
            return false;
        }
        self.inline_stack.clear();
        let mut any_flipped = false;

        // 1. Newly created nodes: compute exact ancestor-derived `INLINE`.
        for &id in &changes.created {
            let idx = id.node_index();
            let Some(row) = self.nodes.get(idx) else {
                continue;
            };
            if (row.flags & LIVE) == 0 || row.generation != id.generation() {
                continue;
            }
            any_flipped |= self.resync_own_inline(idx);
        }
        any_flipped |= self.drain_inline_stack();

        // 2. Parents whose child list changed: check every direct child (covers attach/reparent).
        for &parent in &changes.children {
            let pidx = parent.node_index();
            let Some(prow) = self.nodes.get(pidx) else {
                continue;
            };
            if (prow.flags & LIVE) == 0 || prow.generation != parent.generation() {
                continue;
            }
            let self_inline = has_inline_ancestor(&self.nodes, &self.columns, &rules, pidx);
            let prow = &mut self.nodes[pidx];
            if ((prow.flags & INLINE) != 0) != self_inline {
                any_flipped = true;
            }
            if self_inline {
                prow.flags |= INLINE;
            } else {
                prow.flags &= !INLINE;
            }
            if prow.children.len > 0 {
                self.inline_stack.push((pidx, rules.child_want(prow, self_inline)));
            }
        }
        any_flipped |= self.drain_inline_stack();

        // 3. Nodes that attached / detached (or changed) an `OUT_OF_FLOW` table: their own `INLINE`
        //    flips without any child-list edit.
        let oof = rules.out_of_flow_slots();
        if !oof.is_empty() {
            for t in changes.tables().iter().filter(|t| oof.contains(t.slot)) {
                for &id in t.nodes.iter().chain(&t.detached) {
                    let idx = id.node_index();
                    if self
                        .nodes
                        .get(idx)
                        .is_some_and(|r| (r.flags & LIVE) != 0 && r.generation == id.generation())
                    {
                        any_flipped |= self.resync_own_inline(idx);
                    }
                }
            }
            any_flipped |= self.drain_inline_stack();
        }

        // 3b. Nodes whose inline-box classification field (e.g. `Layout::display`) changed:
        //     flipping to/from `Display::InlineBlock | InlineFlex` moves the node between inline
        //     run and inline-level embedded widget box without a child-list edit.
        if let Some(ib_rule) = InlineBoxRule::load() {
            let word_bit = 1u32 << ib_rule.word;
            if let Some(t) = changes.table(ib_rule.slot) {
                for (&id, &m) in t.nodes.iter().zip(&t.masks) {
                    if (m & word_bit) == 0 {
                        continue;
                    }
                    let idx = id.node_index();
                    if self
                        .nodes
                        .get(idx)
                        .is_some_and(|r| (r.flags & LIVE) != 0 && r.generation == id.generation())
                    {
                        any_flipped |= self.resync_own_inline(idx);
                    }
                }
                for &id in &t.detached {
                    let idx = id.node_index();
                    if self
                        .nodes
                        .get(idx)
                        .is_some_and(|r| (r.flags & LIVE) != 0 && r.generation == id.generation())
                    {
                        any_flipped |= self.resync_own_inline(idx);
                    }
                }
                any_flipped |= self.drain_inline_stack();
            }
        }

        // 4. Touched nodes that detached as inline subtrees (`parent == NULL`): O(1) each.
        for &id in &changes.touched {
            let idx = id.node_index();
            let Some(row) = self.nodes.get(idx) else {
                continue;
            };
            if (row.flags & LIVE) == 0
                || row.generation != id.generation()
                || !row.parent.is_null()
                || (row.flags & INLINE) == 0
            {
                continue;
            }
            let row = &mut self.nodes[idx];
            row.flags &= !INLINE;
            any_flipped = true;
            if row.children.len > 0 {
                self.inline_stack.push((idx, rules.child_want(row, false)));
            }
        }
        any_flipped |= self.drain_inline_stack();

        // 5. Parents whose `INLINE_CONTEXT` / `NO_INLINE_CONTEXT` table attachment changed
        //    without child edits; touches of unrelated tables (`Scroll`, `Visual`, ...) never
        //    reach here. Every child is checked (not just the first): an `OUT_OF_FLOW` first child
        //    never reflects what its in-flow siblings want. `drain_inline_stack` stops at
        //    matching children, so this costs one pass over the direct children.
        let ctx = TableSet(rules.context_slots().0 | rules.no_context_slots().0);
        for t in changes.tables().iter().filter(|t| ctx.contains(t.slot)) {
            for &id in t.nodes.iter().chain(&t.detached) {
                let idx = id.node_index();
                let Some(row) = self.nodes.get(idx) else {
                    continue;
                };
                if (row.flags & LIVE) == 0 || row.generation != id.generation() {
                    continue;
                }
                if row.children.len > 0 {
                    self.inline_stack
                        .push((idx, rules.child_want(row, (row.flags & INLINE) != 0)));
                }
            }
        }
        any_flipped |= self.drain_inline_stack();
        any_flipped
    }

    /// Recomputes `INLINE` across all live nodes (called only when `set_realization_order` changes).
    pub(crate) fn recompute_all_inline_flags(&mut self) {
        let rules = self.inline_rules;
        let n = self.nodes.len();
        let mut flipped = false;
        for i in 1..n {
            let idx = NodeIndex(i as u32);
            if (self.nodes[idx].flags & LIVE) == 0 {
                continue;
            }
            let want = rules.is_active()
                && has_inline_ancestor(&self.nodes, &self.columns, &rules, idx);
            if ((self.nodes[idx].flags & INLINE) != 0) != want {
                flipped = true;
            }
            if want {
                self.nodes[idx].flags |= INLINE;
            } else {
                self.nodes[idx].flags &= !INLINE;
            }
        }
        if flipped {
            self.commit_epoch = self.commit_epoch.wrapping_add(1).max(1);
            self.structure_epoch = self.commit_epoch;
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
