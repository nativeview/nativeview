//! `NvSceneView::facts` publication ([INV:scene-facts-registered]): [`source`] is the one
//! exhaustive `match` over [`SceneFact`] that says where each fact's value comes from; publishing
//! and the published view's drift check both read it, so every registered fact is published every
//! frame and an unpublished fact cannot exist. Scalar facts live in a boxed array whose address
//! never moves with the surface, so the table's borrowed pointers stay valid until the next
//! publish. Derived per-node columns (`focusable`) are owned and grow-only (zero per-frame
//! allocations once the store stops growing) and re-derived only when their inputs change
//! ([`DeriveInputs`] or a store commit): scrolling, animation and relayout of a stable scene
//! republish them untouched.

use nativeview_abi::{
    slab_ptr, NodeId, NvSceneFact, SceneFact, SceneFactShape, NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_RTL,
};
use nativeview_layout::{DynLayoutEngine, LaidOutScene};
use nativeview_store::NodeStore;
use nativeview_tables::tables::Direction;

const FACTS: usize = SceneFact::ALL.len();

/// One frame's inputs of the fact table.
#[derive(Clone, Copy)]
pub(crate) struct FactFrame<'a> {
    pub scene: &'a LaidOutScene<DynLayoutEngine>,
    pub store: &'a NodeStore,
    /// The delta's `box_kinds` column.
    pub box_kinds: &'a [u8],
}

/// Fills an owned per-node column over `capacity` slots from one frame (`reset` is `true` on the
/// first publish after creation, scene-epoch reset, or store instance swap).
type DeriveColumn = fn(&mut Vec<u8>, FactFrame<'_>, usize, bool);

/// Everything besides a store commit a derived column may read: the store instance, its
/// capacity, both cascade epochs and the topmost modal.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DeriveInputs {
    store: u64,
    capacity: usize,
    responsive_epoch: u64,
    interaction_epoch: u64,
    topmost_modal: Option<NodeId>,
}

impl DeriveInputs {
    fn of(frame: FactFrame<'_>, capacity: usize) -> Self {
        Self {
            store: frame.store.instance_id(),
            capacity,
            responsive_epoch: frame.scene.responsive_epoch(),
            interaction_epoch: frame.scene.interaction_epoch(),
            topmost_modal: frame.scene.topmost_modal(),
        }
    }
}

/// An owned derived column and the inputs it reflects (`None`: never derived, or reset).
#[derive(Default)]
struct DerivedColumn {
    column: Vec<u8>,
    inputs: Option<DeriveInputs>,
}

/// Where a fact's value comes from this frame.
enum FactSource<'a> {
    /// A live per-node column (one byte per element), borrowed zero-copy.
    PerNode(&'a [u8]),
    /// A per-node column the publisher derives into its own grow-only buffer.
    Derived(DeriveColumn),
    /// One node id (`None`: `0`).
    Scalar(Option<NodeId>),
}

/// The one place a fact's value is derived: one arm per registered fact, no wildcard.
fn source<'a>(fact: SceneFact, frame: FactFrame<'a>) -> FactSource<'a> {
    let scene = frame.scene;
    match fact {
        SceneFact::TopLayerStates => FactSource::PerNode(column_bytes(scene.top_layer().states())),
        SceneFact::CloseTarget => FactSource::Scalar(scene.close_request_target()),
        SceneFact::TopmostModal => FactSource::Scalar(scene.topmost_modal()),
        SceneFact::BoxKinds => FactSource::PerNode(frame.box_kinds),
        SceneFact::Focusable => FactSource::Derived(fill_focusable),
        SceneFact::LayoutDirection => FactSource::Derived(fill_layout_direction),
    }
}

/// A one-byte-element column as bytes (`#[repr(u8)]` / `u8` elements are the fact's values).
fn column_bytes<T>(column: &[T]) -> &[u8] {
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
}

impl PublishedFacts {
    pub(crate) fn new() -> Self {
        Self {
            table: Box::new([NvSceneFact::default(); FACTS]),
            scalars: Box::new([0; FACTS]),
            derived: core::array::from_fn(|_| DerivedColumn::default()),
        }
    }

    /// Forgets what every derived column reflects (a new scene epoch): the next publish
    /// re-derives them.
    pub(crate) fn reset_derived(&mut self) {
        self.derived.iter_mut().for_each(|d| d.inputs = None);
    }

    /// Rewrites every fact from `frame` for a store of `capacity` node slots (`None`: the empty
    /// view of an invalidated, zero-capacity frame, which still carries every fact); `committed`:
    /// the frame's store commit changed anything (derived columns re-derive). Returns the table
    /// pointer and entry count for `NvSceneView::{facts, fact_count}`.
    pub(crate) fn publish(
        &mut self,
        frame: Option<FactFrame<'_>>,
        committed: bool,
        capacity: usize,
    ) -> (*const NvSceneFact, u32) {
        for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
            self.table[slot] = match frame.map(|frame| (frame, source(fact, frame))) {
                Some((_, FactSource::Scalar(node))) => self.scalar(slot, fact, node),
                Some((_, FactSource::PerNode(column))) => per_node(fact, column, capacity),
                Some((frame, FactSource::Derived(derive))) => {
                    let d = &mut self.derived[slot];
                    let inputs = DeriveInputs::of(frame, capacity);
                    let reset = d.inputs.is_none_or(|prev| prev.store != inputs.store);
                    if committed || d.inputs != Some(inputs) {
                        d.inputs = Some(inputs);
                        derive(&mut d.column, frame, capacity, reset);
                    }
                    per_node(fact, &d.column, capacity)
                }
                None if fact.shape() == SceneFactShape::Scalar => self.scalar(slot, fact, None),
                None => fact.entry(0, core::ptr::null()),
            };
        }
        (self.table.as_ptr(), FACTS as u32)
    }

    fn scalar(&mut self, slot: usize, fact: SceneFact, node: Option<NodeId>) -> NvSceneFact {
        self.scalars[slot] = node.map_or(0, NodeId::raw);
        fact.entry(1, (&raw const self.scalars[slot]).cast::<u8>())
    }

    #[inline]
    pub(crate) fn matches_empty(&self, facts: *const NvSceneFact, count: u32) -> bool {
        facts == self.table.as_ptr() && count as usize == FACTS
    }

    /// `true` while `(facts, count)` is this table and its borrowed per-node entries still point
    /// at `frame`'s live columns for `capacity` slots (the published view's pointer-drift check;
    /// owned columns cannot drift).
    pub(crate) fn matches(&self, facts: *const NvSceneFact, count: u32, frame: FactFrame<'_>, capacity: usize) -> bool {
        facts == self.table.as_ptr()
            && count as usize == FACTS
            && SceneFact::ALL.into_iter().enumerate().all(|(slot, fact)| match source(fact, frame) {
                FactSource::PerNode(column) => {
                    self.table[slot].data == per_node_slab(column, capacity, fact.elem().stride() as usize).0
                }
                FactSource::Derived(_) | FactSource::Scalar(_) => true,
            })
    }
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

/// The `focusable` fact over `capacity` slots: `nativeview_engine::is_focusable_node` (the one rule
/// engine focus moves read too) under the scene's cascade, once per slot. Focusability folds
/// subtree inputs (an ancestor's `display: none`, `disabled`, `visibility: hidden`, a closed
/// overlay, modal inertness), so a change re-derives every slot.
fn fill_focusable(out: &mut Vec<u8>, frame: FactFrame<'_>, capacity: usize, _reset: bool) {
    out.clear();
    out.resize(capacity, 0);
    let (store, oracle) = (frame.store, frame.scene.style_cascade());
    for (index, f) in out.iter_mut().enumerate() {
        *f = store.id_at(index).is_some_and(|id| nativeview_engine::is_focusable_node(store, &oracle, id)) as u8;
    }
}

/// The `layout_direction` fact over `capacity` slots (`NV_LAYOUT_DIR_LTR = 0`,
/// `NV_LAYOUT_DIR_RTL = 1`): O(capacity), zero-allocation memoized resolution of inherited
/// `Layout::direction` through the scene's `StyleCascade`.
fn fill_layout_direction(out: &mut Vec<u8>, frame: FactFrame<'_>, capacity: usize, _reset: bool) {
    const UNRESOLVED: u8 = 0xFF;
    out.clear();
    out.resize(capacity, UNRESOLVED);
    let (store, cascade) = (frame.store, frame.scene.style_cascade());
    let mut chain = [0usize; nativeview_layout::MAX_TREE_DEPTH];
    for start in 0..capacity {
        if out[start] != UNRESOLVED {
            continue;
        }
        let mut depth = 0usize;
        let mut cur = start;
        let resolved = loop {
            if out[cur] != UNRESOLVED {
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
    debug_assert!(out.iter().all(|&b| b <= NV_LAYOUT_DIR_RTL));
}


