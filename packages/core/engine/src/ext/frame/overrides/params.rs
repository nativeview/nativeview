//! Per-node [`NvParamOverride`] push, finalize, and lookup helpers on [`ScenePublishOverrides`].

use nativeview_abi::{NodeId, NvParamOverride, NV_PARAM_OVERRIDE_KIND_MAX};

use crate::param_overrides::{finalize_param_overrides_vec, param_overrides_slice_of};

use super::ScenePublishOverrides;

impl ScenePublishOverrides {
    /// Appends one [`NvParamOverride`] after rejecting null nodes or out-of-range kinds and
    /// canonicalizing via [`NvParamOverride::sanitized`].
    #[inline]
    pub fn push_param_override(&mut self, ov: NvParamOverride) {
        if ov.node_id.is_null() || ov.kind > NV_PARAM_OVERRIDE_KIND_MAX {
            return;
        }
        self.param_overrides.push(ov.sanitized());
    }

    /// Canonicalizes, stably sorts strictly ascending by `(node_id.raw(), key)`, and deduplicates
    /// [`Self::param_overrides`] in place keeping the last writer (0 allocations).
    #[inline]
    pub fn finalize_param_overrides(&mut self) {
        finalize_param_overrides_vec(&mut self.param_overrides);
    }

    /// O(log N) lookup returning the finalized [`NvParamOverride`] slice for `node`.
    #[inline]
    #[must_use]
    pub fn param_overrides_of(&self, node: NodeId) -> &[NvParamOverride] {
        param_overrides_slice_of(&self.param_overrides, node)
    }
}
