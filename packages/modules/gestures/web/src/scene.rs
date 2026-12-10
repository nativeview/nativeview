//! [`GestureScene`]: the replica `NodeStore` the shared [`GestureEngineState`] reads on the Web.
//!
//! The engine reads `nv.gesture` rows and walks parent links through a `NodeStore`
//! ([`GestureHost::store`]), but a DOM listener never holds the app's store. The replica holds
//! only the gesture nodes, under their real [`NodeId`]s (`Transaction::create_at`) so emitted
//! events target the app's nodes: rows are mirrored on commit, and the parent links of the
//! gesture nodes under a contact are taken from the DOM `data-nv-id` ancestor chain when the
//! contact starts ([`GestureScene::link_chain`]). The engine only compares depths along one
//! chain, so counting gesture ancestors instead of all ancestors orders it identically.
//!
//! [`GestureEngineState`]: nativeview_gestures::GestureEngineState
//! [`GestureHost::store`]: nativeview_gestures::GestureHost::store

use nativeview_gestures::{GestureGraphRes, GestureNodeFlags, GestureTable, GestureTableValue};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

/// The replica (see the module docs).
#[derive(Default)]
pub struct GestureScene {
    store: NodeStore,
    changes: ChangeSet,
    rows: usize,
}

impl std::fmt::Debug for GestureScene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GestureScene")
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

/// What [`GestureScene::sync`] changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowChange {
    /// Nothing.
    None,
    /// Only the flags (the engine keeps running the same graph).
    Flags,
    /// The row appeared, disappeared or got another graph (attached instances are stale).
    Graph,
}

impl GestureScene {
    /// The replica store.
    #[inline]
    pub fn store(&self) -> &NodeStore {
        &self.store
    }

    /// Gesture rows mirrored.
    #[inline]
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The flags of gesture node `id`.
    #[inline]
    pub fn flags(&self, id: NodeId) -> Option<GestureNodeFlags> {
        self.store
            .try_row::<GestureTable>(id)
            .filter(|r| !r.graph().is_none())
            .map(|r| r.flags())
    }

    /// Mirrors `id`'s row from the app's store `real` (insert, update or removal).
    pub fn sync(&mut self, real: &NodeStore, id: NodeId) -> RowChange {
        let source = real
            .try_row::<GestureTable>(id)
            .filter(|_| real.is_live(id))
            .and_then(|r| Some((r.flags(), real.resources().raw_words(r.graph())?)));
        let Some((flags, words)) = source else {
            return if self.remove(id) {
                RowChange::Graph
            } else {
                RowChange::None
            };
        };
        let current = self
            .store
            .try_row::<GestureTable>(id)
            .filter(|_| self.store.is_live(id));
        let same_graph = current
            .as_ref()
            .and_then(|r| self.store.resources().raw_words(r.graph()))
            .is_some_and(|w| w == words);
        if same_graph && current.as_ref().is_some_and(|r| r.flags() == flags) {
            return RowChange::None;
        }
        let had_row = current.is_some();
        let mut tx = self.store.tx();
        if !tx.store().is_live(id) && !tx.create_at(id) {
            return RowChange::None;
        }
        if same_graph {
            tx.edit::<GestureTable>(id).flags(flags);
        } else {
            GestureTableValue {
                flags,
                graph: GestureGraphRes::from_words(words.to_vec()),
            }
            .write(&mut tx, id);
        }
        tx.commit_into(&mut self.changes);
        if !had_row {
            self.rows += 1;
        }
        if same_graph {
            RowChange::Flags
        } else {
            RowChange::Graph
        }
    }

    /// Forgets `id`'s row; `true` when it had one. Its replica children stay (unlinked, except
    /// under the root, which stays their parent).
    pub fn remove(&mut self, id: NodeId) -> bool {
        if !self.store.is_live(id) || !self.store.has::<GestureTable>(id) {
            return false;
        }
        let mut tx = self.store.tx();
        if id == NodeId::ROOT {
            // The root stays the replica's root: its gesture descendants keep their links (and
            // their running gestures).
            tx.detach::<GestureTable>(id);
        } else {
            while let Some(&child) = tx.store().children(id).first() {
                tx.detach_child(child);
            }
            tx.remove(id);
        }
        tx.commit_into(&mut self.changes);
        self.rows -= 1;
        true
    }

    /// Links the gesture nodes of one DOM ancestor chain (innermost first) so each one's
    /// replica parent is the next; the outermost becomes a replica root. Allocation-free when
    /// the links already match.
    pub fn link_chain(&mut self, chain: &[NodeId]) {
        let Some((&top, inner)) = chain.split_last() else {
            return;
        };
        let linked = |s: &NodeStore| {
            s.parent(top).is_none()
                && inner
                    .iter()
                    .zip(&chain[1..])
                    .all(|(&c, &p)| s.parent(c) == Some(p))
        };
        if linked(&self.store) {
            return;
        }
        let mut tx = self.store.tx();
        tx.detach_child(top);
        // Outermost first: the parent's own ancestors are then final, so no link forms a cycle.
        for (&child, &parent) in inner.iter().zip(&chain[1..]).rev() {
            if tx.store().parent(child) != Some(parent) {
                tx.append_child(parent, child);
            }
        }
        tx.commit_into(&mut self.changes);
    }

    /// Forgets every row.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
