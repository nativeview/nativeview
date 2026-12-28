//! Slot-indexed [`TuiTableRegistry`] backed by [`nativeview_compositor::RetainedTableRegistry`].

use std::ops::Deref;
use std::sync::Arc;

use nativeview_abi::NvParamOverride;
use nativeview_compositor::RetainedTableRegistry;
use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistryIter};
use nativeview_engine::{finalize_param_overrides_vec, param_overrides_slice_of};
use nativeview_store::{NodeId, NodeStore};

use crate::units::CellRect;

use super::TuiTableSystem;

/// Zero-allocation iterator over registered [`TuiTableSystem`]s in registration (paint) order.
pub type TuiTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn TuiTableSystem>>;

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub type TuiMaskedSystemsIter<'a> = MaskedSlotsIter<'a, Arc<dyn TuiTableSystem>>;

/// Slot-indexed registry of [`TuiTableSystem`] plugins (`[INV:zero-overhead-component-dispatch]`).
///
/// Derefs to [`RetainedTableRegistry`] for all shared slot lookup, phase bitmask, watcher,
/// edit-handler, removal, reset, and commit-preparation operations.
pub struct TuiTableRegistry {
    inner: RetainedTableRegistry<Arc<dyn TuiTableSystem>>,
    may_be_time_varying: u128,
    param_overrides: Vec<NvParamOverride>,
    pub(crate) param_dirty_scratch: Vec<NodeId>,
}

impl Default for TuiTableRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for TuiTableRegistry {
    type Target = RetainedTableRegistry<Arc<dyn TuiTableSystem>>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl TuiTableRegistry {
    /// Creates an empty [`TuiTableRegistry`].
    pub fn new() -> Self {
        Self {
            inner: RetainedTableRegistry::new(),
            may_be_time_varying: 0,
            param_overrides: Vec::new(),
            param_dirty_scratch: Vec::new(),
        }
    }

    /// Mutable access to the reusable sorted [`NvParamOverride`] slab for this frame.
    #[inline]
    pub fn param_overrides_mut(&mut self) -> &mut Vec<NvParamOverride> {
        &mut self.param_overrides
    }

    /// Finalizes (sanitizes, sorts, and deduplicates) the stored [`NvParamOverride`] slab in place.
    #[inline]
    pub fn finalize_param_overrides(&mut self) {
        finalize_param_overrides_vec(&mut self.param_overrides);
    }

    /// O(log N) lookup returning active [`NvParamOverride`] records targeting `node`.
    #[inline]
    pub fn param_overrides_of(&self, node: NodeId) -> &[NvParamOverride] {
        param_overrides_slice_of(&self.param_overrides, node)
    }

    /// Returns `true` when no parameter overrides are currently stored.
    #[inline]
    pub fn param_overrides_is_empty(&self) -> bool {
        self.param_overrides.is_empty()
    }

    /// Clears stored parameter overrides and scratch buffers (preserving capacity).
    #[inline]
    pub fn clear_param_overrides(&mut self) {
        self.param_overrides.clear();
        self.param_dirty_scratch.clear();
    }

    /// Registers a [`TuiTableSystem`] plugin at its [`nativeview_compositor::CompositorTableSystem::slot`].
    pub fn register<S: TuiTableSystem>(&mut self, system: S) -> &mut Self {
        let tv = system.may_be_time_varying();
        let sys: Arc<dyn TuiTableSystem> = Arc::new(system);
        let slot = self.inner.register(sys);
        let bit = slot.bit();
        self.may_be_time_varying = (self.may_be_time_varying & !bit) | if tv { bit } else { 0 };
        self
    }

    /// Bitmask of slots whose plugins may vary with wall-clock time.
    #[inline]
    pub fn may_be_time_varying_mask(&self) -> u128 {
        self.may_be_time_varying
    }

    /// Returns `true` when any attached time-varying plugin reports `is_time_varying(store, node)`.
    #[inline]
    pub fn is_node_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        let mask = store.node_tables(node).raw() & self.may_be_time_varying;
        mask != 0 && self.inner.any_in_mask(mask, |sys| sys.is_time_varying(store, node))
    }

    /// Aggregates [`TuiTableSystem::time_varying_state_epoch`] across all `may_be_time_varying`
    /// plugins so [`crate::TuiBackend`] detects external playback/streaming toggles in O(plugins).
    #[inline]
    pub fn time_varying_state_epoch(&self) -> u64 {
        if self.may_be_time_varying == 0 {
            return 0;
        }
        let mut acc = 0u64;
        self.inner.for_each_in_mask(self.may_be_time_varying, |sys| {
            acc = acc.wrapping_add(sys.time_varying_state_epoch());
        });
        acc
    }

    /// Queries attached plugins for a cell-quantized `(norm_x, norm_y)` pointer norm override.
    pub fn cell_pointer_norm(
        &self,
        store: &NodeStore,
        node: NodeId,
        rel_col: i32,
        rel_row: i32,
        bounds: CellRect,
    ) -> Option<(f32, f32)> {
        let mask = self.inner.active_mask(store, node);
        if mask == 0 {
            return None;
        }
        let mut out = None;
        self.inner.for_each_in_mask(mask, |sys| {
            if out.is_none() {
                out = sys.cell_pointer_norm(store, node, rel_col, rel_row, bounds);
            }
        });
        out
    }
}
