//! Per-node typed parameter overrides (`NvParamOverride`) published in
//! [`super::super::NvSceneView::param_overrides`] and collected from C-ABI tick hooks via
//! [`NvTickHookCollectParamOverridesFn`].

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::{abi_callbacks, abi_consts, NvAbi};

use crate::id::NodeId;

abi_consts! {
    pub(crate) const PARAM_OVERRIDE_CONSTS;

    /// `NvParamOverride::kind`: single `f32` scalar in `values[0]`.
    pub const NV_PARAM_OVERRIDE_F32: u32 = 0;
    /// `NvParamOverride::kind`: 2-lane `f32` vector in `values[0..2]`.
    pub const NV_PARAM_OVERRIDE_VEC2: u32 = 1;
    /// `NvParamOverride::kind`: 3-lane `f32` vector in `values[0..3]`.
    pub const NV_PARAM_OVERRIDE_VEC3: u32 = 2;
    /// `NvParamOverride::kind`: 4-lane `f32` vector in `values[0..4]`.
    pub const NV_PARAM_OVERRIDE_VEC4: u32 = 3;
    /// `NvParamOverride::kind`: RGBA float color in `values[0..4]` clamped to `0.0..=1.0`.
    pub const NV_PARAM_OVERRIDE_COLOR_RGBA: u32 = 4;
    /// `NvParamOverride::kind`: signed 32-bit integer bit-packed in `values[0].to_bits() as i32`.
    pub const NV_PARAM_OVERRIDE_I32: u32 = 5;
    /// Largest valid `NvParamOverride::kind` discriminant.
    pub const NV_PARAM_OVERRIDE_KIND_MAX: u32 = 5;
    /// Exact byte size of one `NvParamOverride` record (32 bytes).
    pub const NV_PARAM_OVERRIDE_SIZE: usize = 32;
    /// `NvEmitSettledOverrideFn` settled-channel bit: per-node parameter overrides settled/cancelled.
    pub const NV_SETTLED_PARAMS: u32 = 1 << 4;
}

/// 32-byte per-node typed parameter override published in [`super::super::NvSceneView::param_overrides`],
/// sorted strictly ascending by `(node_id.raw(), key)`.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Default, NvAbi)]
#[nativeview_abi(size = 32)]
pub struct NvParamOverride {
    /// Target live node id.
    #[nativeview_abi(offset = 0)]
    pub node_id: NodeId,
    /// Value kind (`NV_PARAM_OVERRIDE_*`).
    #[nativeview_abi(offset = 4)]
    pub kind: u32,
    /// Parameter key (`xxh64(name, 0)`).
    #[nativeview_abi(offset = 8)]
    pub key: u64,
    /// Value payload lanes (`values[0]` holds `f32::from_bits(v as u32)` for
    /// [`NV_PARAM_OVERRIDE_I32`]; unused lanes are zeroed).
    #[nativeview_abi(offset = 16)]
    pub values: [f32; 4],
}

#[inline]
const fn sanitize_lane(v: f32) -> f32 {
    if v.is_finite() {
        if v == 0.0 { 0.0 } else { v }
    } else {
        0.0
    }
}

#[inline]
const fn clamp_unit_lane(v: f32) -> f32 {
    let f = sanitize_lane(v);
    if f < 0.0 {
        0.0
    } else if f > 1.0 {
        1.0
    } else {
        f
    }
}

impl NvParamOverride {
    /// Constructs a scalar `f32` parameter override.
    #[must_use]
    #[inline]
    pub const fn f32(node_id: NodeId, key: u64, v: f32) -> Self {
        Self { node_id, kind: NV_PARAM_OVERRIDE_F32, key, values: [v, 0.0, 0.0, 0.0] }
    }

    /// Constructs a 2-lane `vec2` parameter override.
    #[must_use]
    #[inline]
    pub const fn vec2(node_id: NodeId, key: u64, v: [f32; 2]) -> Self {
        Self { node_id, kind: NV_PARAM_OVERRIDE_VEC2, key, values: [v[0], v[1], 0.0, 0.0] }
    }

    /// Constructs a 3-lane `vec3` parameter override.
    #[must_use]
    #[inline]
    pub const fn vec3(node_id: NodeId, key: u64, v: [f32; 3]) -> Self {
        Self { node_id, kind: NV_PARAM_OVERRIDE_VEC3, key, values: [v[0], v[1], v[2], 0.0] }
    }

    /// Constructs a 4-lane `vec4` parameter override.
    #[must_use]
    #[inline]
    pub const fn vec4(node_id: NodeId, key: u64, v: [f32; 4]) -> Self {
        Self { node_id, kind: NV_PARAM_OVERRIDE_VEC4, key, values: v }
    }

    /// Constructs a 4-lane normalized RGBA color parameter override.
    #[must_use]
    #[inline]
    pub const fn color_rgba(node_id: NodeId, key: u64, rgba: [f32; 4]) -> Self {
        Self { node_id, kind: NV_PARAM_OVERRIDE_COLOR_RGBA, key, values: rgba }
    }

    /// Constructs a signed 32-bit integer parameter override bit-packed in `values[0]`.
    #[must_use]
    #[inline]
    pub const fn i32(node_id: NodeId, key: u64, v: i32) -> Self {
        Self {
            node_id,
            kind: NV_PARAM_OVERRIDE_I32,
            key,
            values: [f32::from_bits(v as u32), 0.0, 0.0, 0.0],
        }
    }

    /// Unpacks the signed 32-bit integer payload from `values[0]`.
    #[must_use]
    #[inline]
    pub const fn as_i32(&self) -> i32 {
        self.values[0].to_bits() as i32
    }

    /// Returns a canonicalized copy: non-finite floats become `0.0` (and `-0.0` becomes `+0.0`)
    /// for `F32..COLOR_RGBA`, `COLOR_RGBA` lanes are clamped to `0.0..=1.0`, raw `I32` bits in
    /// `values[0]` are preserved verbatim, and unused lanes are zeroed.
    #[must_use]
    #[inline]
    pub const fn sanitized(mut self) -> Self {
        let v = self.values;
        self.values = match self.kind {
            NV_PARAM_OVERRIDE_F32 => [sanitize_lane(v[0]), 0.0, 0.0, 0.0],
            NV_PARAM_OVERRIDE_VEC2 => [sanitize_lane(v[0]), sanitize_lane(v[1]), 0.0, 0.0],
            NV_PARAM_OVERRIDE_VEC3 => {
                [sanitize_lane(v[0]), sanitize_lane(v[1]), sanitize_lane(v[2]), 0.0]
            }
            NV_PARAM_OVERRIDE_VEC4 => [
                sanitize_lane(v[0]),
                sanitize_lane(v[1]),
                sanitize_lane(v[2]),
                sanitize_lane(v[3]),
            ],
            NV_PARAM_OVERRIDE_COLOR_RGBA => [
                clamp_unit_lane(v[0]),
                clamp_unit_lane(v[1]),
                clamp_unit_lane(v[2]),
                clamp_unit_lane(v[3]),
            ],
            NV_PARAM_OVERRIDE_I32 => [v[0], 0.0, 0.0, 0.0],
            _ => [0.0; 4],
        };
        self
    }
}

abi_callbacks! {
    pub(crate) const PARAM_OVERRIDE_CALLBACKS;

    /// Emits one active [`NvParamOverride`] into the runtime's reusable override buffer.
    pub type NvEmitParamOverrideFn =
        unsafe extern "C" fn(sink_ctx: *mut c_void, ov: *const NvParamOverride);

    /// Collects active [`NvParamOverride`] entries into the runtime sink.
    pub type NvTickHookCollectParamOverridesFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        sink_ctx: *mut c_void,
        emit_param: NvEmitParamOverrideFn,
    );
}

impl PartialEq for NvParamOverride {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.node_id == other.node_id
            && self.kind == other.kind
            && self.key == other.key
            && if self.kind == NV_PARAM_OVERRIDE_I32 {
                self.values[0].to_bits() == other.values[0].to_bits()
                    && self.values[1].to_bits() == other.values[1].to_bits()
                    && self.values[2].to_bits() == other.values[2].to_bits()
                    && self.values[3].to_bits() == other.values[3].to_bits()
            } else {
                self.values == other.values
            }
    }
}

const _: () = {
    assert!(size_of::<NvParamOverride>() == NV_PARAM_OVERRIDE_SIZE);
    assert!(align_of::<NvParamOverride>() == 8);
    assert!(offset_of!(NvParamOverride, node_id) == 0);
    assert!(offset_of!(NvParamOverride, kind) == 4);
    assert!(offset_of!(NvParamOverride, key) == 8);
    assert!(offset_of!(NvParamOverride, values) == 16);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i32_partial_eq_uses_raw_bits_for_negative_nan_bit_patterns() {
        let mut checked = false;
        if let Some(node) = NodeId::from_raw(7) {
            for v in [i32::MIN, -42, -1, 0, 1, i32::MAX] {
                let a = NvParamOverride::i32(node, 99, v);
                let b = NvParamOverride::i32(node, 99, v).sanitized();
                assert_eq!(a, b);
                assert_eq!(b.as_i32(), v);
            }
            assert_ne!(NvParamOverride::i32(node, 99, -1), NvParamOverride::i32(node, 99, -2));
            checked = true;
        }
        assert!(checked);
    }
}
