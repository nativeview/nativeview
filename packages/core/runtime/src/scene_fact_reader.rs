//! The Rust `SceneReader` of `NveSceneView::facts` ([INV:scene-facts-registered]): the same
//! ingress validation the generated host readers apply (identity, stride, element count per
//! shape, non-null data), so Rust consumers never index the table or hand-compute offsets.
//! Zero allocations.

use nve_abi::{NodeId, SceneFact, SceneFactShape};

use crate::surface::SceneReadGuard;

impl SceneReadGuard<'_> {
    /// `fact`'s published bytes (`count * stride`), or `None` when the table does not carry it
    /// in its registered shape (an empty per-node slab of a zero-capacity frame included).
    pub fn fact(&self, fact: SceneFact) -> Option<&[u8]> {
        let v = self.view();
        if v.facts.is_null() || v.fact_count as usize > nve_abi::NVE_SCENE_FACT_MAX as usize {
            return None;
        }
        // SAFETY: the guard holds the scene reader lock; the runtime publishes `fact_count`
        // entries at `facts` until `scene_release`.
        let table = unsafe { core::slice::from_raw_parts(v.facts, v.fact_count as usize) };
        let entry = table.iter().find(|e| e.fact_id.0 == fact.id())?;
        let count = match fact.shape() {
            SceneFactShape::PerNode => v.node_capacity,
            SceneFactShape::Scalar => 1,
        };
        if entry.stride != fact.elem().stride() || entry.count != count || count == 0 || entry.data.is_null() {
            return None;
        }
        // SAFETY: as above; a validated entry borrows `count * stride` bytes until release.
        Some(unsafe { core::slice::from_raw_parts(entry.data, (entry.count * entry.stride) as usize) })
    }

    /// A scalar node-id fact (`None`: not published, or `0`).
    pub fn fact_node(&self, fact: SceneFact) -> Option<NodeId> {
        let bytes: [u8; 4] = self.fact(fact)?.try_into().ok()?;
        NodeId::from_raw(u32::from_le_bytes(bytes))
    }
}
