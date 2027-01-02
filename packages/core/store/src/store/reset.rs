//! Replica store construction and in-place keyframe reset.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;

use nativeview_abi::table::MAX_TABLE_SLOTS;

use crate::id::{IndexVec, NodeIndex, TableSet};
use crate::node::row::NodeRow;
use crate::tokens::TokenTable;

use super::types::RealizationOrder;
use super::{InlineRules, NodeStore, NEXT_STORE_INSTANCE};

/// Maximum `nodes` slot capacity retained across an in-place replica reset (`16_384` slots,
/// well inside `SessionBudget`'s 16 MiB base allowance).
const MAX_KEEP_REPLICA_NODES: usize = 16_384;
/// Maximum retained `children` slab elements (`1 << 18` × 4 B = 1 MiB).
const MAX_KEEP_REPLICA_CHILDREN: usize = 1 << 18;
/// Maximum retained `text` slab bytes (`4 MiB`).
const MAX_KEEP_REPLICA_TEXT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum retained `ResourceStore::entries` slots (`16_384` × ~64 B ≈ 1 MiB, well inside
/// `SessionBudget`'s 16 MiB base allowance and accounted for by `WireDecoder::apply`).
const MAX_KEEP_REPLICA_RESOURCE_ENTRIES: usize = 16_384;
/// Maximum retained `ResourceStore::words` (`1 << 20` × 4 B = 4 MiB).
const MAX_KEEP_REPLICA_RESOURCE_WORDS: usize = 1 << 20;
/// Maximum retained `ResourceStore::children` (`1 << 18` × 4 B = 1 MiB).
const MAX_KEEP_REPLICA_RESOURCE_CHILDREN: usize = 1 << 18;
/// Maximum retained capacity for non-slab bookkeeping/scratch buffers across replica resets.
const MAX_KEEP_REPLICA_SCRATCH: usize = 4_096;

/// Empties `v` and gives its memory back if it holds more than `max_keep` slots.
#[inline]
pub(crate) fn clear_vec_bounded<T>(v: &mut Vec<T>, max_keep: usize) {
    v.clear();
    if v.capacity() > max_keep {
        v.shrink_to_fit();
    }
}

impl NodeStore {
    /// Creates an empty replica store (no root): every node, including the root, arrives through
    /// `wire::WireDecoder::apply`.
    pub fn replica() -> Self {
        let mut s = Self::new();
        s.nodes.truncate(1);
        s.created.clear();
        s
    }

    /// Resets this store in place to the empty replica state (equivalent to [`Self::replica`]),
    /// bumping [`Self::instance_id`] and slab epochs while retaining bounded backing slab
    /// capacities (`nodes`, `children`, `text`, `resources.{entries,words,children}`) and
    /// capping post-spike bookkeeping/scratch buffers.
    pub fn reset_replica(&mut self) {
        if self.nodes.capacity() > MAX_KEEP_REPLICA_NODES {
            self.nodes = IndexVec::from_vec(vec![NodeRow::default()]);
        } else {
            self.nodes.truncate(1);
            if self.nodes.is_empty() {
                self.nodes.push(NodeRow::default());
            } else {
                self.nodes[NodeIndex::NULL] = NodeRow::default();
            }
        }
        for col in &mut self.columns {
            *col = None;
        }
        if self.columns.len() != MAX_TABLE_SLOTS {
            self.columns.resize_with(MAX_TABLE_SLOTS, || None);
        }
        self.children.clear_keep_capacity(MAX_KEEP_REPLICA_CHILDREN);
        self.text.clear_keep_capacity(MAX_KEEP_REPLICA_TEXT_BYTES);
        self.resources.clear_keep_capacity(
            MAX_KEEP_REPLICA_RESOURCE_ENTRIES,
            MAX_KEEP_REPLICA_RESOURCE_WORDS,
            MAX_KEEP_REPLICA_RESOURCE_CHILDREN,
        );
        self.tokens = TokenTable::default();
        if self.free.capacity() > MAX_KEEP_REPLICA_SCRATCH {
            self.free = VecDeque::new();
        } else {
            self.free.clear();
        }
        clear_vec_bounded(&mut self.pending_free, MAX_KEEP_REPLICA_SCRATCH);
        self.touched.clear_bounded(MAX_KEEP_REPLICA_SCRATCH);
        clear_vec_bounded(&mut self.created, MAX_KEEP_REPLICA_SCRATCH);
        clear_vec_bounded(&mut self.removed, MAX_KEEP_REPLICA_SCRATCH);
        self.reparented.clear_bounded(MAX_KEEP_REPLICA_SCRATCH);
        self.moved.clear();
        clear_vec_bounded(&mut self.scratch_stack, MAX_KEEP_REPLICA_SCRATCH);
        clear_vec_bounded(&mut self.inline_stack, MAX_KEEP_REPLICA_SCRATCH);
        clear_vec_bounded(&mut self.connected_stack, MAX_KEEP_REPLICA_SCRATCH);
        self.realization = RealizationOrder::default();
        self.realization_mask = TableSet::EMPTY;
        self.stacking_context_tables = TableSet::EMPTY;
        self.inline_rules = InlineRules::default();
        self.inherits_typography_slots = TableSet::EMPTY;
        self.frame = 0;
        self.commit_epoch = 0;
        self.structure_epoch = 0;
        self.stacking_context_tables_epoch = 0;
        self.ephemeral_resource_epoch = 0;
        self.suppress_transitions = false;
        self.visibility_observers = None;
        #[cfg(feature = "origins")]
        {
            self.origins = Default::default();
        }
        self.instance = NEXT_STORE_INSTANCE.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::TextRes;
    use crate::span_pool::StrSpan;

    #[test]
    fn reset_replica_keeps_slab_addresses_and_bumps_epochs_and_instance_id() {
        let mut store = NodeStore::replica();
        let _ = store.text.replace_str(StrSpan::EMPTY, "Hello NV");
        let rid = store
            .resources
            .try_intern_with::<TextRes>(|w| TextRes::write_str(w, "Inter"))
            .expect("intern TextRes");
        assert!(store.resources.is_live(rid));

        let text_ptr_before = store.text_slab().as_ptr();
        let words_ptr_before = store.resources().word_slab().as_ptr();
        let instance_before = store.instance_id();
        let text_epoch_before = store.text_slab_epoch();

        store.reset_replica();

        assert_ne!(store.instance_id(), instance_before);
        assert!(store.text_slab_epoch() > text_epoch_before);
        assert_eq!(store.frame(), 0);
        assert_eq!(store.stats().live_nodes, 0);
        assert_eq!(store.resources().live(), 0);
        assert!(store.table_slots().next().is_none());

        let _ = store.text.replace_str(StrSpan::EMPTY, "HelloAaV");
        let _ = store
            .resources
            .try_intern_with::<TextRes>(|w| TextRes::write_str(w, "Inter"))
            .expect("re-intern TextRes");

        assert_eq!(
            store.text_slab().as_ptr(),
            text_ptr_before,
            "reset_replica must preserve text slab address across steady-state keyframes"
        );
        assert_eq!(
            store.resources().word_slab().as_ptr(),
            words_ptr_before,
            "reset_replica must preserve resource word slab address across steady-state keyframes"
        );
    }

    #[test]
    fn reset_replica_shrinks_post_spike_entries_and_scratch_while_preserving_steady_slabs() {
        let mut store = NodeStore::replica();
        // Simulate a spike frame exceeding `MAX_KEEP_REPLICA_RESOURCE_ENTRIES` and scratch caps.
        let spike_entries = MAX_KEEP_REPLICA_RESOURCE_ENTRIES + 512;
        let spike_scratch = MAX_KEEP_REPLICA_SCRATCH + 512;
        for i in 0..spike_entries {
            let label = format!("font-{i}");
            let rid = store
                .resources
                .try_intern_with::<TextRes>(|w| TextRes::write_str(w, &label))
                .expect("intern spike TextRes");
            store.resources.release(rid);
        }
        store.created.reserve(spike_scratch);
        store.removed.reserve(spike_scratch);
        store.free.reserve(spike_scratch);
        store.scratch_stack.reserve(spike_scratch);
        let _ = store.touched.try_reserve(spike_scratch);
        assert!(store.resources.entries_cap() > MAX_KEEP_REPLICA_RESOURCE_ENTRIES);
        assert!(store.created.capacity() > MAX_KEEP_REPLICA_SCRATCH);
        assert!(store.touched.buf_len() > MAX_KEEP_REPLICA_SCRATCH);

        store.reset_replica();

        assert!(
            store.resources.entries_cap() <= MAX_KEEP_REPLICA_RESOURCE_ENTRIES,
            "entries_cap must shrink after spike: {}",
            store.resources.entries_cap()
        );
        assert!(store.created.capacity() <= MAX_KEEP_REPLICA_SCRATCH);
        assert!(store.removed.capacity() <= MAX_KEEP_REPLICA_SCRATCH);
        assert!(store.free.capacity() <= MAX_KEEP_REPLICA_SCRATCH);
        assert!(store.scratch_stack.capacity() <= MAX_KEEP_REPLICA_SCRATCH);
        assert!(store.touched.buf_len() <= MAX_KEEP_REPLICA_SCRATCH);

        // Steady-state frames after spike recovery still preserve hot slab addresses.
        let _ = store.text.replace_str(StrSpan::EMPTY, "Steady");
        let _ = store
            .resources
            .try_intern_with::<TextRes>(|w| TextRes::write_str(w, "Inter"))
            .expect("steady intern");
        let text_ptr = store.text_slab().as_ptr();
        let words_ptr = store.resources().word_slab().as_ptr();
        store.reset_replica();
        let _ = store.text.replace_str(StrSpan::EMPTY, "Steady2");
        let _ = store
            .resources
            .try_intern_with::<TextRes>(|w| TextRes::write_str(w, "Inter"))
            .expect("steady re-intern");
        assert_eq!(store.text_slab().as_ptr(), text_ptr);
        assert_eq!(store.resources().word_slab().as_ptr(), words_ptr);
    }
}
