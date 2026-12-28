//! Sparse per-node viewport visibility observation parameters stored lazily on [`NodeStore`].
//!
//! Avoids allocating a published `NvTable` slot for in-process Rust-only `on_visible` options
//! (`[INV:core-tables-minimal-box-set]`) while paying zero bytes per unobserved node and
//! preserving deterministic `ChangeSet::visibility_observer_dirty` invalidation on LIFO owner
//! transitions and node removal.

use nativeview_abi::hash::HashMap;
use nativeview_abi::table::effect;
use nativeview_abi::VisibilityOptions;

use crate::id::NodeId;
use crate::store::NodeStore;
use crate::tx::{touch, TxCore};

#[derive(Default)]
pub(crate) struct VisibilityObservers {
    pub(crate) entries: HashMap<NodeId, VisibilityOptions>,
    pub(crate) dirty: Vec<NodeId>,
}

impl VisibilityObservers {
    #[inline]
    pub(crate) fn mark_dirty(&mut self, id: NodeId) {
        if !self.dirty.contains(&id) {
            self.dirty.push(id);
        }
    }

    #[inline]
    pub(crate) fn remove_node(&mut self, id: NodeId) {
        if self.entries.remove(&id).is_some() {
            self.mark_dirty(id);
        }
    }

    #[inline]
    pub(crate) fn drain_dirty(&mut self, out: &mut Vec<NodeId>) {
        out.append(&mut self.dirty);
    }
}

impl NodeStore {
    /// Returns the configured [`VisibilityOptions`] for `id`, or [`VisibilityOptions::DEFAULT`]
    /// when no sparse observer override is attached.
    #[inline]
    pub fn visibility_options(&self, id: NodeId) -> VisibilityOptions {
        self.visibility_observers
            .as_deref()
            .and_then(|v| v.entries.get(&id).copied())
            .unwrap_or(VisibilityOptions::DEFAULT)
    }

    /// Returns `true` when `id` currently carries an attached sparse visibility observer entry.
    #[inline]
    pub fn has_visibility_observer(&self, id: NodeId) -> bool {
        self.visibility_observers
            .as_deref()
            .is_some_and(|v| v.entries.contains_key(&id))
    }
}

impl TxCore<'_> {
    /// Sets `id`'s sparse visibility observer options. When `force_dirty` is `false` and `opts`
    /// matches [`VisibilityOptions::DEFAULT`], any existing entry is cleared without allocating.
    /// When `force_dirty` is `true`, always records `id` in `ChangeSet::visibility_observer_dirty`
    /// so backends reset `last_visible`/`fired_once` on LIFO owner transitions.
    pub fn set_visibility_options(
        &mut self,
        id: NodeId,
        opts: VisibilityOptions,
        force_dirty: bool,
    ) {
        if !self.store.is_live(id) {
            return;
        }
        if opts.is_default_packed() && !force_dirty {
            self.clear_visibility_options(id);
            return;
        }
        let vis = self.store.visibility_observers.get_or_insert_with(Box::default);
        let prev = vis.entries.insert(id, opts);
        if force_dirty || prev != Some(opts) {
            vis.mark_dirty(id);
            let index = id.node_index();
            touch(&mut self.store.nodes[index], &mut self.store.touched, index, effect::LAYOUT);
        }
    }

    /// Clears `id`'s sparse visibility observer entry, marking `visibility_observer_dirty` when
    /// an entry was present.
    pub fn clear_visibility_options(&mut self, id: NodeId) {
        let removed = self
            .store
            .visibility_observers
            .as_deref_mut()
            .is_some_and(|v| {
                let had = v.entries.remove(&id).is_some();
                if had {
                    v.mark_dirty(id);
                }
                had
            });
        if removed && self.store.is_live(id) {
            let index = id.node_index();
            touch(&mut self.store.nodes[index], &mut self.store.touched, index, effect::LAYOUT);
        }
    }
}
