//! `NveSceneView::facts` publication ([INV:scene-facts-registered]): one exhaustive `match` over
//! [`SceneFact::ALL`] fills the table, so every registered fact is published every frame and an
//! unpublished fact cannot exist. Scalar facts live in a boxed array whose address never moves
//! with the surface, so the table's borrowed pointers stay valid until the next publish. Owned
//! per-node columns (`focusable`) are grow-only: zero per-frame allocations once the store stops
//! growing.

use nve_abi::{slab_ptr, NodeId, NveSceneFact, SceneFact};
use nve_layout::{DynLayoutEngine, LaidOutScene};
use nve_store::NodeStore;

const FACTS: usize = SceneFact::ALL.len();

/// One frame's inputs of the fact table.
#[derive(Clone, Copy)]
pub(crate) struct FactFrame<'a> {
    pub scene: &'a LaidOutScene<DynLayoutEngine>,
    pub store: &'a NodeStore,
    /// The delta's `box_kinds` column.
    pub box_kinds: &'a [u8],
}

/// The published fact table, the scalar facts and the owned per-node columns it borrows.
pub(crate) struct PublishedFacts {
    table: Box<[NveSceneFact; FACTS]>,
    scalars: Box<[u32; FACTS]>,
    focusable: Vec<u8>,
}

impl PublishedFacts {
    pub(crate) fn new() -> Self {
        Self {
            table: Box::new([NveSceneFact::default(); FACTS]),
            scalars: Box::new([0; FACTS]),
            focusable: Vec::new(),
        }
    }

    /// Rewrites every fact from `frame` for a store of `capacity` node slots (`None`: the empty
    /// view of an invalidated, zero-capacity frame, which still carries every fact); returns the
    /// table pointer and entry count for `NveSceneView::{facts, fact_count}`.
    pub(crate) fn publish(&mut self, frame: Option<FactFrame<'_>>, capacity: usize) -> (*const NveSceneFact, u32) {
        let scene = frame.map(|f| f.scene);
        for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
            self.table[slot] = match fact {
                SceneFact::TopLayerStates => {
                    per_node(fact, scene.map(|s| per_node_ptr(s.top_layer().states(), capacity)))
                }
                SceneFact::CloseTarget => self.scalar(slot, fact, scene.and_then(|s| s.close_request_target())),
                SceneFact::TopmostModal => self.scalar(slot, fact, scene.and_then(|s| s.topmost_modal())),
                SceneFact::BoxKinds => per_node(fact, frame.map(|f| per_node_ptr(f.box_kinds, capacity))),
                SceneFact::Focusable => {
                    let focusable = &mut self.focusable;
                    per_node(
                        fact,
                        frame.map(|f| {
                            fill_focusable(focusable, f, capacity);
                            per_node_ptr(focusable, capacity)
                        }),
                    )
                }
            };
        }
        (self.table.as_ptr(), FACTS as u32)
    }

    fn scalar(&mut self, slot: usize, fact: SceneFact, node: Option<NodeId>) -> NveSceneFact {
        self.scalars[slot] = node.map_or(0, NodeId::raw);
        fact.entry(1, (&raw const self.scalars[slot]).cast::<u8>())
    }

    /// `true` while `(facts, count)` is this table and its borrowed per-node columns still point
    /// at `scene`'s live top-layer states and `box_kinds` for `capacity` slots (the published
    /// view's pointer-drift check; owned columns cannot drift).
    pub(crate) fn matches(
        &self,
        facts: *const NveSceneFact,
        count: u32,
        scene: &LaidOutScene<DynLayoutEngine>,
        box_kinds: &[u8],
        capacity: usize,
    ) -> bool {
        facts == self.table.as_ptr()
            && count as usize == FACTS
            && SceneFact::ALL.into_iter().enumerate().all(|(slot, fact)| match fact {
                SceneFact::TopLayerStates => {
                    self.table[slot].data == per_node_ptr(scene.top_layer().states(), capacity).0
                }
                SceneFact::BoxKinds => self.table[slot].data == per_node_ptr(box_kinds, capacity).0,
                SceneFact::CloseTarget | SceneFact::TopmostModal | SceneFact::Focusable => true,
            })
    }
}

/// A per-node fact's entry over `(data, count)` (`None`: the empty slab).
fn per_node(fact: SceneFact, column: Option<(*const u8, usize)>) -> NveSceneFact {
    let (data, count) = column.unwrap_or((core::ptr::null(), 0));
    fact.entry(count as u32, data)
}

/// A per-node fact column (`#[repr(u8)]` / `u8` elements are the fact's values): the layout
/// engine's `TopLayerIndex::states()` and the delta's `box_kinds` (zero-copy), the owned
/// `focusable` column. All cover every store slot after each commit; were one ever shorter than
/// `capacity`, the fact gets a null, empty slab that every reader rejects instead of an over-read.
fn per_node_ptr<T>(column: &[T], capacity: usize) -> (*const u8, usize) {
    const { assert!(size_of::<T>() == 1) };
    debug_assert!(column.len() >= capacity, "per-node fact columns cover every store slot");
    if capacity == 0 || column.len() < capacity {
        return (core::ptr::null(), 0);
    }
    (slab_ptr(column).cast::<u8>(), capacity)
}

/// The `focusable` fact over `capacity` slots: `nve_engine::is_focusable_node` under the scene's
/// cascaded style (`display` from `@media` / `@container` / state rules). The cheap self test
/// runs first, so the O(depth) ancestor checks only run for the few self-focusable nodes.
fn fill_focusable(out: &mut Vec<u8>, frame: FactFrame<'_>, capacity: usize) {
    out.clear();
    out.resize(capacity, 0);
    let (store, oracle) = (frame.store, frame.scene.style_cascade());
    for (index, f) in out.iter_mut().enumerate() {
        *f = store.id_at(index).is_some_and(|id| {
            nve_engine::is_focusable_self(store, id) && nve_engine::is_focusable_node(store, &oracle, id)
        }) as u8;
    }
}
