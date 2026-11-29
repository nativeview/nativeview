//! [`TopLayerIndex`]: the single definition of which `Overlay` roots live in the top layer.
//!
//! Computed once per commit by the layout engine that owns it, with that engine's
//! [`DisplayEnv`] (`@media`, `@container`, `show_on`, `StateRules`), and read in O(1) by Taffy,
//! Yoga, `OverlayState`, scene publication, the stacking plan, hit-testing, scroll chaining and
//! accessibility, so no consumer re-derives "effectively open" with its own ancestor walk.
//!
//! A recompute never walks the document: it iterates the `Overlay` table's row owners, walks
//! each owner's ancestor chain (O(overlays × depth)), and sorts the hoisted roots into document
//! order by comparing chains at their lowest common ancestor, which scans that one sibling list
//! only when two or more roots are hoisted. A commit runs it only when the `Overlay` table
//! changed, a node with a non-`None` state was removed, a hoisted owner got disconnected, or a
//! created / touched / re-parented / `display` / `input_kind` node lies on an overlay owner's
//! ancestor chain (reused changed-node bitset); engines also feed `StateRules` pseudo-state
//! changes ([`TopLayerIndex::sync_nodes`]) and invalidate on media / container changes.
//! Steady-state and open/close frames allocate nothing once the scratch buffers are warm.

use core::cmp::Ordering;

use nve_store::{ChangeSet, MAX_TREE_DEPTH, NodeId, NodeStore, NveTable, TableStorage};
use nve_tables::tables::{
    Display, Layout, Overlay, OverlayFlags, OverlayLayer, TextInput, TopLayerState,
};

use crate::DisplayEnv;

#[derive(Debug, Clone, Copy)]
struct Candidate {
    id: NodeId,
    /// Root-first ancestor chain (root .. id) in `chains`.
    chain_start: u32,
    chain_len: u32,
    is_modal: bool,
}

/// Full id and paint position of a marked slot (generation-safe state lookups).
#[derive(Debug, Clone, Copy)]
struct Slot {
    id: NodeId,
    paint_pos: u32,
}

const EMPTY_SLOT: Slot = Slot {
    id: NodeId::NULL,
    paint_pos: u32::MAX,
};

/// Dense per-node [`TopLayerState`] plus the hoisted overlay roots in document (= back-to-front
/// paint) order, relative to one layout root (`NodeId::ROOT` unless an engine lays out a subtree).
#[derive(Debug)]
pub struct TopLayerIndex {
    root: NodeId,
    /// Per `NodeId::index()` state (`#[repr(u8)]`: published zero-copy in `NveSceneView`). Valid
    /// for the full id in `slots`; a reused slot reads `None` through [`Self::state`].
    states: Vec<TopLayerState>,
    slots: Vec<Slot>,
    /// Every node whose state is not [`TopLayerState::None`].
    marked: Vec<NodeId>,
    hoisted: Vec<NodeId>,
    /// Full ids whose state changed in the last recompute (removed ids included).
    transitions: Vec<NodeId>,
    /// Position in `hoisted` of the last (topmost) modal.
    topmost_modal: Option<u32>,
    generation: u64,
    recompute_count: u64,
    needs_rebuild: bool,
    /// Reused bitset over `NodeId::index()` (changed nodes, then recompute membership).
    bits: Vec<u64>,
    bit_ids: Vec<NodeId>,
    next: Vec<(NodeId, TopLayerState)>,
    chains: Vec<NodeId>,
    candidates: Vec<Candidate>,
}

impl Default for TopLayerIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl TopLayerIndex {
    /// An empty index rooted at `NodeId::ROOT` that rebuilds on its first sync / refresh.
    pub const fn new() -> Self {
        Self {
            root: NodeId::ROOT,
            states: Vec::new(),
            slots: Vec::new(),
            marked: Vec::new(),
            hoisted: Vec::new(),
            transitions: Vec::new(),
            topmost_modal: None,
            generation: 0,
            recompute_count: 0,
            needs_rebuild: true,
            bits: Vec::new(),
            bit_ids: Vec::new(),
            next: Vec::new(),
            chains: Vec::new(),
            candidates: Vec::new(),
        }
    }

    /// Per-node state column indexed by `NodeId::index()`. After every [`Self::sync`] /
    /// [`Self::refresh`] it covers every store slot (`len() >= store.capacity()`); the runtime
    /// publishes it zero-copy as `NveSceneView::top_layer_states`. A slot reused by a newer node
    /// is corrected at the next commit.
    #[inline]
    pub fn states(&self) -> &[TopLayerState] {
        &self.states
    }

    /// Generation-safe state of `id` (`None` for a stale id whose slot was reused).
    #[inline]
    pub fn state(&self, id: NodeId) -> TopLayerState {
        let i = id.index();
        match self.slots.get(i) {
            Some(slot) if slot.id == id => self.states[i],
            _ => TopLayerState::None,
        }
    }

    /// Whether `id` is an effectively-open overlay root hoisted into the top layer.
    #[inline]
    pub fn is_hoisted(&self, id: NodeId) -> bool {
        self.state(id) == TopLayerState::Hoisted
    }

    /// Paint position of a hoisted `id` in [`Self::hoisted`] (O(1)).
    #[inline]
    pub fn paint_position(&self, id: NodeId) -> Option<usize> {
        self.is_hoisted(id)
            .then(|| self.slots[id.index()].paint_pos as usize)
    }

    /// Hoisted overlay roots in document order (back-to-front paint order).
    #[inline]
    pub fn hoisted(&self) -> &[NodeId] {
        &self.hoisted
    }

    /// Bumped only when [`Self::hoisted`] changes (membership or order).
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Number of recomputes so far (regression guard against per-frame rescans).
    #[inline]
    pub fn recompute_count(&self) -> u64 {
        self.recompute_count
    }

    /// Full ids whose state changed in the most recent recompute.
    #[inline]
    pub fn transitions(&self) -> &[NodeId] {
        &self.transitions
    }

    /// The layout root hoisting is relative to.
    #[inline]
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// The topmost (last in paint order) hoisted modal overlay root. Modals hidden by an
    /// effective `display: none` anywhere on their chain are never hoisted, so never topmost.
    #[inline]
    pub fn topmost_modal(&self) -> Option<NodeId> {
        self.topmost_modal.map(|i| self.hoisted[i as usize])
    }

    /// `true` when a modal is hoisted and `id`'s nearest hoisted ancestor-or-self is painted
    /// below the topmost modal, or there is none (the background): HTML modal-dialog `inert`.
    /// Non-modal backdrop scrims block pointers in hit-testing but do not make anything inert.
    pub fn is_inert_under_modal(&self, store: &NodeStore, id: NodeId) -> bool {
        let Some(modal_pos) = self.topmost_modal else {
            return false;
        };
        let mut cur = id;
        for _ in 0..MAX_TREE_DEPTH {
            if let Some(pos) = self.paint_position(cur) {
                return pos < modal_pos as usize;
            }
            match store.parent(cur) {
                Some(p) if p != cur => cur = p,
                _ => return true,
            }
        }
        true
    }

    /// Forces a full recompute on the next [`Self::sync`] / [`Self::sync_nodes`] /
    /// [`Self::refresh`] (engine reset, media or committed container environment changed).
    #[inline]
    pub fn invalidate(&mut self) {
        self.needs_rebuild = true;
    }

    /// Drops every state (engine reset); the next sync / refresh rebuilds.
    pub fn clear(&mut self) {
        for &id in &self.marked {
            let i = id.index();
            self.states[i] = TopLayerState::None;
            self.slots[i] = EMPTY_SLOT;
        }
        self.marked.clear();
        if !self.hoisted.is_empty() {
            self.generation = self.generation.wrapping_add(1);
        }
        self.hoisted.clear();
        self.transitions.clear();
        self.topmost_modal = None;
        self.needs_rebuild = true;
    }

    /// Rebuilds when the root changed or a rebuild is pending. Returns `true` when
    /// [`Self::hoisted`] changed.
    pub fn refresh(&mut self, store: &NodeStore, root: NodeId, env: &DisplayEnv<'_>) -> bool {
        if root != self.root {
            self.root = root;
            self.needs_rebuild = true;
        }
        self.transitions.clear();
        let changed = self.needs_rebuild && self.recompute(store, env);
        self.cover_capacity(store.capacity());
        changed
    }

    /// Applies one committed `ChangeSet`, recomputing only when it can change a state. Returns
    /// `true` when [`Self::hoisted`] changed.
    pub fn sync(&mut self, store: &NodeStore, changes: &ChangeSet, env: &DisplayEnv<'_>) -> bool {
        self.transitions.clear();
        let changed = (self.needs_rebuild || self.affected_by(store, changes)) && self.recompute(store, env);
        self.cover_capacity(store.capacity());
        changed
    }

    /// Grows `states` / `slots` with `None` to cover `capacity` slots (allocates only when the
    /// store grew), so the published column never under-covers the store.
    #[inline]
    fn cover_capacity(&mut self, capacity: usize) {
        if self.states.len() < capacity {
            self.states.resize(capacity, TopLayerState::None);
            self.slots.resize(capacity, EMPTY_SLOT);
        }
    }

    /// Applies a pseudo-state change of `nodes` (`StateRules` may patch their `display`).
    /// Returns `true` when [`Self::hoisted`] changed.
    pub fn sync_nodes(
        &mut self,
        store: &NodeStore,
        nodes: &[NodeId],
        env: &DisplayEnv<'_>,
    ) -> bool {
        self.transitions.clear();
        if !self.needs_rebuild {
            if !has_overlay_rows(store) && self.marked.is_empty() {
                return false;
            }
            self.ensure_bits(store.capacity());
            for &id in nodes {
                self.set_bit(id);
            }
            let hit = self.any_owner_affected(store);
            self.clear_bits();
            if !hit {
                return false;
            }
        }
        self.recompute(store, env)
    }

    fn affected_by(&mut self, store: &NodeStore, changes: &ChangeSet) -> bool {
        if !has_overlay_rows(store) {
            return !self.marked.is_empty();
        }
        if changes.table(Overlay::slot()).is_some()
            || changes
                .removed
                .iter()
                .any(|&id| self.state(id) != TopLayerState::None)
        {
            return true;
        }
        let display_bit = 1u32 << Layout::DISPLAY.word();
        let kind_bit = 1u32 << TextInput::INPUT_KIND.word();
        self.ensure_bits(store.capacity());
        for (slot, bit) in [(Layout::slot(), display_bit), (TextInput::slot(), kind_bit)] {
            if let Some(td) = changes.table(slot) {
                for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                    if m & bit != 0 {
                        self.set_bit(id);
                    }
                }
                for &id in &td.detached {
                    self.set_bit(id);
                }
            }
        }
        // `touched` carries detached / re-parented children and table attaches that turn a node
        // into a paragraph root (`is_inline_context_root`); `children` carries new parents.
        for &id in changes
            .created
            .iter()
            .chain(&changes.children)
            .chain(&changes.touched)
        {
            self.set_bit(id);
        }
        let hit = self.any_owner_affected(store);
        self.clear_bits();
        hit
    }

    /// Whether any live overlay owner or one of its ancestors carries a changed-node bit, or a
    /// hoisted owner's chain no longer reaches the root (detached without a parent change).
    fn any_owner_affected(&self, store: &NodeStore) -> bool {
        let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Overlay::slot())
        else {
            return false;
        };
        for &oid in owners.iter().take(row_count) {
            if oid.is_null() || !store.is_live(oid) {
                continue;
            }
            let mut cur = oid;
            let mut connected = false;
            for _ in 0..MAX_TREE_DEPTH {
                if self.has_bit(cur) {
                    return true;
                }
                if cur == self.root {
                    connected = true;
                    break;
                }
                match store.parent(cur) {
                    Some(p) if p != cur => cur = p,
                    _ => break,
                }
            }
            if !connected && self.is_hoisted(oid) {
                return true;
            }
        }
        false
    }

    fn recompute(&mut self, store: &NodeStore, env: &DisplayEnv<'_>) -> bool {
        self.needs_rebuild = false;
        self.recompute_count = self.recompute_count.wrapping_add(1);
        self.next.clear();
        self.chains.clear();
        self.candidates.clear();
        if let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Overlay::slot())
        {
            for &oid in owners.iter().take(row_count) {
                if oid.is_null() || !store.is_live(oid) {
                    continue;
                }
                let Some(ov) = store.try_row::<Overlay>(oid) else {
                    continue;
                };
                if !ov.options().contains(OverlayFlags::OPEN) {
                    self.next.push((oid, TopLayerState::Hidden));
                } else if let Some((chain_start, chain_len)) = self.hoist_chain(store, env, oid) {
                    self.candidates.push(Candidate {
                        id: oid,
                        chain_start,
                        chain_len,
                        is_modal: ov.layer() == OverlayLayer::Modal,
                    });
                }
            }
        }
        if self.candidates.len() > 1 {
            let chains = &self.chains;
            self.candidates
                .sort_unstable_by(|a, b| document_order(store, chains, a, b));
        }
        let hoisted_changed = self.hoisted.len() != self.candidates.len()
            || self
                .hoisted
                .iter()
                .zip(&self.candidates)
                .any(|(&h, c)| h != c.id);
        self.hoisted.clear();
        self.topmost_modal = None;
        for (i, c) in self.candidates.iter().enumerate() {
            self.hoisted.push(c.id);
            self.next.push((c.id, TopLayerState::Hoisted));
            if c.is_modal {
                self.topmost_modal = Some(i as u32);
            }
        }
        if hoisted_changed {
            self.generation = self.generation.wrapping_add(1);
        }
        self.apply_next_states(store.capacity());
        hoisted_changed
    }

    /// Writes `next` into `states` / `slots` / `marked`, recording every full id whose state
    /// changed (a reused slot reports both the old and the new id).
    fn apply_next_states(&mut self, capacity: usize) {
        self.ensure_bits(capacity);
        let need = self
            .next
            .iter()
            .map(|&(id, _)| id.index() + 1)
            .max()
            .unwrap_or(0)
            .max(capacity);
        if self.states.len() < need {
            self.states.resize(need, TopLayerState::None);
            self.slots.resize(need, EMPTY_SLOT);
        }
        let mut paint_pos = 0u32;
        for i in 0..self.next.len() {
            let (id, s) = self.next[i];
            if self.state(id) != s {
                self.transitions.push(id);
            }
            let idx = id.index();
            let pos = if s == TopLayerState::Hoisted {
                paint_pos += 1;
                paint_pos - 1
            } else {
                u32::MAX
            };
            self.states[idx] = s;
            self.slots[idx] = Slot { id, paint_pos: pos };
            self.set_bit(id);
        }
        for i in 0..self.marked.len() {
            let id = self.marked[i];
            let idx = id.index();
            if self.has_bit(id) && self.slots[idx].id == id {
                continue;
            }
            self.transitions.push(id);
            if !self.has_bit(id) {
                self.states[idx] = TopLayerState::None;
                self.slots[idx] = EMPTY_SLOT;
            }
        }
        self.clear_bits();
        self.marked.clear();
        for &(id, _) in &self.next {
            self.marked.push(id);
        }
    }

    /// Appends `id`'s root-first ancestor chain to `chains` when `id` is hoistable: not the root,
    /// not inline, effective `display` neither `none` nor `contents`, connected to the root, and
    /// no ancestor (root included) is effectively `display: none` or a paragraph root.
    fn hoist_chain(
        &mut self,
        store: &NodeStore,
        env: &DisplayEnv<'_>,
        id: NodeId,
    ) -> Option<(u32, u32)> {
        if id == self.root
            || store.is_inline(id)
            || matches!(env.display(store, id), Display::None | Display::Contents)
        {
            return None;
        }
        let start = self.chains.len();
        self.chains.push(id);
        let mut cur = id;
        for _ in 0..MAX_TREE_DEPTH {
            let Some(p) = store.parent(cur).filter(|&p| p != cur) else {
                break;
            };
            if !store.is_live(p)
                || store.is_inline_context_root(p)
                || env.display(store, p) == Display::None
            {
                break;
            }
            self.chains.push(p);
            if p == self.root {
                self.chains[start..].reverse();
                return Some((start as u32, (self.chains.len() - start) as u32));
            }
            cur = p;
        }
        self.chains.truncate(start);
        None
    }

    fn ensure_bits(&mut self, capacity: usize) {
        let words = capacity.div_ceil(64);
        if self.bits.len() < words {
            self.bits.resize(words, 0);
        }
    }

    #[inline]
    fn set_bit(&mut self, id: NodeId) {
        let i = id.index();
        if let Some(w) = self.bits.get_mut(i / 64) {
            let m = 1u64 << (i % 64);
            if *w & m == 0 {
                *w |= m;
                self.bit_ids.push(id);
            }
        }
    }

    #[inline]
    fn has_bit(&self, id: NodeId) -> bool {
        let i = id.index();
        self.bits
            .get(i / 64)
            .is_some_and(|w| w & (1u64 << (i % 64)) != 0)
    }

    fn clear_bits(&mut self) {
        for &id in &self.bit_ids {
            let i = id.index();
            if let Some(w) = self.bits.get_mut(i / 64) {
                *w &= !(1u64 << (i % 64));
            }
        }
        self.bit_ids.clear();
    }
}

#[inline]
fn has_overlay_rows(store: &NodeStore) -> bool {
    store
        .table_storage(Overlay::slot())
        .is_some_and(|s| s.row_count > 0)
}

/// Document (pre-)order of two hoisted candidates: an ancestor precedes its descendants;
/// otherwise the order of their diverging ancestors in the lowest common ancestor's child list
/// (the only sibling list scanned).
fn document_order(store: &NodeStore, chains: &[NodeId], a: &Candidate, b: &Candidate) -> Ordering {
    let ca = &chains[a.chain_start as usize..(a.chain_start + a.chain_len) as usize];
    let cb = &chains[b.chain_start as usize..(b.chain_start + b.chain_len) as usize];
    let shared = ca.iter().zip(cb).take_while(|(x, y)| x == y).count();
    match (ca.get(shared), cb.get(shared)) {
        (None, _) | (_, None) => ca.len().cmp(&cb.len()),
        (Some(&xa), Some(&xb)) => {
            let lca = ca[shared - 1];
            let first = store.children(lca).iter().find(|&&c| c == xa || c == xb);
            debug_assert!(
                first.is_some(),
                "diverging chain nodes must be children of their LCA"
            );
            match first {
                Some(&c) if c == xa => Ordering::Less,
                Some(_) => Ordering::Greater,
                None => Ordering::Equal,
            }
        }
    }
}

#[cfg(test)]
#[path = "top_layer_tests.rs"]
mod tests;
