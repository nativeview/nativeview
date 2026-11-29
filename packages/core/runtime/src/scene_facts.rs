//! `NveSceneView::facts` publication ([INV:scene-facts-registered]): one exhaustive `match` over
//! [`SceneFact::ALL`] fills the table, so every registered fact is published every frame and an
//! unpublished fact cannot exist. Scalar facts live in a boxed array whose address never moves
//! with the surface, so the table's borrowed pointers stay valid until the next publish.
//! Zero per-frame allocations.

use nve_abi::{slab_ptr, NodeId, NveSceneFact, SceneFact};
use nve_layout::{DynLayoutEngine, LaidOutScene};
use nve_tables::tables::TopLayerState;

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

    /// Rewrites every fact from `scene` for a store of `capacity` node slots (`None`: the empty
    /// view of an invalidated, zero-capacity frame, which still carries every fact); returns the
    /// table pointer and entry count for `NveSceneView::{facts, fact_count}`.
    pub(crate) fn publish(
        &mut self,
        scene: Option<&LaidOutScene<DynLayoutEngine>>,
        capacity: usize,
    ) -> (*const NveSceneFact, u32) {
        for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
            self.table[slot] = match fact {
                SceneFact::TopLayerStates => {
                    let data = scene.map_or(core::ptr::null(), |s| top_layer_states_ptr(s.top_layer().states(), capacity));
                    fact.entry(if data.is_null() { 0 } else { capacity as u32 }, data)
                }
                SceneFact::CloseTarget => self.scalar(slot, fact, scene.and_then(|s| s.close_request_target())),
                SceneFact::TopmostModal => self.scalar(slot, fact, scene.and_then(|s| s.topmost_modal())),
            };
        }
        (self.table.as_ptr(), FACTS as u32)
    }

    fn scalar(&mut self, slot: usize, fact: SceneFact, node: Option<NodeId>) -> NveSceneFact {
        self.scalars[slot] = node.map_or(0, NodeId::raw);
        fact.entry(1, (&raw const self.scalars[slot]).cast::<u8>())
    }

    /// `true` while `(facts, count)` is this table and its top-layer column still borrows
    /// `scene`'s live states for `capacity` slots (the published view's pointer-drift check).
    pub(crate) fn matches(
        &self,
        facts: *const NveSceneFact,
        count: u32,
        scene: &LaidOutScene<DynLayoutEngine>,
        capacity: usize,
    ) -> bool {
        let slot = SceneFact::ALL.iter().position(|&f| f == SceneFact::TopLayerStates).unwrap_or(0);
        facts == self.table.as_ptr()
            && count as usize == FACTS
            && self.table[slot].data == top_layer_states_ptr(scene.top_layer().states(), capacity)
    }
}

/// The `top_layer_states` fact: the layout engine's `TopLayerIndex::states()` column itself
/// (`#[repr(u8)]` discriminants are the `NVE_TOP_LAYER_STATE_*` values), zero-copy. The index
/// covers every store slot after each commit; were it ever shorter than `capacity`, the fact gets
/// a null, empty slab that every reader rejects instead of an over-read.
fn top_layer_states_ptr(states: &[TopLayerState], capacity: usize) -> *const u8 {
    debug_assert!(states.len() >= capacity, "TopLayerIndex must cover every store slot");
    if capacity == 0 || states.len() < capacity {
        return core::ptr::null();
    }
    slab_ptr(states).cast::<u8>()
}
