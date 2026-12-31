//! `NvSceneView::facts` publication ([INV:scene-facts-registered]): [`source`] is the one
//! exhaustive `match` over [`SceneFact`] that says where each fact's value comes from; publishing
//! and the published view's drift check both read it, so every registered fact is published every
//! frame and an unpublished fact cannot exist. Scalar facts live in a boxed array whose address
//! never moves with the surface, so the table's borrowed pointers stay valid until the next
//! publish. Derived per-node columns (`focusable`, `layout_direction`) are owned and grow-only
//! (zero per-frame allocations once the store stops growing): when [`DeriveInputs`] and tree
//! structure / cascade rule tables are unchanged, they re-derive only the dirty subtrees touched
//! by their input table words in `ChangeSet` (O(1) skip on unrelated commits).

use nativeview_abi::{
    slab_ptr, ColorScheme, InteractionEvent, NodeId, NvSceneFact, SceneFact, SceneFactShape, NV_FOCUSABLE_HOST_MARK,
    NV_FOCUSABLE_NONE, NV_FOCUSABLE_OWN_MARK, NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_RTL,
};
use nativeview_layout::{color_scheme_inputs_touched, DynLayoutEngine, LaidOutScene, StyleCascade};
use nativeview_store::{ChangeSet, NodeStore, NvTable, TableSlot};
use nativeview_tables::interaction::{InteractionState, style_rules_of};
use nativeview_tables::rules::StyleRulesView;
use nativeview_tables::tables::{Accessibility, Direction, Interaction, Layout, Overlay, Responsive, Visual};

const FACTS: usize = SceneFact::ALL.len();
const DIR_UNRESOLVED: u8 = 0xFF;

const LAYOUT_DISPLAY_MASK: u32 = 1u32 << Layout::DISPLAY.word();
const LAYOUT_DIRECTION_MASK: u32 = 1u32 << Layout::DIRECTION.word();
const VISUAL_VISIBILITY_MASK: u32 = 1u32 << Visual::VISIBILITY.word();
const ACCESSIBILITY_FOCUS_MASK: u32 = Accessibility::UNTIL_FOUND.word_mask() | Accessibility::ROLE.word_mask();

/// One frame's inputs of the fact table.
#[derive(Clone, Copy)]
pub(crate) struct FactFrame<'a> {
    pub scene: &'a LaidOutScene<DynLayoutEngine>,
    pub store: &'a NodeStore,
    /// The delta's `box_kinds` column.
    pub box_kinds: &'a [u8],
    /// Whether a dynamic `KeyDown` default action (e.g. TV `on_back` router) is installed.
    pub has_keydown_default_action: bool,
    /// The published `top_layer_states` column (the scene's own, or the promotion shadow).
    pub top_layer_states: &'a [u8],
}

/// Reusable grow-only DFS & dedup scratch shared across derived columns (0 steady-state allocs).
#[derive(Default)]
struct DirtyScratch {
    stack: Vec<NodeId>,
    dirty_slots: Vec<usize>,
    stamp: Vec<u32>,
    epoch: u32,
    /// The slots whose `focusable` answer is another one than in the last frame.
    flipped: Vec<u32>,
}

impl DirtyScratch {
    fn begin_visit(&mut self, capacity: usize) {
        self.stack.clear();
        self.dirty_slots.clear();
        if self.stamp.len() < capacity {
            self.stamp.resize(capacity, 0);
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.stamp.fill(0);
            self.epoch = 1;
        }
    }

    #[inline]
    fn mark_visited(&mut self, index: usize, capacity: usize) -> bool {
        if index >= capacity || self.stamp[index] == self.epoch {
            return false;
        }
        self.stamp[index] = self.epoch;
        true
    }

    /// Writes one element of a column and remembers the slot if that is news.
    #[inline]
    fn settle(&mut self, column: &mut [u8], index: usize, value: u8) {
        if std::mem::replace(&mut column[index], value) != value {
            self.flipped.push(index as u32);
        }
    }
}

/// Fills or incrementally updates an owned per-node column over `capacity` slots from one frame.
/// `incremental_changes` is `Some(changes)` only when [`DeriveInputs`] matched and `out.len() == capacity`.
type DeriveColumn = fn(&mut Vec<u8>, FactFrame<'_>, Option<&ChangeSet>, usize, &mut DirtyScratch);

/// Everything besides a store commit a derived fact may read: the store instance, its
/// capacity, both cascade epochs, the topmost modal and the installed `KeyDown` default action.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DeriveInputs {
    store: u64,
    capacity: usize,
    responsive_epoch: u64,
    interaction_epoch: u64,
    topmost_modal: Option<NodeId>,
    keydown_default_action: bool,
}

impl DeriveInputs {
    fn of(frame: FactFrame<'_>, capacity: usize) -> Self {
        Self {
            store: frame.store.instance_id(),
            capacity,
            responsive_epoch: frame.scene.responsive_epoch(),
            interaction_epoch: frame.scene.interaction_facts_epoch(),
            topmost_modal: frame.scene.topmost_modal(),
            keydown_default_action: frame.has_keydown_default_action,
        }
    }
}

/// An owned derived column or scalar and the inputs it reflects (`None`: never derived, or reset).
#[derive(Default)]
struct DerivedColumn {
    column: Vec<u8>,
    scalar: u32,
    inputs: Option<DeriveInputs>,
}

/// Derives a scalar fact from one frame; `NodeId` scratch is the publisher's grow-only buffer.
type DeriveScalar = fn(FactFrame<'_>, &mut Vec<NodeId>) -> u32;

/// Where a fact's value comes from this frame.
enum FactSource<'a> {
    /// A live per-node column (one byte per element), borrowed zero-copy.
    PerNode(&'a [u8]),
    /// A per-node column the publisher derives into its own grow-only buffer.
    Derived(DeriveColumn),
    /// One scalar `u32` (node id raw value or scalar flag).
    Scalar(u32),
    /// A scalar the publisher derives and keeps until [`DeriveInputs`] change or a commit
    /// `touches` its inputs.
    DerivedScalar { derive: DeriveScalar, touches: fn(&ChangeSet) -> bool },
}

/// The one place a fact's value is derived: one arm per registered fact, no wildcard.
fn source<'a>(fact: SceneFact, frame: FactFrame<'a>) -> FactSource<'a> {
    let scene = frame.scene;
    match fact {
        SceneFact::TopLayerStates => FactSource::PerNode(frame.top_layer_states),
        SceneFact::CloseTarget => FactSource::Scalar(scene.close_request_target().map_or(0, NodeId::raw)),
        SceneFact::TopmostModal => FactSource::Scalar(scene.topmost_modal().map_or(0, NodeId::raw)),
        SceneFact::BoxKinds => FactSource::PerNode(frame.box_kinds),
        SceneFact::Focusable => FactSource::Derived(fill_focusable),
        SceneFact::LayoutDirection => FactSource::Derived(fill_layout_direction),
        SceneFact::BackHandler => FactSource::DerivedScalar {
            derive: |frame, _| u32::from(frame.has_keydown_default_action || store_has_keydown_listener(frame.store)),
            touches: |cs| !cs.removed.is_empty() || cs.table(Interaction::slot()).is_some(),
        },
        SceneFact::ColorScheme => FactSource::DerivedScalar {
            derive: |frame, queue| u32::from(ColorScheme::opt_to_u8(frame.scene.color_scheme(frame.store, queue))),
            touches: color_scheme_inputs_touched,
        },
        SceneFact::FocusTarget => FactSource::Scalar(scene.focus_move().0.map_or(0, NodeId::raw)),
        SceneFact::FocusMoves => FactSource::Scalar(scene.focus_move().1),
    }
}

/// A one-byte-element column as bytes (`#[repr(u8)]` / `u8` elements are the fact's values).
pub(crate) fn column_bytes<T>(column: &[T]) -> &[u8] {
    const { assert!(size_of::<T>() == 1) };
    // SAFETY: `T` is one byte wide (checked above) and plain data, and `as_ptr` is non-null and
    // aligned even for an empty slice; the bytes borrow `column`.
    unsafe { core::slice::from_raw_parts(column.as_ptr().cast::<u8>(), column.len()) }
}

/// The published fact table, the scalar facts and the derived per-node columns it borrows.
pub(crate) struct PublishedFacts {
    table: Box<[NvSceneFact; FACTS]>,
    scalars: Box<[u32; FACTS]>,
    /// One grow-only buffer per fact slot (empty, unallocated, for every non-derived fact).
    derived: [DerivedColumn; FACTS],
    scratch: DirtyScratch,
}

impl PublishedFacts {
    pub(crate) fn new() -> Self {
        Self {
            table: Box::new([NvSceneFact::default(); FACTS]),
            scalars: Box::new([0; FACTS]),
            derived: core::array::from_fn(|_| DerivedColumn::default()),
            scratch: DirtyScratch::default(),
        }
    }

    /// Forgets what every derived column reflects (a new scene epoch): the next publish
    /// re-derives them.
    pub(crate) fn reset_derived(&mut self) {
        self.derived.iter_mut().for_each(|d| d.inputs = None);
    }

    /// Rewrites every fact from `frame` for a store of `capacity` node slots (`None`: the empty
    /// view of an invalidated, zero-capacity frame, which still carries every fact); `changes`:
    /// the frame's committed `ChangeSet` (empty on clean ticks/relayouts). Returns the table
    /// pointer and entry count for `NvSceneView::{facts, fact_count}`.
    pub(crate) fn publish(
        &mut self,
        frame: Option<FactFrame<'_>>,
        changes: Option<&ChangeSet>,
        capacity: usize,
    ) -> (*const NvSceneFact, u32) {
        self.scratch.flipped.clear();
        for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
            self.table[slot] = match frame.map(|frame| (frame, source(fact, frame))) {
                Some((_, FactSource::Scalar(value))) => self.scalar(slot, fact, value),
                Some((frame, FactSource::DerivedScalar { derive, touches })) => {
                    let d = &mut self.derived[slot];
                    let inputs = DeriveInputs::of(frame, capacity);
                    if d.inputs != Some(inputs) || changes.is_none_or(touches) {
                        d.inputs = Some(inputs);
                        d.scalar = derive(frame, &mut self.scratch.stack);
                    }
                    let value = d.scalar;
                    self.scalar(slot, fact, value)
                }
                Some((_, FactSource::PerNode(column))) => per_node(fact, column, capacity),
                Some((frame, FactSource::Derived(derive))) => {
                    let d = &mut self.derived[slot];
                    let inputs = DeriveInputs::of(frame, capacity);
                    let same_inputs = d.inputs == Some(inputs) && d.column.len() == capacity;
                    if !same_inputs {
                        d.inputs = Some(inputs);
                        derive(&mut d.column, frame, None, capacity, &mut self.scratch);
                    } else if let Some(cs) = changes.filter(|cs| !cs.is_empty()) {
                        derive(&mut d.column, frame, Some(cs), capacity, &mut self.scratch);
                    }
                    per_node(fact, &d.column, capacity)
                }
                None if fact.shape() == SceneFactShape::Scalar => self.scalar(slot, fact, 0),
                None => fact.entry(0, core::ptr::null()),
            };
        }
        (self.table.as_ptr(), FACTS as u32)
    }

    /// The slots whose `focusable` fact changed with the last [`Self::publish`]. A host reads it once per view, when
    /// the node is dirty, and what changes it may be far away: a `display: none` ancestor, an overlay, a modal.
    pub(crate) fn flipped(&self) -> &[u32] {
        &self.scratch.flipped
    }

    fn scalar(&mut self, slot: usize, fact: SceneFact, value: u32) -> NvSceneFact {
        self.scalars[slot] = value;
        fact.entry(1, (&raw const self.scalars[slot]).cast::<u8>())
    }

    #[inline]
    pub(crate) fn matches_empty(&self, facts: *const NvSceneFact, count: u32) -> bool {
        facts == self.table.as_ptr() && count as usize == FACTS
    }

    /// `true` while `(facts, count)` is this table and its borrowed per-node entries still point
    /// at `frame`'s live columns for `capacity` slots (the published view's pointer-drift check;
    /// owned columns cannot drift).
    pub(crate) fn matches(
        &self,
        facts: *const NvSceneFact,
        count: u32,
        frame: FactFrame<'_>,
        capacity: usize,
    ) -> bool {
        facts == self.table.as_ptr()
            && count as usize == FACTS
            && SceneFact::ALL.into_iter().enumerate().all(|(slot, fact)| match source(fact, frame) {
                FactSource::PerNode(column) => {
                    self.table[slot].data == per_node_slab(column, capacity, fact.elem().stride() as usize).0
                }
                FactSource::Derived(_) | FactSource::Scalar(_) | FactSource::DerivedScalar { .. } => true,
            })
    }
}

fn store_has_keydown_listener(store: &NodeStore) -> bool {
    let Some(storage) = store.table_storage(Interaction::slot()) else {
        return false;
    };
    storage.owners.iter().any(|&id| {
        store.is_live(id)
            && store
                .try_row::<Interaction>(id)
                .is_some_and(|i| i.listeners().contains(InteractionEvent::KeyDown))
    })
}

/// A per-node fact's entry over `column`'s first `capacity * stride` bytes.
fn per_node(fact: SceneFact, column: &[u8], capacity: usize) -> NvSceneFact {
    let (data, count) = per_node_slab(column, capacity, fact.elem().stride() as usize);
    fact.entry(count as u32, data)
}

/// A per-node column's `(data, count)` slab over `capacity` store slots. Every column covers
/// every store slot after each commit; were one ever shorter than `capacity * stride`, the fact
/// gets a null, empty slab that every reader rejects instead of an over-read.
fn per_node_slab(column: &[u8], capacity: usize, stride: usize) -> (*const u8, usize) {
    let need = capacity.saturating_mul(stride);
    debug_assert!(column.len() >= need, "per-node fact columns cover every store slot");
    if capacity == 0 || column.len() < need {
        return (core::ptr::null(), 0);
    }
    (slab_ptr(column), capacity)
}

/// Returns `true` when tree topology or cascade-rule tables changed, requiring a full column pass.
#[inline]
fn needs_full_cascade_rederive(changes: &ChangeSet) -> bool {
    !changes.created.is_empty()
        || !changes.removed.is_empty()
        || !changes.children.is_empty()
        || changes.table(Responsive::slot()).is_some()
}

#[inline]
fn push_table_all(changes: &ChangeSet, slot: TableSlot, stack: &mut Vec<NodeId>) {
    if let Some(td) = changes.table(slot) {
        stack.extend_from_slice(&td.nodes);
        stack.extend_from_slice(&td.detached);
    }
}

/// Adds to `stack` every node whose row of the table at `slot` changed in one of the words of
/// `mask`, or went away.
#[inline]
pub(crate) fn push_table_masked(changes: &ChangeSet, slot: TableSlot, mask: u32, stack: &mut Vec<NodeId>) {
    if let Some(td) = changes.table(slot) {
        for (&id, &m) in td.nodes.iter().zip(&td.masks) {
            if (m & mask) != 0 {
                stack.push(id);
            }
        }
        stack.extend_from_slice(&td.detached);
    }
}

/// The `NV_FOCUSABLE_*` of a slot: `nativeview_engine::is_focusable_node` (the one rule engine focus
/// moves read too) under the scene's cascade, and [`marks_own_focus`].
fn focusable(store: &NodeStore, oracle: &StyleCascade<'_, DynLayoutEngine>, id: Option<NodeId>) -> u8 {
    let Some(id) = id.filter(|&id| nativeview_engine::is_focusable_node(store, oracle, id)) else {
        return NV_FOCUSABLE_NONE;
    };
    if style_rules_of(store, id).is_some_and(marks_own_focus) {
        NV_FOCUSABLE_OWN_MARK
    } else {
        NV_FOCUSABLE_HOST_MARK
    }
}

/// Whether a style says how the focus of its node looks, also that it shows nothing. That takes a rule that holds
/// whenever the node has the focus: with one that also asks for the pointer, a width or a theme, people would see no
/// mark at all where that does not hold. And the rule has to change the look, not only who is on top.
fn marks_own_focus(rules: StyleRulesView<'_>) -> bool {
    const FOCUS: InteractionState =
        InteractionState::FOCUS.union(InteractionState::FOCUS_VISIBLE).union(InteractionState::FOCUS_WITHIN);
    rules.iter().any(|rule| {
        let on_focus = rule.predicate.only_self_states().is_some_and(|states| !states.is_empty() && FOCUS.contains(states));
        on_focus
            && rule.patch.tables().any(|table| {
                let unseen = match table.key() {
                    key if key == Visual::DESC.key => Visual::Z_INDEX.word_mask(),
                    key if key == Interaction::DESC.key || key == Accessibility::DESC.key => u32::MAX,
                    _ => 0,
                };
                table.ops().any(|op| unseen & (1 << op.word()) == 0)
            })
    })
}

/// The `focusable` fact over `capacity` slots ([`focusable`]). When `changes` is `Some` and structure /
/// cascade rules / `DeriveInputs` are unchanged, re-derives strictly the dirty subtrees whose
/// `Interaction`, `Layout::display`, `Visual::visibility`, `Overlay`, or the role or `until_found` of
/// `Accessibility` changed (O(1) skip on unrelated commits; 0 steady-state allocations).
fn fill_focusable(
    out: &mut Vec<u8>,
    frame: FactFrame<'_>,
    changes: Option<&ChangeSet>,
    capacity: usize,
    scratch: &mut DirtyScratch,
) {
    let (store, oracle) = (frame.store, frame.scene.style_cascade());
    if let Some(cs) = changes
        && !needs_full_cascade_rederive(cs)
    {
        scratch.begin_visit(capacity);
        push_table_all(cs, Interaction::slot(), &mut scratch.stack);
        push_table_masked(cs, Layout::slot(), LAYOUT_DISPLAY_MASK, &mut scratch.stack);
        push_table_masked(cs, Visual::slot(), VISUAL_VISIBILITY_MASK, &mut scratch.stack);
        push_table_all(cs, Overlay::slot(), &mut scratch.stack);
        push_table_masked(cs, Accessibility::slot(), ACCESSIBILITY_FOCUS_MASK, &mut scratch.stack);
        while let Some(id) = scratch.stack.pop() {
            let idx = id.index();
            if !scratch.mark_visited(idx, capacity) {
                continue;
            }
            scratch.settle(out, idx, focusable(store, &oracle, store.id_at(idx)));
            if store.is_live(id) {
                scratch.stack.extend_from_slice(store.children(id));
            }
        }
        return;
    }

    out.resize(capacity, NV_FOCUSABLE_NONE);
    for index in 0..capacity {
        scratch.settle(out, index, focusable(store, &oracle, store.id_at(index)));
    }
}

/// Resolves `out[start]` (and any unresolved ancestors along its `Direction::Inherit` chain) in
/// O(depth) with zero heap allocations.
fn resolve_direction_slot(
    out: &mut [u8],
    store: &NodeStore,
    cascade: &StyleCascade<'_, DynLayoutEngine>,
    capacity: usize,
    start: usize,
) {
    if out[start] != DIR_UNRESOLVED {
        return;
    }
    let mut chain = [0usize; nativeview_layout::MAX_TREE_DEPTH];
    let mut depth = 0usize;
    let mut cur = start;
    let resolved = loop {
        if out[cur] != DIR_UNRESOLVED {
            break out[cur];
        }
        let Some(id) = store.id_at(cur) else {
            out[cur] = NV_LAYOUT_DIR_LTR;
            break NV_LAYOUT_DIR_LTR;
        };
        match cascade.own_direction(store, id) {
            Direction::Ltr => {
                out[cur] = NV_LAYOUT_DIR_LTR;
                break NV_LAYOUT_DIR_LTR;
            }
            Direction::Rtl => {
                out[cur] = NV_LAYOUT_DIR_RTL;
                break NV_LAYOUT_DIR_RTL;
            }
            Direction::Inherit => {
                if depth == chain.len() {
                    break NV_LAYOUT_DIR_LTR;
                }
                chain[depth] = cur;
                depth += 1;
                match store.parent(id) {
                    Some(p) if p != id && p.index() < capacity => {
                        let pi = p.index();
                        if chain[..depth].contains(&pi) {
                            break NV_LAYOUT_DIR_LTR;
                        }
                        cur = pi;
                    }
                    _ => break NV_LAYOUT_DIR_LTR,
                }
            }
        }
    };
    for &slot in &chain[..depth] {
        out[slot] = resolved;
    }
}

/// The `layout_direction` fact over `capacity` slots (`NV_LAYOUT_DIR_LTR = 0`,
/// `NV_LAYOUT_DIR_RTL = 1`): O(dirty subtree) incremental or O(capacity) full zero-allocation
/// memoized resolution of inherited `Layout::direction` through the scene's `StyleCascade`.
fn fill_layout_direction(
    out: &mut Vec<u8>,
    frame: FactFrame<'_>,
    changes: Option<&ChangeSet>,
    capacity: usize,
    scratch: &mut DirtyScratch,
) {
    let (store, cascade) = (frame.store, frame.scene.style_cascade());
    if let Some(cs) = changes
        && !needs_full_cascade_rederive(cs)
    {
        scratch.begin_visit(capacity);
        push_table_masked(cs, Layout::slot(), LAYOUT_DIRECTION_MASK, &mut scratch.stack);
        if scratch.stack.is_empty() {
            return;
        }
        while let Some(id) = scratch.stack.pop() {
            let idx = id.index();
            if !scratch.mark_visited(idx, capacity) {
                continue;
            }
            out[idx] = DIR_UNRESOLVED;
            scratch.dirty_slots.push(idx);
            if store.is_live(id) {
                scratch.stack.extend_from_slice(store.children(id));
            }
        }
        for &start in &scratch.dirty_slots {
            resolve_direction_slot(out, store, &cascade, capacity, start);
        }
        debug_assert!(out.iter().all(|&b| b <= NV_LAYOUT_DIR_RTL));
        return;
    }

    out.clear();
    out.resize(capacity, DIR_UNRESOLVED);
    for start in 0..capacity {
        resolve_direction_slot(out, store, &cascade, capacity, start);
    }
    debug_assert!(out.iter().all(|&b| b <= NV_LAYOUT_DIR_RTL));
}
