//! `NodeStore`: the single owner of every node, table row, child list, string, and resource.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::table::{MAX_TABLE_SLOTS, TableDesc, Word};

use crate::column::Column;
use crate::id::{IndexVec, NodeId, NodeIndex, ResourceId, TableSet};
mod tables;
pub(crate) mod types;

pub(crate) use crate::node::read::NodeRef;
use crate::resource::{FlatResource, ResourceStore};
use crate::row::{DirtyList, RowRef};
pub(crate) use crate::node::row::{
    ANCESTOR_MARK, CHILDREN_DIRTY, CHILD_SEEN, CREATED, DEAD_IN_FREE, DEAD_MASK,
    DEAD_PENDING_FREE, DEAD_RETIRED,
};
pub use crate::node::row::{NodeRow, CONNECTED, INLINE, LIVE};
use crate::span_pool::{SpanPool, StrArena, StrSpan};
use types::RealizationOrder;
use crate::table::{self, NvTable, TableMeta, TableSlot};
use crate::tokens::{SemanticColorBindings, SemanticColorSlot, TokenPalette, TokenTable};
use crate::wire::WireError;
use crate::wire::budget::SessionBudget;


/// The single owner of every node, table row, child list, string, and resource.
pub struct NodeStore {
    pub(crate) nodes: IndexVec<NodeIndex, NodeRow>,
    pub(crate) columns: Vec<Option<Column>>,
    pub(crate) children: SpanPool<NodeId>,
    pub(crate) text: StrArena,
    pub(crate) resources: ResourceStore,
    pub(crate) tokens: TokenTable,
    pub(crate) free: VecDeque<NodeIndex>,
    pub(crate) pending_free: Vec<NodeIndex>,
    pub(crate) touched: DirtyList,
    pub(crate) created: Vec<NodeId>,
    pub(crate) removed: Vec<NodeId>,
    pub(crate) reparented: DirtyList,
    pub(crate) scratch_stack: Vec<NodeId>,
    pub(crate) inline_stack: Vec<(NodeIndex, bool)>,
    pub(crate) connected_stack: Vec<NodeIndex>,
    pub(crate) realization: RealizationOrder,
    pub(crate) realization_mask: TableSet,
    pub(crate) stacking_context_tables: TableSet,
    pub(crate) inline_context_slots: TableSet,
    pub(crate) non_inline_context_slots: TableSet,
    pub(crate) inherits_typography_slots: TableSet,
    pub(crate) frame: u64,
    pub(crate) commit_epoch: u64,
    /// Process-unique identity of this store (and its [`ResourceStore`], which never leaves it).
    instance: u64,
}

/// Source of [`NodeStore::instance_id`]; starts at 1 so 0 means "no store".
static NEXT_STORE_INSTANCE: AtomicU64 = AtomicU64::new(1);

impl Default for NodeStore {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeStore {
    /// Creates a store holding only the root node ([`NodeId::ROOT`]).
    pub fn new() -> Self {
        let mut columns = Vec::with_capacity(MAX_TABLE_SLOTS);
        columns.resize_with(MAX_TABLE_SLOTS, || None);
        let root = NodeRow {
            generation: 0,
            primary_slot: TableSlot::NONE,
            flags: LIVE | CONNECTED | CREATED,
            ..NodeRow::default()
        };
        Self {
            nodes: IndexVec::from_vec(vec![NodeRow::default(), root]),
            columns,
            children: SpanPool::default(),
            text: StrArena::default(),
            resources: ResourceStore::default(),
            tokens: TokenTable::default(),
            free: VecDeque::new(),
            pending_free: Vec::new(),
            touched: DirtyList::default(),
            created: vec![NodeId::ROOT],
            removed: Vec::new(),
            reparented: DirtyList::default(),
            scratch_stack: Vec::new(),
            inline_stack: Vec::new(),
            connected_stack: Vec::new(),
            realization: RealizationOrder::default(),
            realization_mask: TableSet::EMPTY,
            stacking_context_tables: TableSet::EMPTY,
            inline_context_slots: TableSet::EMPTY,
            non_inline_context_slots: TableSet::EMPTY,
            inherits_typography_slots: TableSet::EMPTY,
            frame: 0,
            commit_epoch: 0,
            instance: NEXT_STORE_INSTANCE.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Process-unique, never-reused identity of this store and its resource namespace (never 0).
    /// Unlike its address it changes when a store is replaced in place (`*store =
    /// NodeStore::new()`), so consumers caching per-store state detect every switch.
    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.instance
    }

    /// Read-only view of the store-native semantic color [`TokenTable`].
    #[inline]
    pub fn tokens(&self) -> &TokenTable {
        &self.tokens
    }

    /// Returns the semantic color bindings attached to `node`, if any.
    #[inline]
    pub fn semantic_color_bindings(&self, node: NodeId) -> Option<SemanticColorBindings> {
        self.tokens.bindings(node)
    }

    /// Resolves the active [`TokenPalette`] for `node`, inheriting from the nearest ancestor
    /// scoped theme or falling back to the root (`:root`) palette in O(1) when no nested scopes
    /// are mounted. Zero heap allocations.
    #[inline]
    pub fn resolve_node_palette(&self, node: NodeId) -> Option<&TokenPalette> {
        if !self.tokens.has_scoped_nodes() {
            return self.tokens.root_palette();
        }
        let mut cur = Some(node);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(n) = cur else {
                break;
            };
            if let Some(p) = self.tokens.node_scoped_palette(n) {
                return Some(p);
            }
            cur = self.parent(n).filter(|&p| p != n);
        }
        self.tokens.root_palette()
    }

    /// Resolves `slot` against `node`'s nearest active [`TokenPalette`] with zero heap allocations.
    #[inline]
    pub fn resolve_semantic_color(
        &self,
        node: NodeId,
        slot: SemanticColorSlot,
    ) -> Option<nativeview_abi::ColorRgba> {
        if slot.is_none() {
            return None;
        }
        let palette = self.resolve_node_palette(node)?;
        slot.resolve(&palette.colors)
    }

    /// Creates an empty replica store (no root): every node, including the root, arrives through
    /// `wire::WireDecoder::apply`.
    pub fn replica() -> Self {
        let mut s = Self::new();
        s.nodes.truncate(1);
        s.created.clear();
        s
    }

    /// Fallibly pre-sizes core arenas ahead of a bulk `NV02` apply (O(1) allocs independent of `N`),
    /// bounding `node_count` by `payload_bytes / 4` and [`NodeId::MAX_INDEX`].
    pub fn reserve_for_frame0(
        &mut self,
        node_count: usize,
        payload_bytes: usize,
    ) -> Result<(), WireError> {
        let capped_nodes = node_count
            .min(payload_bytes / 4)
            .min(NodeId::MAX_INDEX as usize);
        if capped_nodes == 0 {
            return Ok(());
        }
        let target_slots = self
            .nodes
            .len()
            .saturating_add(capped_nodes)
            .saturating_add(1)
            .min(NodeId::MAX_INDEX as usize + 1);
        if self.nodes.capacity() < target_slots {
            self.nodes
                .try_reserve_exact(target_slots - self.nodes.len())
                .map_err(|_| WireError::Alloc)?;
        }
        self.reserve_aux_for_frame0(capped_nodes, payload_bytes)
    }

    /// Fallibly pre-sizes auxiliary non-slot arenas (`created`, `touched`, `reparented`,
    /// `children`, `text`) for a fresh Frame-0 bulk decode so `N` nodes use O(1) allocations.
    pub(crate) fn reserve_aux_for_frame0(
        &mut self,
        capped_nodes: usize,
        payload_bytes: usize,
    ) -> Result<(), WireError> {
        if capped_nodes == 0 {
            return Ok(());
        }
        let target_created = self.created.len().saturating_add(capped_nodes);
        if self.created.capacity() < target_created {
            self.created
                .try_reserve(target_created.saturating_sub(self.created.len()))
                .map_err(|_| WireError::Alloc)?;
        }
        self.touched.try_reserve(capped_nodes)?;
        self.reparented.try_reserve(capped_nodes)?;
        let child_target = self
            .children
            .data()
            .len()
            .saturating_add(capped_nodes.saturating_mul(2));
        self.children
            .try_reserve_data(child_target)
            .map_err(|_| WireError::Alloc)?;
        let text_add = payload_bytes.min(capped_nodes.saturating_mul(128).max(4096));
        self.text
            .try_reserve_bytes(self.text.data().len().saturating_add(text_add))
            .map_err(|_| WireError::Alloc)?;
        Ok(())
    }

    /// Actual allocated capacity of `nodes` (slots), used for capacity-exact `SessionBudget` checks.
    #[inline]
    pub(crate) fn nodes_cap(&self) -> usize {
        self.nodes.capacity()
    }

    /// Reserves `nodes` capacity for `needed` slots via `SessionBudget::bounded_target_cap`,
    /// charging actual capacity deltas (`O(log K)` incremental reallocs, bounded by `budget`).
    pub(crate) fn reserve_nodes_budgeted(
        &mut self,
        needed: usize,
        budget: &mut SessionBudget,
    ) -> Result<(), WireError> {
        let old_cap = self.nodes.capacity();
        let (target, delta_bytes) = SessionBudget::bounded_target_cap(
            old_cap,
            self.nodes.len(),
            needed,
            size_of::<NodeRow>(),
            budget.remaining(),
        )?;
        if target > old_cap {
            self.nodes
                .try_reserve_exact(target - self.nodes.len())
                .map_err(|_| WireError::Alloc)?;
            budget.charge(delta_bytes)?;
        }
        Ok(())
    }

    /// Atomically and fallibly creates `id` at its exact slot, reserving `nodes` (budgeted on wire
    /// paths) and `created` before mutating so `WireError::Budget` performs zero allocation.
    pub(crate) fn try_create_at(
        &mut self,
        id: NodeId,
        budget: Option<&mut SessionBudget>,
    ) -> Result<bool, WireError> {
        let index = id.node_index();
        if index == NodeIndex::NULL || self.nodes.get(index).is_some_and(|r| r.flags & LIVE != 0) {
            return Ok(false);
        }
        let needed = index.as_usize().checked_add(1).ok_or(WireError::Budget)?;
        if self.nodes.len() < needed {
            if let Some(budget) = budget {
                self.reserve_nodes_budgeted(needed, budget)?;
            } else if self.nodes.capacity() < needed {
                let add = needed - self.nodes.len();
                self.nodes.try_reserve(add).map_err(|_| WireError::Alloc)?;
            }
        }
        self.created.try_reserve(1).map_err(|_| WireError::Alloc)?;
        if self.nodes.len() < needed {
            self.nodes.resize(needed, NodeRow::default());
        }
        let connected_flag = if id == NodeId::ROOT { CONNECTED } else { 0 };
        self.nodes[index] = NodeRow {
            generation: id.generation(),
            primary_slot: TableSlot::NONE,
            flags: LIVE | connected_flag | CREATED,
            ..NodeRow::default()
        };
        self.created.push(id);
        Ok(true)
    }

    /// Fallibly pre-sizes an individual column for a bulk wire op (`Op::Patch` / `Op::SetStrings`).
    pub(crate) fn reserve_column_bulk(
        &mut self,
        slot: TableSlot,
        expected_rows: usize,
        max_node_index: usize,
        budget: &mut SessionBudget,
    ) -> Result<(), WireError> {
        self.column_mut(slot)
            .reserve_bulk(expected_rows, max_node_index, budget)
    }

    /// Inserts a realizing `slot` (`priority > 0`) into `self.realization` and `self.realization_mask`
    /// in `O(R)` with zero node scans.
    ///
    /// Scanning from the right (`rposition`) preserves canonical descending
    /// `(realization_priority, Reverse(TableKey))` order on default lists while guaranteeing that a
    /// lazily-installed table never jumps ahead of a higher-priority slot inside a custom
    /// [`RealizationOrder`].
    pub(crate) fn insert_realizing_slot(
        &mut self,
        slot: TableSlot,
        priority: u8,
        key: nativeview_abi::table::TableKey,
    ) {
        if priority == 0 || self.realization_mask.contains(slot) {
            return;
        }
        let rank = |s: TableSlot| -> (u8, core::cmp::Reverse<u64>) {
            if let Some(m) = self.table_meta(s) {
                (m.realization_priority(), core::cmp::Reverse(m.key().0))
            } else if let Some(d) = table::try_desc(s) {
                (d.realization_priority, core::cmp::Reverse(d.key.0))
            } else {
                (0, core::cmp::Reverse(u64::MAX))
            }
        };
        let new_rank = (priority, core::cmp::Reverse(key.0));
        let pos = self
            .realization
            .slots
            .iter()
            .rposition(|&existing| rank(existing) >= new_rank)
            .map_or(0, |i| i + 1);
        self.realization.slots.insert(pos, slot);
        self.realization_mask.insert(slot);
    }

    /// Installs the backend's ordered realization priority list used to derive
    /// `NodeRow::primary_slot` at commit, merging any already-installed declarative realizing
    /// columns (`realization_priority > 0`) not explicitly listed in `order`.
    pub fn set_realization_order(&mut self, order: RealizationOrder) {
        self.realization_mask = TableSet(order.slots.iter().fold(0u128, |m, &s| m | s.bit()));
        for &slot in &order.slots {
            if let Some(d) = table::try_desc(slot) {
                if (d.flags & nativeview_abi::table::table_flags::INLINE_CONTEXT) != 0 {
                    self.inline_context_slots.insert(slot);
                }
                if (d.flags & nativeview_abi::table::table_flags::NO_INLINE_CONTEXT) != 0 {
                    self.non_inline_context_slots.insert(slot);
                }
                if (d.flags & nativeview_abi::table::table_flags::INHERITS_TYPOGRAPHY) != 0 {
                    self.inherits_typography_slots.insert(slot);
                }
            }
        }
        self.realization = order;
        let mut installed = [(TableSlot(0), 0u8, nativeview_abi::Key64(0)); MAX_TABLE_SLOTS];
        let mut installed_len = 0usize;
        for (i, col) in self.columns.iter().enumerate() {
            if let Some(col) = col {
                let p = col.desc.realization_priority();
                if p > 0 {
                    installed[installed_len] = (TableSlot(i as u8), p, col.desc.key());
                    installed_len += 1;
                }
            }
        }
        for &(slot, priority, key) in &installed[..installed_len] {
            self.insert_realizing_slot(slot, priority, key);
        }
        let n = self.nodes.len();
        for i in 1..n {
            let row = &mut self.nodes[NodeIndex(i as u32)];
            if row.flags & LIVE != 0 {
                row.primary_slot = self.realization.primary_slot(row.tables);
            }
        }
        self.recompute_all_inline_flags();
    }

    /// Frames committed so far.
    #[inline]
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Monotonic commit epoch bumped on every `Transaction::commit_into`.
    #[inline]
    pub fn commit_epoch(&self) -> u64 {
        self.commit_epoch
    }

    /// Bitset of installed tables whose `table_flags::STACKING_CONTEXT` bit is set.
    #[inline(always)]
    pub fn stacking_context_tables(&self) -> TableSet {
        self.stacking_context_tables
    }

    /// Bitset of installed tables whose `table_flags::INHERITS_TYPOGRAPHY` bit is set.
    #[inline(always)]
    pub fn inherits_typography_slots(&self) -> TableSet {
        self.inherits_typography_slots
    }

    /// Attached table bitset of live node `id` (`TableSet::EMPTY` when dead).
    #[inline(always)]
    pub fn node_tables(&self, id: NodeId) -> TableSet {
        self.node(id).map_or(TableSet::EMPTY, |r| r.tables)
    }

    /// Returns `true` if `id` refers to a currently live node with matching generation.
    #[inline(always)]
    pub fn is_live(&self, id: NodeId) -> bool {
        self.nodes
            .get(id.node_index())
            .is_some_and(|r| r.flags & LIVE != 0 && r.generation == id.generation())
    }

    /// `true` when `id` is live and connected to [`NodeId::ROOT`].
    #[inline(always)]
    pub fn is_connected(&self, id: NodeId) -> bool {
        self.nodes.get(id.node_index()).is_some_and(|r| {
            (r.flags & (LIVE | CONNECTED)) == (LIVE | CONNECTED)
                && r.generation == id.generation()
        })
    }


    /// Validates `id` once (bounds + `LIVE` + generation) and returns a zero-cost [`NodeRef`].
    #[inline(always)]
    pub fn get(&self, id: NodeId) -> Option<NodeRef<'_>> {
        let idx = id.node_index();
        let r = self.nodes.get(idx)?;
        if r.flags & LIVE != 0 && r.generation == id.generation() {
            Some(NodeRef::new_unchecked(self, idx))
        } else {
            None
        }
    }

    /// Hot record of a live node.
    #[inline(always)]
    pub fn node(&self, id: NodeId) -> Option<&NodeRow> {
        self.nodes
            .get(id.node_index())
            .filter(|r| r.flags & LIVE != 0 && r.generation == id.generation())
    }

    /// Live `NodeId` currently occupying `index` (`None` if free).
    #[inline]
    pub fn id_at(&self, index: usize) -> Option<NodeId> {
        let idx = NodeIndex(index as u32);
        let r = self.nodes.get(idx)?;
        (r.flags & LIVE != 0).then(|| NodeId::from_index(idx, r.generation))
    }

    /// Number of node slots (including the null slot `0` and free slots).
    #[inline]
    pub fn capacity(&self) -> usize {
        self.nodes.len()
    }

    /// Dense contiguous slice of all [`NodeRow`] slots (slot 0 is reserved null; live nodes live
    /// in `1..capacity()` with `flags & LIVE != 0`). Published zero-copy in `NvSceneView`.
    #[inline]
    pub fn node_rows(&self) -> &[NodeRow] {
        self.nodes.as_slice()
    }

    /// Iterates every live node id.
    pub fn live_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        (1..self.nodes.len()).filter_map(|i| self.id_at(i))
    }

    /// Returns the parent of live node `id`, or `None` if `id` is root, detached, or dead.
    #[inline]
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(NodeRef::parent)
    }

    /// Returns the ordered child slice of live node `id` (empty if dead or childless).
    #[inline]
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        self.get(id).map_or(&[], NodeRef::children)
    }

    /// Returns the highest-priority realizing [`TableSlot`] of `id` (or [`TableSlot::NONE`]).
    #[inline]
    pub fn primary_slot(&self, id: NodeId) -> TableSlot {
        self.get(id).map_or(TableSlot::NONE, NodeRef::primary_slot)
    }

    /// `true` when `id` is live and carries `NV_NODE_ROW_FLAG_INLINE` (descendant of a paragraph root).
    #[inline(always)]
    pub fn is_inline(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(NodeRef::is_inline)
    }

    /// Bitset of table slots installed in this store that carry `table_flags::INLINE_CONTEXT`.
    #[inline(always)]
    pub fn inline_context_slots(&self) -> TableSet {
        self.inline_context_slots
    }

    /// `true` when live non-inline node `id` establishes an inline formatting context (paragraph root).
    #[inline(always)]
    pub fn is_inline_context_root(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(|n| {
            let r = n.raw_row();
            (r.flags & INLINE) == 0
                && crate::commit::row_establishes_inline_context(
                    r,
                    self.inline_context_slots,
                    self.non_inline_context_slots,
                )
        })
    }

    /// Returns `true` if live node `id` has table `T` attached.
    #[inline(always)]
    pub fn has<T: NvTable>(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(NodeRef::has::<T>)
    }

    /// Returns `true` if live node `id` has table `slot` attached.
    #[inline(always)]
    pub fn has_slot(&self, id: NodeId, slot: TableSlot) -> bool {
        self.get(id).is_some_and(|n| n.has_slot(slot))
    }

    /// Raw words of `slot`'s row on `id`, if attached.
    #[inline]
    pub fn words(&self, id: NodeId, slot: TableSlot) -> Option<&[Word]> {
        self.get(id)?.words(slot)
    }

    /// Typed row of `T` on `id`, if attached.
    #[inline]
    pub fn try_row<T: NvTable>(&self, id: NodeId) -> Option<T::Ref<'_>> {
        self.get(id)?.try_row::<T>()
    }

    /// Typed row of `T` on `id`, or the table defaults when not attached.
    #[inline]
    pub fn row<T: NvTable>(&self, id: NodeId) -> T::Ref<'_> {
        self.get(id).map_or_else(
            || T::from_row_ref(RowRef::new(T::DESC.defaults, &self.text, T::DESC.str_words)),
            NodeRef::row::<T>,
        )
    }

    /// Zero-copy typed reader over a caller-owned word buffer (e.g. a stack `[Word; N]` overlaid
    /// with a [`crate::RowPatchView`]). Requires `T` to contain no string words (`T::DESC.str_words == 0`)
    /// so caller-synthesized words can never index out of `StrArena`.
    #[inline]
    pub fn row_from_words<'a, T: NvTable>(&'a self, words: &'a [Word]) -> T::Ref<'a> {
        assert!(
            T::DESC.str_words == 0 && words.len() >= T::DESC.words(),
            "row_from_words requires a string-free table and >= {} words",
            T::DESC.words()
        );
        T::from_row_ref(RowRef::new(words, &self.text, 0))
    }

    /// Copies the raw words of `T` on `id` (or `T::DESC.defaults` if unattached) into `out`.
    #[inline]
    pub fn copy_row_words<T: NvTable>(&self, id: NodeId, out: &mut [Word]) {
        let n = T::DESC.words();
        debug_assert!(out.len() >= n);
        let src = self
            .get(id)
            .and_then(|nr| nr.words(T::slot()))
            .unwrap_or(T::DESC.defaults);
        out[..n].copy_from_slice(&src[..n]);
    }

    /// Checked UTF-8 text lookup for a detached [`StrSpan`] (`None` if stale or invalid UTF-8).
    #[inline]
    pub fn try_text(&self, span: StrSpan) -> Option<&str> {
        self.text.try_str(span)
    }

    /// Checked UTF-8 text lookup for a detached [`StrSpan`] (prefer direct `row.<field>()` getters
    /// for O(1) unchecked `&str` reads tied to the store borrow).
    #[inline]
    pub fn text(&self, span: StrSpan) -> &str {
        self.text.str(span)
    }

    #[inline(always)]
    pub(crate) fn text_arena(&self) -> &StrArena {
        &self.text
    }

    /// The contiguous UTF-8 text slab (published as `NvSceneView::text_slab`).
    #[inline]
    pub fn text_slab(&self) -> &[u8] {
        self.text.data()
    }

    /// The contiguous child id slab (published as `NvSceneView::children_slab`).
    #[inline]
    pub fn children_slab(&self) -> &[NodeId] {
        self.children.data()
    }

    /// Returns a shared reference to the store's deduplicated [`ResourceStore`].
    #[inline]
    pub fn resources(&self) -> &ResourceStore {
        &self.resources
    }

    /// Resolves a zero-copy typed view over flat resource `id`, if live and matching `R`.
    #[inline]
    pub fn resource<R: FlatResource>(&self, id: ResourceId) -> Option<R::View<'_>> {
        self.resources.get::<R>(id)
    }

    /// Descriptor of a compiled/static table slot used in this store.
    #[inline]
    pub fn table_desc(&self, slot: TableSlot) -> Option<&'static TableDesc> {
        self.columns[slot.0 as usize]
            .as_ref()
            .and_then(|c| c.desc.as_static())
    }

    /// Canonical [`nativeview_abi::table::TableKey`] of any installed table (static or wire-declared).
    #[inline]
    pub fn table_key(&self, slot: TableSlot) -> Option<nativeview_abi::table::TableKey> {
        self.table_meta(slot).map(TableMeta::key)
    }

    /// Internal metadata for either a static or wire-declared dynamic column in this store.
    #[inline]
    pub(crate) fn table_meta(&self, slot: TableSlot) -> Option<&TableMeta> {
        self.columns[slot.0 as usize].as_ref().map(|c| &c.desc)
    }

    pub(crate) fn column_mut(&mut self, slot: TableSlot) -> &mut Column {
        let slot_idx = slot.0 as usize;
        if self.columns[slot_idx].is_none() {
            assert!(
                slot_idx < table::MAX_STATIC_TABLE_SLOTS,
                "cannot lazily allocate static column in dynamic slot {}",
                slot.0
            );
            let d = table::desc(slot);
            if (d.flags & nativeview_abi::table::table_flags::STACKING_CONTEXT) != 0 {
                self.stacking_context_tables.insert(slot);
            }
            if (d.flags & nativeview_abi::table::table_flags::INLINE_CONTEXT) != 0 {
                self.inline_context_slots.insert(slot);
            }
            if (d.flags & nativeview_abi::table::table_flags::NO_INLINE_CONTEXT) != 0 {
                self.non_inline_context_slots.insert(slot);
            }
            if (d.flags & nativeview_abi::table::table_flags::INHERITS_TYPOGRAPHY) != 0 {
                self.inherits_typography_slots.insert(slot);
            }
            self.columns[slot_idx] = Some(Column::new(TableMeta::Static(d)));
            // Column was just created empty, so zero live nodes can carry `slot`.
            self.insert_realizing_slot(slot, d.realization_priority, d.key);
        }
        self.columns[slot_idx]
            .as_mut()
            .expect("column initialized above")
    }

    #[inline]
    pub(crate) fn column_mut_typed<T: NvTable>(&mut self, slot: TableSlot) -> &mut Column {
        let col = self.column_mut(slot);
        debug_assert_eq!(
            col.desc.key(),
            T::DESC.key,
            "table slot {} key mismatch for `{}`",
            slot.0,
            T::DESC.name
        );
        col
    }
}
