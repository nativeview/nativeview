//! What a node takes over from its ancestors is part of its content. A host reads the resolved
//! text style, `pointer_events`, `visibility` and the like once per view, when the node is dirty,
//! so whatever flips such a value on an ancestor has to list the nodes below it too. Text style
//! only matters to nodes that show text ([`SceneDelta::mark_inherited_typography`]); the rest is
//! one byte per node ([`SceneDelta::record_inherited_state`]), and a node is listed exactly when
//! its byte changes.

use nativeview_abi::table::effect;
use nativeview_layout::{DynLayoutEngine, LaidOutScene, StyleCascade};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{
    Accessibility, ColorSchemeHint, Direction, Interaction, Layout, PointerEvents, Responsive, Typography, Visibility,
    Visual,
};

use super::SceneDelta;
use crate::scene_facts::push_table_masked;

/// The nearest own `pointer_events` up the tree is `None`.
const TOUCH_THROUGH: u8 = 1;
/// The nearest own `visibility` is `Hidden`.
const INVISIBLE: u8 = 1 << 1;
/// The node or one above it is `disabled`.
const DISABLED: u8 = 1 << 2;
/// The node or one above it is `inert`.
const INERT: u8 = 1 << 3;
/// The node or one above it is `hidden` or `until_found` for assistive technology.
const UNSPOKEN: u8 = 1 << 4;
/// The nearest own `color_scheme`, one bit each; neither is the system's.
const DARK: u8 = 1 << 5;
const LIGHT: u8 = 1 << 6;
/// The nearest own `direction` is `Rtl`.
const RTL: u8 = 1 << 7;

/// The words of each table that [`state_below`] reads.
const INTERACTION_WORDS: u32 =
    Interaction::POINTER_EVENTS.word_mask() | Interaction::DISABLED.word_mask() | Interaction::INERT.word_mask();
const ACCESSIBILITY_WORDS: u32 = Accessibility::HIDDEN.word_mask() | Accessibility::UNTIL_FOUND.word_mask();
const VISUAL_WORDS: u32 = Visual::VISIBILITY.word_mask() | Visual::COLOR_SCHEME.word_mask();
const LAYOUT_WORDS: u32 = Layout::DIRECTION.word_mask();

/// The state of `id` when its parent has `state`.
#[inline]
fn state_below(store: &NodeStore, cascade: &StyleCascade<'_, DynLayoutEngine>, id: NodeId, state: u8) -> u8 {
    let set = |state: u8, clear: u8, bits: u8| (state & !clear) | bits;
    let mut state = state;
    if let Some(row) = store.try_row::<Interaction>(id) {
        match row.pointer_events() {
            Some(PointerEvents::None) => state |= TOUCH_THROUGH,
            Some(PointerEvents::Auto) => state &= !TOUCH_THROUGH,
            None => {}
        }
        if row.disabled() {
            state |= DISABLED;
        }
        if row.inert() {
            state |= INERT;
        }
    }
    if store.try_row::<Accessibility>(id).is_some_and(|row| row.hidden() || row.until_found()) {
        state |= UNSPOKEN;
    }
    state = match cascade.scalar(store, id, Visual::VISIBILITY) {
        Visibility::Hidden => state | INVISIBLE,
        Visibility::Visible => state & !INVISIBLE,
        Visibility::Inherit => state,
    };
    state = match cascade.scalar(store, id, Visual::COLOR_SCHEME) {
        ColorSchemeHint::Dark => set(state, LIGHT, DARK),
        ColorSchemeHint::Light => set(state, DARK, LIGHT),
        ColorSchemeHint::Auto => state,
    };
    match cascade.own_direction(store, id) {
        Direction::Rtl => state | RTL,
        Direction::Ltr => state & !RTL,
        Direction::Inherit => state,
    }
}

impl SceneDelta {
    /// Settles the inherited state of every node whose own part of it, or whose parent, may have
    /// changed, and marks each node content-dirty whose state flipped. O(changed + flipped);
    /// every slot on the first frame after a reset. Zero heap allocations once warm.
    pub(super) fn record_inherited_state(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        scene: &LaidOutScene<DynLayoutEngine>,
    ) {
        let cascade = scene.style_cascade();
        self.inherited.resize(store.capacity(), 0);
        self.inherited_told.resize(store.capacity(), 0);
        self.inherit_flips.clear();
        let epochs = (scene.responsive_epoch(), scene.interaction_global_epoch());
        let mut starts = std::mem::take(&mut self.inherit_roots);
        starts.clear();
        match self.inherited_epochs.replace(epochs) {
            None => starts.extend((1..store.capacity()).filter_map(|idx| store.id_at(idx))),
            Some(seen) => {
                starts.extend_from_slice(&changes.created);
                starts.extend(moved(changes));
                // Another order of the children changes who is the first of them, and touches none.
                for &parent in &changes.children {
                    let by_position = |&&id: &&NodeId| {
                        style_rules_of(store, id).is_some_and(|rules| rules.has_any(RuleSummaryMask::HAS_NOT_FIRST_CHILD))
                    };
                    starts.extend(store.children(parent).iter().filter(by_position));
                }
                push_table_masked(changes, Interaction::slot(), INTERACTION_WORDS, &mut starts);
                push_table_masked(changes, Accessibility::slot(), ACCESSIBILITY_WORDS, &mut starts);
                push_table_masked(changes, Visual::slot(), VISUAL_WORDS, &mut starts);
                push_table_masked(changes, Layout::slot(), LAYOUT_WORDS, &mut starts);
                push_table_masked(changes, Responsive::slot(), u32::MAX, &mut starts);
                if seen == epochs {
                    starts.extend_from_slice(scene.pending_interaction_dirty());
                } else {
                    starts.extend_from_slice(store.row_owners::<Responsive>());
                }
            }
        }
        for &start in &starts {
            self.settle_inherited_state(store, &cascade, start);
        }
        self.inherit_roots = starts;
        // A state that comes from another ancestor now is no news: only what the frame ends with counts.
        for at in 0..self.inherit_flips.len() {
            let idx = self.inherit_flips[at] as usize;
            let state = self.inherited[idx];
            if std::mem::replace(&mut self.inherited_told[idx], state) != state
                && store.id_at(idx).is_some_and(|id| !store.is_inline(id))
            {
                self.mark(idx, true);
            }
        }
    }

    /// Resolves the state of `start` from its parent's and goes on below every node where it
    /// flips. The order of the starts does not matter: one that is settled before its ancestor is
    /// reached again from there if that ancestor flips, and has used the right state if not.
    fn settle_inherited_state(
        &mut self,
        store: &NodeStore,
        cascade: &StyleCascade<'_, DynLayoutEngine>,
        start: NodeId,
    ) {
        self.inherit_stack.clear();
        self.inherit_stack.push(start);
        while let Some(id) = self.inherit_stack.pop() {
            let idx = id.index();
            if idx >= self.inherited.len() || !store.is_live(id) {
                continue;
            }
            let above = store.parent(id).filter(|&p| p != id).map_or(0, |p| self.inherited[p.index()]);
            let state = state_below(store, cascade, id, above);
            if std::mem::replace(&mut self.inherited[idx], state) == state {
                continue;
            }
            self.inherit_flips.push(idx as u32);
            self.inherit_stack.extend_from_slice(store.children(id));
        }
    }

    /// Roots are the nodes whose `Typography` row changed / attached / detached and the
    /// containers that moved under another parent (touched with `MEASURE`; leaves have nothing
    /// to walk). O(union of the roots' subtrees): roots are deduplicated and stamped first, and
    /// every visited node is stamped, so a walk never enters another root's subtree (that root
    /// walks it) and nested or repeated roots visit each node once.
    pub(super) fn mark_inherited_typography(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let cap = self.stamp.len();
        if self.inherit_stamp.len() < cap {
            self.inherit_stamp.resize(cap, 0);
        }
        let epoch = self.epoch;
        let typo = changes
            .table(Typography::slot())
            .map(|t| (t.nodes.as_slice(), t.detached.as_slice()))
            .unwrap_or_default();
        self.inherit_roots.clear();
        let moved = moved(changes).filter(|&id| !store.children(id).is_empty());
        for id in typo.0.iter().chain(typo.1).copied().chain(moved) {
            let idx = id.index();
            if idx < cap
                && store.is_live(id)
                && self.inherit_stamp[idx] != epoch
            {
                self.inherit_stamp[idx] = epoch;
                self.inherit_roots.push(id);
            }
        }
        let roots = std::mem::take(&mut self.inherit_roots);
        for &root in &roots {
            self.mark_inheriting_box_descendants(store, root);
        }
        self.inherit_roots = roots;
    }

    /// Marks every unstamped live box descendant of `root` carrying an `INHERITS_TYPOGRAPHY`
    /// table content-dirty. `root` may be a paragraph or an inline run: its box descendants are
    /// then the out-of-flow roots nested in its runs (open overlay cards), which inherit from it.
    fn mark_inheriting_box_descendants(&mut self, store: &NodeStore, root: NodeId) {
        let cap = self.stamp.len();
        if self.inherit_stamp.len() < cap {
            self.inherit_stamp.resize(cap, 0);
        }
        let epoch = self.epoch;
        let inherits_typo = store.inherits_typography_slots();
        self.inherit_stack.clear();
        let stack = &mut self.inherit_stack;
        store.for_each_box_child_rev(root, |c| stack.push(c));
        while let Some(id) = self.inherit_stack.pop() {
            let idx = id.index();
            if idx >= cap || !store.is_live(id) || self.inherit_stamp[idx] == epoch {
                continue;
            }
            self.inherit_stamp[idx] = epoch;
            if store.node_tables(id).intersects(inherits_typo) {
                self.mark(idx, true);
            }
            let stack = &mut self.inherit_stack;
            store.for_each_box_child_rev(id, |c| stack.push(c));
        }
    }

    /// Marks `root` and every live non-inline descendant inheriting `Typography` content-dirty
    /// on the current frame (zero allocations once warm).
    pub(crate) fn mark_inherited_typography_node(&mut self, store: &NodeStore, root: NodeId) {
        let cap = self.stamp.len();
        let ridx = root.index();
        if ridx >= cap || !store.is_live(root) || store.is_inline(root) {
            return;
        }
        self.mark(ridx, true);
        if !store.children(root).is_empty() {
            self.mark_inheriting_box_descendants(store, root);
        }
    }
}

/// Nodes that may have moved under another parent (which touches them with `MEASURE`).
fn moved(changes: &ChangeSet) -> impl Iterator<Item = NodeId> + '_ {
    changes.touched.iter().zip(&changes.effects).filter(|&(_, &fx)| fx & effect::MEASURE != 0).map(|(&id, _)| id)
}
