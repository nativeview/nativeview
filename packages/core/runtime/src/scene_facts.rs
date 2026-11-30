//! `NveSceneView::facts` publication ([INV:scene-facts-registered]): one exhaustive `match` over
//! [`SceneFact::ALL`] fills the table, so every registered fact is published every frame and an
//! unpublished fact cannot exist. Scalar facts live in a boxed array whose address never moves
//! with the surface, so the table's borrowed pointers stay valid until the next publish.
//! Zero per-frame allocations.

use nve_abi::{slab_ptr, NodeId, NveSceneFact, SceneFact};
use nve_layout::{DynLayoutEngine, LaidOutScene};

const FACTS: usize = SceneFact::ALL.len();

/// The published fact table and the scalar facts it borrows.
pub(crate) struct PublishedFacts {
    table: Box<[NveSceneFact; FACTS]>,
    scalars: Box<[u32; FACTS]>,
}

impl PublishedFacts {
    pub(crate) fn new() -> Self {
        Self { table: Box::new([NveSceneFact::default(); FACTS]), scalars: Box::new([0; FACTS]) }
    }

    /// Rewrites every fact from `scene` and the delta's `box_kinds` for a store of `capacity`
    /// node slots (`None`: the empty view of an invalidated, zero-capacity frame, which still
    /// carries every fact); returns the table pointer and entry count for
    /// `NveSceneView::{facts, fact_count}`.
    pub(crate) fn publish(
        &mut self,
        scene: Option<(&LaidOutScene<DynLayoutEngine>, &[u8])>,
        capacity: usize,
    ) -> (*const NveSceneFact, u32) {
        for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
            self.table[slot] = match fact {
                SceneFact::TopLayerStates => {
                    per_node(fact, scene.map(|(s, _)| per_node_ptr(s.top_layer().states(), capacity)))
                }
                SceneFact::CloseTarget => self.scalar(slot, fact, scene.and_then(|(s, _)| s.close_request_target())),
                SceneFact::TopmostModal => self.scalar(slot, fact, scene.and_then(|(s, _)| s.topmost_modal())),
                SceneFact::BoxKinds => per_node(fact, scene.map(|(_, kinds)| per_node_ptr(kinds, capacity))),
            };
        }
        (self.table.as_ptr(), FACTS as u32)
    }

    fn scalar(&mut self, slot: usize, fact: SceneFact, node: Option<NodeId>) -> NveSceneFact {
        self.scalars[slot] = node.map_or(0, NodeId::raw);
        fact.entry(1, (&raw const self.scalars[slot]).cast::<u8>())
    }

    /// `true` while `(facts, count)` is this table and its per-node columns still borrow
    /// `scene`'s live top-layer states and `box_kinds` for `capacity` slots (the published view's
    /// pointer-drift check).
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
                SceneFact::CloseTarget | SceneFact::TopmostModal => true,
            })
    }
}

/// A per-node fact's entry over `(data, count)` (`None`: the empty slab).
fn per_node(fact: SceneFact, column: Option<(*const u8, usize)>) -> NveSceneFact {
    let (data, count) = column.unwrap_or((core::ptr::null(), 0));
    fact.entry(count as u32, data)
}

/// A per-node fact column borrowed zero-copy (`#[repr(u8)]` / `u8` elements are the fact's
/// values): the layout engine's `TopLayerIndex::states()`, the delta's `box_kinds`. Both cover
/// every store slot after each commit; were one ever shorter than `capacity`, the fact gets a
/// null, empty slab that every reader rejects instead of an over-read.
fn per_node_ptr<T>(column: &[T], capacity: usize) -> (*const u8, usize) {
    const { assert!(size_of::<T>() == 1) };
    debug_assert!(column.len() >= capacity, "per-node fact columns cover every store slot");
    if capacity == 0 || column.len() < capacity {
        return (core::ptr::null(), 0);
    }
    (slab_ptr(column).cast::<u8>(), capacity)
}
