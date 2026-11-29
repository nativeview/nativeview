//! Query-container scopes: what a node's `@container` rules resolve against, the cache-key chain
//! hash covering every enclosing container, and the generation-stamped per-node tables they are
//! recorded in.
//!
//! There is no explicit container stack: layout keeps one [`ActiveContainer`] frame and saves the
//! previous one on the Rust call stack while a container's children lay out (zero heap, no depth
//! cap). Ancestors and out-of-flow boxes find their scope through one flat-tree walk over the
//! per-container [`ContainerRecord`]s ([`nearest_container_record`]).

use nve_store::{NodeId, NodeStore};
use nve_tables::container::ContainerEnv;
use nve_tables::tables::ContainerType;

use crate::MAX_TREE_DEPTH;

use super::responsive::container_env_hash;

/// Dense per-node values stamped with the node generation that wrote them, so a recycled slot
/// never reads a removed node's value.
#[derive(Debug, Clone, Default)]
pub(crate) struct GenSlots<T: Copy + Default> {
    slots: Vec<(u8, T)>,
}

impl<T: Copy + Default> GenSlots<T> {
    #[inline]
    pub(crate) fn get(&self, id: NodeId) -> Option<T> {
        self.slots
            .get(id.index())
            .filter(|(g, _)| *g == id.generation())
            .map(|&(_, v)| v)
    }

    #[inline]
    pub(super) fn set(&mut self, id: NodeId, value: T) {
        if let Some(slot) = self.slots.get_mut(id.index()) {
            *slot = (id.generation(), value);
        }
    }

    /// Forgets the value at `id`'s slot regardless of generation.
    #[inline]
    pub(super) fn clear_slot(&mut self, index: usize) {
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = (0, T::default());
        }
    }

    #[inline]
    pub(super) fn ensure_len(&mut self, cap: usize) {
        if self.slots.len() < cap {
            self.slots.resize(cap, (0, T::default()));
        }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.slots.len()
    }

    #[inline]
    pub(super) fn reset_all(&mut self) {
        self.slots.fill((0, T::default()));
    }

    #[inline]
    pub(super) fn release(&mut self) {
        self.slots.clear();
    }
}

/// A container's resolved `padding + border` widths along both axes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct PaddingBorder {
    pub(super) x: f32,
    pub(super) y: f32,
}

/// What descendants of a point in the tree resolve `@container` rules against, plus a chain hash
/// folding every enclosing container's env (the O(1) cache key of responsive subtrees).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct ContainerScope {
    pub(super) env: ContainerEnv,
    pub(super) chain: u64,
}

impl ContainerScope {
    /// The scope inside a `ct` container with border box `(w, h)` sitting in `self`.
    #[inline]
    pub(super) fn nested(self, ct: ContainerType, w: f32, h: f32, pb: PaddingBorder) -> Self {
        if ct == ContainerType::Normal {
            return self;
        }
        let env = self
            .env
            .nested(ct, (w - pb.x).max(0.0), (h - pb.y).max(0.0));
        Self {
            env,
            chain: container_env_hash(self.chain, env),
        }
    }
}

/// Per box-generating container: the scope its descendants see and the padding+border its own
/// layout resolved (exact under percentage padding, which resolves against the containing block).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ContainerRecord {
    pub(super) inner: ContainerScope,
    pub(super) padding_border: PaddingBorder,
}

/// The innermost container whose children are being laid out, and the scope it itself sees
/// (a container never queries itself).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ActiveContainer {
    pub(super) owner: NodeId,
    pub(super) inner: ContainerScope,
    pub(super) enclosing: ContainerScope,
}

impl ActiveContainer {
    pub(super) const ROOT: Self = Self {
        owner: NodeId::NULL,
        inner: ContainerScope {
            env: ContainerEnv::NONE,
            chain: 0,
        },
        enclosing: ContainerScope {
            env: ContainerEnv::NONE,
            chain: 0,
        },
    };

    #[inline]
    pub(super) fn scope_for(&self, id: NodeId) -> ContainerScope {
        if self.owner == id && !id.is_null() {
            self.enclosing
        } else {
            self.inner
        }
    }

    /// The frame active while `owner`'s children lay out.
    #[inline]
    pub(super) fn entering(&self, owner: NodeId, inner: ContainerScope) -> Self {
        Self {
            owner,
            inner,
            enclosing: self.scope_for(owner),
        }
    }

    /// A frame for a box positioned outside its flat-tree ancestors' layout (out-of-flow).
    #[inline]
    pub(super) const fn detached(scope: ContainerScope) -> Self {
        Self {
            owner: NodeId::NULL,
            inner: scope,
            enclosing: scope,
        }
    }
}

/// The scope `id` resolves `@container` rules against: its nearest flat-tree ancestor container's
/// recorded inner scope (CSS queries follow the flat tree, never the containing block).
pub(super) fn nearest_container_record(
    store: &NodeStore,
    records: &GenSlots<ContainerRecord>,
    id: NodeId,
) -> Option<ContainerRecord> {
    let mut cur = store.parent(id).filter(|&p| p != id);
    for _ in 0..MAX_TREE_DEPTH {
        let anc = cur?;
        if let Some(rec) = records.get(anc) {
            return Some(rec);
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    None
}

#[inline]
pub(super) fn scope_of(
    store: &NodeStore,
    records: &GenSlots<ContainerRecord>,
    id: NodeId,
) -> ContainerScope {
    nearest_container_record(store, records, id).map_or(ContainerScope::default(), |r| r.inner)
}

/// Committed env a node resolved its `@container` rules against (`NONE` when stale/unset).
#[inline]
pub(crate) fn committed_container_env(envs: &GenSlots<ContainerEnv>, id: NodeId) -> ContainerEnv {
    envs.get(id).unwrap_or(ContainerEnv::NONE)
}
