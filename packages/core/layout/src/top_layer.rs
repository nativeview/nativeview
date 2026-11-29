//! [`TopLayerIndex`]: the single definition of which `Overlay` roots live in the top layer.
//!
//! Computed once per commit (by the layout engine that owns it) and read in O(1) by Taffy, Yoga,
//! `OverlayState`, scene publication, hit-testing, scroll chaining, and accessibility, so no
//! consumer re-derives "effectively open" with its own ancestor walk.
//!
//! A recompute never walks the document: it iterates the `Overlay` table's row owners and walks
//! each owner's ancestor chain (O(overlays × depth)), then sorts the hoisted roots into document
//! order by their root-first child-index paths. A commit runs it only when the `Overlay` table
//! changed, a node carrying a hoisted / hidden state was removed, or a `display` /
//! `TextInput::input_kind` / structural change touched an overlay owner or one of its ancestors
//! (checked against a reused changed-node bitset). Steady-state and open/close frames allocate
//! nothing once the scratch buffers reached their high-water mark.

use nve_store::{ChangeSet, MAX_TREE_DEPTH, NodeId, NodeStore, NveTable, TableStorage};
use nve_tables::tables::{
    Layout, Overlay, OverlayFlags, OverlayLayer, TextInput, TopLayerState, is_display_contents,
    is_node_display_none,
};

#[derive(Debug, Clone, Copy)]
struct Candidate {
    id: NodeId,
    path_start: u32,
    path_len: u32,
    is_modal: bool,
}

/// Dense per-node [`TopLayerState`] plus the hoisted overlay roots in document (= back-to-front
/// paint) order, relative to one layout root (`NodeId::ROOT` unless an engine lays out a subtree).
#[derive(Debug)]
pub struct TopLayerIndex {
    root: NodeId,
    states: Vec<TopLayerState>,
    /// Every node whose state is not [`TopLayerState::None`] (resets `states` in O(marked)).
    marked: Vec<(NodeId, TopLayerState)>,
    hoisted: Vec<NodeId>,
    /// `hoisted` before the last recompute; compared to decide whether `generation` moves.
    prev_hoisted: Vec<NodeId>,
    /// Nodes whose state changed in the last recompute.
    transitions: Vec<NodeId>,
    /// Position in `hoisted` of the last (topmost) open modal.
    topmost_modal: Option<usize>,
    generation: u64,
    states_generation: u64,
    recompute_count: u64,
    needs_rebuild: bool,
    /// Reused bitset over `NodeId::index()` (changed nodes, then recompute membership).
    bits: Vec<u64>,
    bit_ids: Vec<NodeId>,
    next: Vec<(NodeId, TopLayerState)>,
    paths: Vec<u32>,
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
            marked: Vec::new(),
            hoisted: Vec::new(),
            prev_hoisted: Vec::new(),
            transitions: Vec::new(),
            topmost_modal: None,
            generation: 0,
            states_generation: 0,
            recompute_count: 0,
            needs_rebuild: true,
            bits: Vec::new(),
            bit_ids: Vec::new(),
            next: Vec::new(),
            paths: Vec::new(),
            candidates: Vec::new(),
        }
    }

    /// Per-node state indexed by `NodeId::index()` (slots past the end are `None`).
    #[inline]
    pub fn states(&self) -> &[TopLayerState] {
        &self.states
    }

    #[inline]
    pub fn state(&self, id: NodeId) -> TopLayerState {
        self.states.get(id.index()).copied().unwrap_or_default()
    }

    /// Whether `id` is an effectively-open overlay root hoisted into the top layer.
    #[inline]
    pub fn is_hoisted(&self, id: NodeId) -> bool {
        self.state(id) == TopLayerState::Hoisted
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

    /// Bumped whenever any per-node state changes (hoisted or hidden set).
    #[inline]
    pub fn states_generation(&self) -> u64 {
        self.states_generation
    }

    /// Number of recomputes so far (regression guard against per-frame rescans).
    #[inline]
    pub fn recompute_count(&self) -> u64 {
        self.recompute_count
    }

    /// Nodes whose state changed in the most recent recompute.
    #[inline]
    pub fn transitions(&self) -> &[NodeId] {
        &self.transitions
    }

    /// The layout root hoisting is relative to.
    #[inline]
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// The topmost (last in paint order) hoisted modal overlay root.
    #[inline]
    pub fn topmost_modal(&self) -> Option<NodeId> {
        self.topmost_modal.map(|i| self.hoisted[i])
    }

    /// `true` when a modal is open and `id` is neither inside the topmost modal's subtree nor
    /// inside a top-layer overlay painted above it (HTML `inert` semantics of modal dialogs).
    pub fn is_inert_under_modal(&self, store: &NodeStore, id: NodeId) -> bool {
        let Some(modal_pos) = self.topmost_modal else {
            return false;
        };
        let mut cur = id;
        for _ in 0..MAX_TREE_DEPTH {
            if self.is_hoisted(cur)
                && let Some(pos) = self.hoisted.iter().position(|&h| h == cur)
            {
                return pos < modal_pos;
            }
            match store.parent(cur) {
                Some(p) if p != cur => cur = p,
                _ => return true,
            }
        }
        true
    }

    /// Forces a full recompute on the next [`Self::sync`] / [`Self::refresh`].
    #[inline]
    pub fn invalidate(&mut self) {
        self.needs_rebuild = true;
    }

    /// Drops every state (engine reset); the next sync / refresh rebuilds.
    pub fn clear(&mut self) {
        for &(id, _) in &self.marked {
            if let Some(s) = self.states.get_mut(id.index()) {
                *s = TopLayerState::None;
            }
        }
        self.marked.clear();
        if !self.hoisted.is_empty() {
            self.generation = self.generation.wrapping_add(1);
        }
        self.hoisted.clear();
        self.transitions.clear();
        self.topmost_modal = None;
        self.states_generation = self.states_generation.wrapping_add(1);
        self.needs_rebuild = true;
    }

    /// Rebuilds when the root changed or a rebuild is pending. Returns `true` when
    /// [`Self::hoisted`] changed.
    pub fn refresh(&mut self, store: &NodeStore, root: NodeId) -> bool {
        if root != self.root {
            self.root = root;
            self.needs_rebuild = true;
        }
        self.needs_rebuild && self.recompute(store)
    }

    /// Applies one committed `ChangeSet`, recomputing only when it can change a state. Returns
    /// `true` when [`Self::hoisted`] changed.
    pub fn sync(&mut self, store: &NodeStore, changes: &ChangeSet) -> bool {
        self.transitions.clear();
        if self.needs_rebuild || self.affected_by(store, changes) {
            self.recompute(store)
        } else {
            false
        }
    }

    fn affected_by(&mut self, store: &NodeStore, changes: &ChangeSet) -> bool {
        let has_rows = store
            .table_storage(Overlay::slot())
            .is_some_and(|s| s.row_count > 0);
        if !has_rows {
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
        if let Some(td) = changes.table(Layout::slot()) {
            for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                if m & display_bit != 0 {
                    self.set_bit(id);
                }
            }
            for &id in &td.detached {
                self.set_bit(id);
            }
        }
        if let Some(td) = changes.table(TextInput::slot()) {
            for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                if m & kind_bit != 0 {
                    self.set_bit(id);
                }
            }
            for &id in &td.detached {
                self.set_bit(id);
            }
        }
        for &id in changes.created.iter().chain(&changes.children) {
            self.set_bit(id);
        }
        if self.bit_ids.is_empty() {
            return false;
        }
        let hit = self.any_owner_chain_marked(store);
        self.clear_bits();
        hit
    }

    /// Whether any live overlay owner or one of its ancestors carries a changed-node bit.
    fn any_owner_chain_marked(&self, store: &NodeStore) -> bool {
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
            for _ in 0..MAX_TREE_DEPTH {
                if self.has_bit(cur) {
                    return true;
                }
                match store.parent(cur) {
                    Some(p) if p != cur => cur = p,
                    _ => break,
                }
            }
        }
        false
    }

    fn recompute(&mut self, store: &NodeStore) -> bool {
        self.needs_rebuild = false;
        self.recompute_count = self.recompute_count.wrapping_add(1);
        self.transitions.clear();
        self.next.clear();
        self.paths.clear();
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
                } else if let Some((path_start, path_len)) = self.hoist_path(store, oid) {
                    self.candidates.push(Candidate {
                        id: oid,
                        path_start,
                        path_len,
                        is_modal: ov.layer() == OverlayLayer::Modal,
                    });
                }
            }
        }
        let paths = &self.paths;
        let path_of =
            |c: &Candidate| &paths[c.path_start as usize..(c.path_start + c.path_len) as usize];
        self.candidates
            .sort_unstable_by(|a, b| path_of(a).cmp(path_of(b)));

        core::mem::swap(&mut self.hoisted, &mut self.prev_hoisted);
        self.hoisted.clear();
        self.topmost_modal = None;
        for (i, c) in self.candidates.iter().enumerate() {
            self.hoisted.push(c.id);
            self.next.push((c.id, TopLayerState::Hoisted));
            if c.is_modal {
                self.topmost_modal = Some(i);
            }
        }
        let hoisted_changed = self.hoisted != self.prev_hoisted;
        if hoisted_changed {
            self.generation = self.generation.wrapping_add(1);
        }
        self.apply_next_states(store.capacity());
        if !self.transitions.is_empty() {
            self.states_generation = self.states_generation.wrapping_add(1);
        }
        hoisted_changed
    }

    /// Swaps `next` into `states` / `marked`, recording every node whose state changed.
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
        }
        for i in 0..self.next.len() {
            let (id, s) = self.next[i];
            if self.states[id.index()] != s {
                self.transitions.push(id);
            }
            self.set_bit(id);
        }
        for &(id, _) in &self.marked {
            if !self.has_bit(id) {
                self.transitions.push(id);
                self.states[id.index()] = TopLayerState::None;
            }
        }
        self.clear_bits();
        self.marked.clear();
        for &(id, s) in &self.next {
            self.states[id.index()] = s;
            self.marked.push((id, s));
        }
    }

    /// Appends `id`'s root-first child-index path to `paths` when `id` is hoistable: not the root,
    /// not inline, not `display: none` / `display: contents`, connected to the root, and no
    /// ancestor (root included) is `display: none`, a hidden input, a closed overlay, or a
    /// paragraph root.
    fn hoist_path(&mut self, store: &NodeStore, id: NodeId) -> Option<(u32, u32)> {
        if id == self.root
            || store.is_inline(id)
            || is_node_display_none(store, id)
            || is_display_contents(store, id)
        {
            return None;
        }
        let start = self.paths.len();
        let mut cur = id;
        for _ in 0..MAX_TREE_DEPTH {
            let parent = store.parent(cur).filter(|&p| p != cur);
            let Some(p) = parent else {
                break;
            };
            if !store.is_live(p)
                || is_node_display_none(store, p)
                || store.is_inline_context_root(p)
            {
                break;
            }
            let pos = store
                .children(p)
                .iter()
                .position(|&c| c == cur)
                .unwrap_or(0);
            self.paths.push(pos as u32);
            if p == self.root {
                self.paths[start..].reverse();
                return Some((start as u32, (self.paths.len() - start) as u32));
            }
            cur = p;
        }
        self.paths.truncate(start);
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

#[cfg(test)]
#[path = "top_layer_tests.rs"]
mod tests;
