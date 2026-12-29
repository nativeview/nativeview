//! Query-container scopes: what a node's `@container` rules resolve against, the cache-key chain
//! hash covering every enclosing container, and the generation-stamped per-node tables they are
//! recorded in.
//!
//! There is no explicit container stack: layout keeps one [`ActiveContainer`] frame and saves the
//! previous one on the Rust call stack while a container's children lay out (zero heap, no depth
//! cap). Ancestors and out-of-flow boxes find their scope through one flat-tree walk over the
//! per-container [`ContainerRecord`]s ([`nearest_container_record`]).

use nativeview_abi::Key64;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::container::{ContainerEnv, container_name_key};
use nativeview_tables::tables::{ContainerType, ResolvedAnchorFallback, Responsive};

use crate::MAX_TREE_DEPTH;

use super::{container_env_hash, mix64};

/// Occupancy tag of a [`GenSlots`] slot: `EMPTY`, or the writing node's generation + 1 (node
/// generations start at 0, so the generation alone cannot double as the empty marker).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SlotTag(u16);

impl SlotTag {
    const EMPTY: Self = Self(0);

    #[inline(always)]
    fn of(id: NodeId) -> Self {
        Self(u16::from(id.generation()) + 1)
    }
}

/// Dense per-node values stamped with the node generation that wrote them, so a recycled slot
/// never reads a removed node's value and an unset slot never reads as a value.
#[derive(Debug, Clone, Default)]
pub struct GenSlots<T: Copy + Default> {
    slots: Vec<(SlotTag, T)>,
}

impl<T: Copy + Default> GenSlots<T> {
    /// Returns the value stored for `id` if its generation matches.
    #[inline]
    pub fn get(&self, id: NodeId) -> Option<T> {
        self.slots
            .get(id.index())
            .filter(|(tag, _)| *tag == SlotTag::of(id))
            .map(|&(_, v)| v)
    }

    /// Stores `value` stamped with `id`'s generation.
    #[inline]
    pub fn set(&mut self, id: NodeId, value: T) {
        if let Some(slot) = self.slots.get_mut(id.index()) {
            *slot = (SlotTag::of(id), value);
        }
    }

    /// Forgets the value at slot `index` regardless of generation.
    #[inline]
    pub fn clear_slot(&mut self, index: usize) {
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = (SlotTag::EMPTY, T::default());
        }
    }

    /// Ensures the slot table has at least `cap` entries.
    #[inline]
    pub fn ensure_len(&mut self, cap: usize) {
        if self.slots.len() < cap {
            self.slots.resize(cap, (SlotTag::EMPTY, T::default()));
        }
    }

    /// Current capacity of the slot table.
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` when the slot table has zero allocated slots.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Clears every slot in place while retaining capacity.
    #[inline]
    pub fn reset_all(&mut self) {
        self.slots.fill((SlotTag::EMPTY, T::default()));
    }

    /// Releases all slot entries.
    #[inline]
    pub fn release(&mut self) {
        self.slots.clear();
    }
}

/// A container's resolved `padding + border` widths along both axes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PaddingBorder {
    /// Horizontal (`left + right`) padding + border in logical points.
    pub x: f32,
    /// Vertical (`top + bottom`) padding + border in logical points.
    pub y: f32,
}

/// What descendants of a point in the tree resolve `@container` rules against, plus a chain hash
/// folding every enclosing container's env and name (the O(1) cache key of responsive subtrees)
/// and the nearest enclosing container node id (head of the `ContainerRecord::parent_container`
/// chain for named `@container <name>` queries).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContainerScope {
    /// Enclosing unnamed container query environment (`inline_pt`, `size_pt`, `anchored_fallback`).
    pub env: ContainerEnv,
    /// Full cache-key chain hash (enclosing size containers + active anchored fallback).
    pub chain: u64,
    /// Size-container-only chain hash (independent of `env.anchored_fallback`), so updating or
    /// clearing `anchored_fallback` is idempotent and never double-mixes `chain`.
    pub size_chain: u64,
    /// Nearest enclosing query-container node ID (`NodeId::NULL` when uncontained).
    pub nearest: NodeId,
}

#[inline]
fn apply_anchored_fallback_hash(size_chain: u64, env: ContainerEnv) -> u64 {
    if env.anchored_fallback.is_some() {
        container_env_hash(size_chain, env)
    } else {
        size_chain
    }
}

impl ContainerScope {
    /// The scope inside a `ct` container `owner` (with optional `name_key`) whose border box is
    /// `(w, h)` sitting in `self`.
    #[inline]
    pub fn nested(
        self,
        owner: NodeId,
        ct: ContainerType,
        w: f32,
        h: f32,
        pb: PaddingBorder,
        name_key: Key64,
    ) -> Self {
        if ct == ContainerType::Normal {
            return self;
        }
        let cw = (w - pb.x).max(0.0);
        let ch = if ct == ContainerType::Size {
            (h - pb.y).max(0.0)
        } else {
            0.0
        };
        let env = self.env.nested(ct, cw, ch);
        let size_only_env = ContainerEnv {
            inline_pt: env.inline_pt,
            size_pt: env.size_pt,
            anchored_fallback: None,
        };
        let mut size_chain = container_env_hash(self.size_chain, size_only_env);
        if name_key.0 != 0 {
            let cw_bits = u64::from(if cw == 0.0 { 0.0f32.to_bits() } else { cw.to_bits() });
            let ch_bits = if ct == ContainerType::Size {
                u64::from(if ch == 0.0 { 0.0f32.to_bits() } else { ch.to_bits() })
            } else {
                0
            };
            size_chain = mix64(mix64(size_chain, name_key.0), cw_bits | (ch_bits << 32));
        }
        let chain = apply_anchored_fallback_hash(size_chain, env);
        Self {
            env,
            chain,
            size_chain,
            nearest: owner,
        }
    }

    /// Returns `self` with its nearest ancestor [`ResolvedAnchorFallback`] replaced by `fb`
    /// (`None` clears it). Idempotent: never double-mixes `chain` when re-applied or overwritten.
    #[inline]
    pub fn with_anchored_fallback(mut self, fb: Option<ResolvedAnchorFallback>) -> Self {
        if self.env.anchored_fallback == fb {
            return self;
        }
        self.env.anchored_fallback = fb;
        self.chain = apply_anchored_fallback_hash(self.size_chain, self.env);
        self
    }
}

/// Per box-generating container: the scope its descendants see, its own type/content-box/name,
/// the previous enclosing container id (for O(nesting) named-container lookups), and the
/// padding+border its own layout resolved.
#[derive(Debug, Clone, Copy, Default)]
pub struct ContainerRecord {
    /// Scope exposed to descendants of this container.
    pub inner: ContainerScope,
    /// Padding + border widths subtracted from the container's border box.
    pub padding_border: PaddingBorder,
    /// Container query type (`InlineSize` or `Size`).
    pub self_type: ContainerType,
    /// Resolved content-box `(width, height)` in logical points.
    pub self_size: (f32, f32),
    /// Hashed container name (`Key64(0)` when unnamed).
    pub name_key: Key64,
    /// Nearest enclosing ancestor container node ID (`NodeId::NULL` if outermost).
    pub parent_container: NodeId,
}

/// Reads `id`'s validated `Responsive::container_name` hash (`Key64(0)` when unnamed/invalid).
#[inline]
pub fn container_name_key_of(store: &NodeStore, id: NodeId) -> Key64 {
    store
        .try_row::<Responsive>(id)
        .map_or(Key64(0), |r| container_name_key(r.container_name()))
}

/// Walks the `ContainerRecord::parent_container` chain starting at `nearest` (zero heap allocs)
/// to find the nearest ancestor container whose `name_key` matches and whose `self_type` supports
/// `queries_height`, returning `(width_pt, Some(height_pt) if Size else None)`.
#[inline]
pub fn resolve_named_container(
    records: &GenSlots<ContainerRecord>,
    nearest: NodeId,
    name_key: Key64,
    queries_height: bool,
) -> Option<(f32, Option<f32>)> {
    if name_key.0 == 0 || nearest.is_null() {
        return None;
    }
    let mut cur = nearest;
    for _ in 0..MAX_TREE_DEPTH {
        if cur.is_null() {
            return None;
        }
        let rec = records.get(cur)?;
        if rec.name_key == name_key {
            let ok = if queries_height {
                rec.self_type == ContainerType::Size
            } else {
                rec.self_type != ContainerType::Normal
            };
            if ok {
                let h = (rec.self_type == ContainerType::Size).then_some(rec.self_size.1);
                return Some((rec.self_size.0, h));
            }
        }
        if rec.parent_container == cur {
            return None;
        }
        cur = rec.parent_container;
    }
    None
}

/// The innermost container whose children are being laid out, and the scope it itself sees
/// (a container never queries itself).
#[cfg(feature = "taffy")]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ActiveContainer {
    pub(crate) owner: NodeId,
    pub(crate) inner: ContainerScope,
    pub(crate) enclosing: ContainerScope,
}

#[cfg(feature = "taffy")]
impl ActiveContainer {
    pub(crate) const ROOT: Self = Self {
        owner: NodeId::NULL,
        inner: ContainerScope {
            env: ContainerEnv::NONE,
            chain: 0,
            size_chain: 0,
            nearest: NodeId::NULL,
        },
        enclosing: ContainerScope {
            env: ContainerEnv::NONE,
            chain: 0,
            size_chain: 0,
            nearest: NodeId::NULL,
        },
    };

    #[inline]
    pub(crate) fn scope_for(&self, id: NodeId) -> ContainerScope {
        if self.owner == id && !id.is_null() {
            self.enclosing
        } else {
            self.inner
        }
    }

    /// The frame active while `owner`'s children lay out.
    #[inline]
    pub(crate) fn entering(&self, owner: NodeId, inner: ContainerScope) -> Self {
        Self {
            owner,
            inner,
            enclosing: self.scope_for(owner),
        }
    }

    /// A frame for a box positioned outside its flat-tree ancestors' layout (out-of-flow).
    #[inline]
    pub(crate) const fn detached(scope: ContainerScope) -> Self {
        Self {
            owner: NodeId::NULL,
            inner: scope,
            enclosing: scope,
        }
    }
}

/// Walks strict flat-tree ancestors of `id` to return the nearest slot entry in `slots`.
#[cfg(feature = "taffy")]
#[inline]
fn nearest_ancestor_slot<T: Copy + Default>(
    store: &NodeStore,
    slots: &GenSlots<T>,
    id: NodeId,
) -> Option<T> {
    let mut cur = store.parent(id).filter(|&p| p != id);
    for _ in 0..MAX_TREE_DEPTH {
        let anc = cur?;
        if let Some(val) = slots.get(anc) {
            return Some(val);
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    None
}

/// The scope `id` resolves `@container` rules against: its nearest flat-tree ancestor container's
/// recorded inner scope (CSS queries follow the flat tree, never the containing block).
#[cfg(feature = "taffy")]
#[inline]
pub(crate) fn nearest_container_record(
    store: &NodeStore,
    records: &GenSlots<ContainerRecord>,
    id: NodeId,
) -> Option<ContainerRecord> {
    nearest_ancestor_slot(store, records, id)
}

#[cfg(feature = "taffy")]
#[inline]
pub(crate) fn scope_of(
    store: &NodeStore,
    records: &GenSlots<ContainerRecord>,
    id: NodeId,
) -> ContainerScope {
    nearest_container_record(store, records, id).map_or(ContainerScope::default(), |r| r.inner)
}

/// Returns the nearest strict flat-tree ancestor's [`ResolvedAnchorFallback`], or `None`.
#[cfg(feature = "taffy")]
#[inline]
pub(crate) fn enclosing_anchor_fallback(
    store: &NodeStore,
    fallbacks: &GenSlots<ResolvedAnchorFallback>,
    id: NodeId,
) -> Option<ResolvedAnchorFallback> {
    nearest_ancestor_slot(store, fallbacks, id)
}

/// Like [`scope_of`], also incorporating the nearest flat-tree ancestor's [`ResolvedAnchorFallback`]
/// so out-of-flow descendants (such as `position: absolute` tooltip carets) inherit their enclosing
/// anchored element's resolved fallback even when it has `ContainerType::Normal`.
#[cfg(feature = "taffy")]
pub(crate) fn scope_with_anchors(
    store: &NodeStore,
    records: &GenSlots<ContainerRecord>,
    fallbacks: Option<&GenSlots<ResolvedAnchorFallback>>,
    id: NodeId,
) -> ContainerScope {
    let scope = scope_of(store, records, id);
    let Some(fallbacks) = fallbacks else {
        return scope;
    };
    let fb = enclosing_anchor_fallback(store, fallbacks, id);
    if scope.env.anchored_fallback != fb {
        scope.with_anchored_fallback(fb)
    } else {
        scope
    }
}

/// Committed scope a node resolved its `@container` rules against (`default` when stale/unset).
#[inline]
pub fn committed_container_scope(
    scopes: &GenSlots<ContainerScope>,
    id: NodeId,
) -> ContainerScope {
    scopes.get(id).unwrap_or_default()
}

/// Committed env a node resolved its `@container` rules against (`NONE` when stale/unset).
#[inline]
pub fn committed_container_env(
    scopes: &GenSlots<ContainerScope>,
    id: NodeId,
) -> ContainerEnv {
    committed_container_scope(scopes, id).env
}

#[cfg(test)]
mod gen_slots_tests {
    use super::GenSlots;
    use nativeview_store::NodeStore;

    #[test]
    fn unset_and_cleared_slots_never_read_as_generation_zero_values() {
        let mut store = NodeStore::new();
        let id = {
            let mut tx = store.tx();
            let id = tx.create();
            tx.commit_into(&mut nativeview_store::ChangeSet::default());
            id
        };
        assert_eq!(id.generation(), 0, "fresh nodes start at generation 0");
        let mut slots = GenSlots::<u32>::default();
        slots.ensure_len(store.capacity());
        assert_eq!(slots.get(id), None, "unset slot");
        slots.set(id, 7);
        assert_eq!(slots.get(id), Some(7));
        slots.clear_slot(id.index());
        assert_eq!(slots.get(id), None, "cleared slot");
        slots.set(id, 9);
        slots.reset_all();
        assert_eq!(slots.get(id), None, "reset slot");
    }
}
