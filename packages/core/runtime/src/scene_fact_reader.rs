//! The Rust `SceneReader` of `NvSceneView::facts` ([INV:scene-facts-registered]), with the
//! generated host resolvers' semantics: the table is resolved lazily once per acquired view and
//! rejected as a whole on a bad table (`fact_count > NV_SCENE_FACT_MAX`, null table), an unknown
//! or duplicate id, a missing fact, a `stride` / `count` other than the registered shape, null
//! data, or an element out of range (a per-node `u8` above its maximum, a scalar node id outside
//! `node_capacity` or — when `rows` is non-null — not `LIVE` with matching generation). Reads are
//! O(1) after. Zero allocations.

use nativeview_abi::codec::ByteReader;
use nativeview_abi::{
    NodeId, NvSceneView, SceneFact, SceneFactElem, SceneFactShape, NV_NODE_ROW_FLAG_LIVE,
    NV_SCENE_FACT_MAX,
};

use crate::surface::SceneReadGuard;

const FACTS: usize = SceneFact::ALL.len();
const _: () = assert!(FACTS > 0 && FACTS <= NV_SCENE_FACT_MAX as usize && FACTS <= 32);

/// Why a published fact table was rejected (the generated host resolvers' `SceneFactError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneFactError {
    /// `fact_count > NV_SCENE_FACT_MAX`, or a non-empty table at null.
    Table,
    /// An entry whose `fact_id` no registered fact has.
    Unknown,
    /// Two entries for one fact.
    Duplicate,
    /// A registered fact without an entry.
    Missing,
    /// `stride` or `count` other than the fact's.
    Shape,
    /// `count > 0` at null `data`.
    NullData,
    /// An element out of the fact's range.
    Value,
}

/// A resolved table: each fact's validated `(data, byte length)`, indexed by its `ALL` position.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ResolvedFacts([(*const u8, usize); FACTS]);

impl ResolvedFacts {
    /// Validates `v`'s fact table.
    ///
    /// # Safety
    /// `v`'s `facts` table and every entry's `data` must be readable (the reader lock is held).
    pub(crate) unsafe fn resolve(v: &NvSceneView) -> Result<Self, SceneFactError> {
        if v.fact_count > NV_SCENE_FACT_MAX || (v.fact_count != 0 && v.facts.is_null()) {
            return Err(SceneFactError::Table);
        }
        let table = if v.fact_count == 0 {
            &[][..]
        } else {
            // SAFETY: non-null, `fact_count <= NV_SCENE_FACT_MAX` entries published until release.
            unsafe { core::slice::from_raw_parts(v.facts, v.fact_count as usize) }
        };
        let mut out = [(core::ptr::null(), 0usize); FACTS];
        let mut seen = 0u32;
        for entry in table {
            let fact = SceneFact::ALL.into_iter().find(|f| f.id() == entry.fact_id.0).ok_or(SceneFactError::Unknown)?;
            let slot = fact as usize;
            if seen & (1 << slot) != 0 {
                return Err(SceneFactError::Duplicate);
            }
            seen |= 1 << slot;
            let count = match fact.shape() {
                SceneFactShape::PerNode => v.node_capacity,
                SceneFactShape::Scalar => 1,
            };
            if entry.stride != fact.elem().stride() || entry.count != count {
                return Err(SceneFactError::Shape);
            }
            if entry.count == 0 {
                continue;
            }
            if entry.data.is_null() {
                return Err(SceneFactError::NullData);
            }
            let len = entry
                .count
                .checked_mul(entry.stride)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(SceneFactError::Shape)?;
            // SAFETY: a validated entry borrows `count * stride` bytes until release.
            let bytes = unsafe { core::slice::from_raw_parts(entry.data, len) };
            let in_range = match fact.elem() {
                SceneFactElem::U8 { max } => bytes.iter().all(|&b| b <= max),
                SceneFactElem::NodeId => {
                    let raw = scalar_u32(bytes).ok_or(SceneFactError::Shape)?;
                    if raw == 0 {
                        true
                    } else if let Some(id) = NodeId::from_raw(raw) {
                        let idx = id.index();
                        if idx >= v.node_capacity as usize {
                            false
                        } else if !v.rows.is_null() {
                            // SAFETY: `v.rows` has `v.node_capacity` entries while the reader lock is held.
                            let row = unsafe { &*v.rows.add(idx) };
                            (row.flags & NV_NODE_ROW_FLAG_LIVE) != 0 && row.generation == id.generation()
                        } else {
                            true
                        }
                    } else {
                        false
                    }
                }
                SceneFactElem::F32x4 => all_finite_f32(bytes),
                SceneFactElem::U32 => true,
            };
            if !in_range {
                return Err(SceneFactError::Value);
            }
            out[slot] = (entry.data, len);
        }
        if seen != (u32::MAX >> (32 - FACTS)) {
            return Err(SceneFactError::Missing);
        }
        Ok(Self(out))
    }
}

/// The validated fact table of one acquired view (borrowed from its [`SceneReadGuard`]).
#[derive(Debug, Clone, Copy)]
pub struct SceneFacts<'g> {
    resolved: &'g ResolvedFacts,
}

impl<'g> SceneFacts<'g> {
    /// `fact`'s bytes (`count * stride`; empty for a per-node fact of a zero-capacity view).
    #[inline]
    pub fn bytes(&self, fact: SceneFact) -> &'g [u8] {
        let (data, len) = self.resolved.0[fact as usize];
        if len == 0 {
            return &[];
        }
        // SAFETY: resolved from the guard's view; the guard (lock) outlives `'g`.
        unsafe { core::slice::from_raw_parts(data, len) }
    }

    /// A scalar node-id fact (`None`: `0`, no node).
    #[inline]
    pub fn node(&self, fact: SceneFact) -> Option<NodeId> {
        NodeId::from_raw(scalar_u32(self.bytes(fact))?)
    }
}

/// The `u32` of a scalar fact's exactly-4-byte element (`None`: any other length).
#[inline]
fn scalar_u32(bytes: &[u8]) -> Option<u32> {
    let mut r = ByteReader::new(bytes);
    let raw = r.read_u32().ok()?;
    r.finish().ok()?;
    Some(raw)
}

/// Whether `bytes` is a whole number of finite raw `f32`s.
#[inline]
fn all_finite_f32(bytes: &[u8]) -> bool {
    let mut r = ByteReader::new(bytes);
    while r.remaining() != 0 {
        match r.read_f32_raw() {
            Ok(v) if v.is_finite() => {}
            _ => return false,
        }
    }
    true
}

impl SceneReadGuard<'_> {
    /// This view's fact table, resolved once at acquire (`Err`: the table was rejected).
    #[inline]
    pub fn facts(&self) -> Result<SceneFacts<'_>, SceneFactError> {
        self.resolved_facts().as_ref().map(|resolved| SceneFacts { resolved }).map_err(|e| *e)
    }
}

const _: () = {
    assert!(FACTS <= 32, "the `seen` bitmask holds every fact");
    let mut i = 0;
    while i < FACTS {
        assert!(SceneFact::ALL[i] as usize == i);
        i += 1;
    }
};

#[cfg(test)]
mod tests {
    use nativeview_abi::{NvSceneFact, NvSceneView, SceneFact, SceneFactElem, SceneFactShape};

    use super::{ResolvedFacts, SceneFactError, SceneFacts, FACTS};

    const CAPACITY: u32 = 4;

    /// A valid table over `CAPACITY` slots: per-node bytes `0`, scalar node ids `0`.
    struct Fixture {
        per_node: [u8; CAPACITY as usize * 16],
        scalar: [u8; 4],
        table: Vec<NvSceneFact>,
    }

    impl Fixture {
        fn new() -> Box<Self> {
            let mut f = Box::new(Self { per_node: [0; CAPACITY as usize * 16], scalar: [0; 4], table: Vec::new() });
            let (per_node, scalar) = (f.per_node.as_ptr(), f.scalar.as_ptr());
            f.table = SceneFact::ALL
                .iter()
                .map(|&fact| match fact.shape() {
                    SceneFactShape::PerNode => fact.entry(CAPACITY, per_node),
                    SceneFactShape::Scalar => fact.entry(1, scalar),
                })
                .collect();
            f
        }

        fn resolve(&self) -> Result<ResolvedFacts, SceneFactError> {
            let view = NvSceneView {
                facts: self.table.as_ptr(),
                fact_count: self.table.len() as u32,
                node_capacity: CAPACITY,
                ..NvSceneView::default()
            };
            // SAFETY: every entry borrows `self`'s buffers, alive for the call.
            unsafe { ResolvedFacts::resolve(&view) }
        }
    }

    fn per_node_slot() -> usize {
        SceneFact::ALL.iter().position(|f| f.shape() == SceneFactShape::PerNode).expect("a per-node fact")
    }

    fn scalar_slot() -> usize {
        SceneFact::ALL.iter().position(|f| f.elem() == SceneFactElem::NodeId).expect("a node-id fact")
    }

    #[test]
    fn a_valid_table_resolves_and_reads_in_constant_time() {
        let f = Fixture::new();
        let resolved = f.resolve().expect("valid");
        let facts = SceneFacts { resolved: &resolved };
        for fact in SceneFact::ALL {
            let len = facts.bytes(fact).len();
            let expected = if fact.shape() == SceneFactShape::PerNode {
                CAPACITY as usize * fact.elem().stride() as usize
            } else {
                fact.elem().stride() as usize
            };
            assert_eq!(len, expected, "{fact:?}");
        }
        assert_eq!(facts.node(SceneFact::ALL[scalar_slot()]), None, "0 is no node");
        assert!(FACTS <= nativeview_abi::NV_SCENE_FACT_MAX as usize);
    }

    #[test]
    fn every_table_defect_rejects_the_whole_table() {
        /// A named edit of a valid fixture and the error it must produce.
        type Defect = (&'static str, fn(&mut Fixture), SceneFactError);
        let defects: [Defect; 8] = [
            ("unknown id", |f| f.table[0].fact_id.0 ^= 1, SceneFactError::Unknown),
            ("duplicate", |f| f.table[1] = f.table[0], SceneFactError::Duplicate),
            ("missing", |f| f.table.truncate(f.table.len() - 1), SceneFactError::Missing),
            ("wrong stride", |f| f.table[per_node_slot()].stride = 2, SceneFactError::Shape),
            ("wrong count", |f| f.table[per_node_slot()].count = CAPACITY - 1, SceneFactError::Shape),
            ("null data", |f| f.table[per_node_slot()].data = core::ptr::null(), SceneFactError::NullData),
            ("u8 above its maximum", |f| f.per_node[2] = u8::MAX, SceneFactError::Value),
            ("node id outside the view", |f| f.scalar = (CAPACITY + 7).to_le_bytes(), SceneFactError::Value),
        ];
        for (name, defect, expected) in defects {
            let mut f = Fixture::new();
            defect(&mut f);
            assert_eq!(f.resolve().err(), Some(expected), "{name}");
        }
        let mut f = Fixture::new();
        let first = f.table[0];
        f.table.extend((0..nativeview_abi::NV_SCENE_FACT_MAX).map(|_| first));
        assert_eq!(f.resolve().err(), Some(SceneFactError::Table), "too many entries");
    }
}
