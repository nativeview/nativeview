//! Zero-allocation per-node [`NvParamOverride`] resolution and `xxh64` hashing shared across
//! Skia, WebGL2/Canvas2D, TUI, and CPU reference shader leaves.
//!
//! Every resolver checks sorted per-node [`NvParamOverride`] slices **before** authored
//! [`ShaderUniformsView`] values with strict kind matching: on miss or kind mismatch, callers
//! fall back cleanly to authored uniforms (or shader defaults) without heap allocations.

use nativeview_abi::{
    NvParamOverride, NV_PARAM_OVERRIDE_COLOR_RGBA, NV_PARAM_OVERRIDE_F32, NV_PARAM_OVERRIDE_I32,
    NV_PARAM_OVERRIDE_VEC2, NV_PARAM_OVERRIDE_VEC3, NV_PARAM_OVERRIDE_VEC4,
};
use nativeview_hash::Xxh64Hasher;

use crate::uniforms::{ShaderUniformValue, ShaderUniformsView, UniformNameHash, sanitize_f32};

/// Seed `"PARAM_OV"` for deterministic `xxh64` parameter-override hashing.
const PARAM_OVERRIDE_HASH_SEED: u64 = 0x5041_5241_4D5F_4F56;

/// Expected shader uniform slot type for strict kind-matched [`NvParamOverride`] resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderUniformKind {
    /// Scalar 32-bit float (`float` / `f32`).
    Float,
    /// 2-lane float vector (`vec2` / `float2`).
    Vec2,
    /// 3-lane float vector (`vec3` / `float3`).
    Vec3,
    /// 4-lane float vector or normalized RGBA color (`vec4` / `float4`).
    Vec4,
    /// Signed 32-bit integer (`int` / `i32`).
    Int,
}

impl ShaderUniformKind {
    /// Maps a [`ShaderUniformValue`] to its expected GPU uniform slot kind (`Color` -> `Vec4`).
    #[inline]
    #[must_use]
    pub const fn from_value(value: ShaderUniformValue) -> Self {
        match value {
            ShaderUniformValue::Float(_) => Self::Float,
            ShaderUniformValue::Vec2(_) => Self::Vec2,
            ShaderUniformValue::Vec3(_) => Self::Vec3,
            ShaderUniformValue::Vec4(_) | ShaderUniformValue::Color(_) => Self::Vec4,
            ShaderUniformValue::Int(_) => Self::Int,
        }
    }
}

#[inline]
const fn clamp_unit_f32(v: f32) -> f32 {
    let f = sanitize_f32(v);
    if f < 0.0 {
        0.0
    } else if f > 1.0 {
        1.0
    } else {
        f
    }
}

#[inline]
const fn sanitize_vec2(v: [f32; 2]) -> [f32; 2] {
    [sanitize_f32(v[0]), sanitize_f32(v[1])]
}

#[inline]
const fn sanitize_vec3(v: [f32; 3]) -> [f32; 3] {
    [sanitize_f32(v[0]), sanitize_f32(v[1]), sanitize_f32(v[2])]
}

#[inline]
const fn sanitize_vec4(v: [f32; 4]) -> [f32; 4] {
    [
        sanitize_f32(v[0]),
        sanitize_f32(v[1]),
        sanitize_f32(v[2]),
        sanitize_f32(v[3]),
    ]
}

#[inline]
const fn sanitize_unit_rgba(v: [f32; 4]) -> [f32; 4] {
    [
        clamp_unit_f32(v[0]),
        clamp_unit_f32(v[1]),
        clamp_unit_f32(v[2]),
        clamp_unit_f32(v[3]),
    ]
}

/// O(log N) binary-search lookup of `key` in a per-node `overrides` slice sorted strictly
/// ascending by [`NvParamOverride::key`]. Performs zero heap allocations.
#[inline]
#[must_use]
pub fn find_param_override(overrides: &[NvParamOverride], key: u64) -> Option<&NvParamOverride> {
    if overrides.is_empty() {
        return None;
    }
    overrides
        .binary_search_by_key(&key, |o| o.key)
        .ok()
        .map(|idx| &overrides[idx])
}

/// Converts a valid [`NvParamOverride`] into a canonical [`ShaderUniformValue`], preserving full
/// `f32` precision for [`NV_PARAM_OVERRIDE_COLOR_RGBA`] (as clamped `Vec4` in `0.0..=1.0`) and
/// raw signed bits for [`NV_PARAM_OVERRIDE_I32`]. Returns `None` for unknown `kind`.
#[inline]
#[must_use]
pub const fn param_override_as_value(ov: &NvParamOverride) -> Option<ShaderUniformValue> {
    match ov.kind {
        NV_PARAM_OVERRIDE_F32 => Some(ShaderUniformValue::Float(sanitize_f32(ov.values[0]))),
        NV_PARAM_OVERRIDE_VEC2 => Some(ShaderUniformValue::Vec2(sanitize_vec2([
            ov.values[0],
            ov.values[1],
        ]))),
        NV_PARAM_OVERRIDE_VEC3 => Some(ShaderUniformValue::Vec3(sanitize_vec3([
            ov.values[0],
            ov.values[1],
            ov.values[2],
        ]))),
        NV_PARAM_OVERRIDE_VEC4 => Some(ShaderUniformValue::Vec4(sanitize_vec4(ov.values))),
        NV_PARAM_OVERRIDE_COLOR_RGBA => {
            Some(ShaderUniformValue::Vec4(sanitize_unit_rgba(ov.values)))
        }
        NV_PARAM_OVERRIDE_I32 => Some(ShaderUniformValue::Int(ov.as_i32())),
        _ => None,
    }
}

/// Resolves a scalar `f32` uniform, checking `overrides` (`NV_PARAM_OVERRIDE_F32`) before
/// `uniforms`. Falls back to `uniforms` on miss or kind mismatch.
#[inline]
#[must_use]
pub fn resolve_f32(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
) -> Option<f32> {
    if let Some(ov) = find_param_override(overrides, hash.0)
        && ov.kind == NV_PARAM_OVERRIDE_F32
    {
        return Some(sanitize_f32(ov.values[0]));
    }
    uniforms
        .and_then(|u| u.get_by_hash_and_name(hash, name))
        .and_then(ShaderUniformValue::as_float)
        .map(sanitize_f32)
}

/// Resolves a 2-lane `vec2` uniform, checking `overrides` (`NV_PARAM_OVERRIDE_VEC2`) before
/// `uniforms`. Falls back to `uniforms` on miss or kind mismatch.
#[inline]
#[must_use]
pub fn resolve_vec2(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
) -> Option<[f32; 2]> {
    if let Some(ov) = find_param_override(overrides, hash.0)
        && ov.kind == NV_PARAM_OVERRIDE_VEC2
    {
        return Some(sanitize_vec2([ov.values[0], ov.values[1]]));
    }
    uniforms
        .and_then(|u| u.get_by_hash_and_name(hash, name))
        .and_then(ShaderUniformValue::as_vec2)
        .map(sanitize_vec2)
}

/// Resolves a 3-lane `vec3` uniform, checking `overrides` (`NV_PARAM_OVERRIDE_VEC3`) before
/// `uniforms`. Falls back to `uniforms` on miss or kind mismatch.
#[inline]
#[must_use]
pub fn resolve_vec3(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
) -> Option<[f32; 3]> {
    if let Some(ov) = find_param_override(overrides, hash.0)
        && ov.kind == NV_PARAM_OVERRIDE_VEC3
    {
        return Some(sanitize_vec3([ov.values[0], ov.values[1], ov.values[2]]));
    }
    uniforms
        .and_then(|u| u.get_by_hash_and_name(hash, name))
        .and_then(ShaderUniformValue::as_vec3)
        .map(sanitize_vec3)
}

/// Resolves a 4-lane `vec4` or RGBA color uniform, checking `overrides` (`NV_PARAM_OVERRIDE_VEC4`
/// or `NV_PARAM_OVERRIDE_COLOR_RGBA`, clamping `COLOR_RGBA` lanes to `0.0..=1.0`) before
/// `uniforms`. Falls back to `uniforms` on miss or kind mismatch.
#[inline]
#[must_use]
pub fn resolve_vec4(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
) -> Option<[f32; 4]> {
    if let Some(ov) = find_param_override(overrides, hash.0) {
        match ov.kind {
            NV_PARAM_OVERRIDE_VEC4 => return Some(sanitize_vec4(ov.values)),
            NV_PARAM_OVERRIDE_COLOR_RGBA => return Some(sanitize_unit_rgba(ov.values)),
            _ => {}
        }
    }
    uniforms
        .and_then(|u| u.get_by_hash_and_name(hash, name))
        .and_then(ShaderUniformValue::as_rgba_f32)
        .map(sanitize_vec4)
}

/// Resolves a signed `i32` uniform, checking `overrides` (`NV_PARAM_OVERRIDE_I32` via
/// [`NvParamOverride::as_i32`]) before `uniforms`. Falls back to `uniforms` on miss or kind
/// mismatch.
#[inline]
#[must_use]
pub fn resolve_i32(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
) -> Option<i32> {
    if let Some(ov) = find_param_override(overrides, hash.0)
        && ov.kind == NV_PARAM_OVERRIDE_I32
    {
        return Some(ov.as_i32());
    }
    uniforms
        .and_then(|u| u.get_by_hash_and_name(hash, name))
        .and_then(ShaderUniformValue::as_int)
}

/// Single-sourced strict kind-matched resolver shared across Skia, WebGL2, TUI, and CPU paths.
///
/// Checks `overrides` first for `expected`, falling back cleanly to `uniforms` on miss or kind
/// mismatch.
#[inline]
#[must_use]
pub fn resolve_uniform_for_kind(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    expected: ShaderUniformKind,
) -> Option<ShaderUniformValue> {
    match expected {
        ShaderUniformKind::Float => {
            resolve_f32(overrides, uniforms, hash, name).map(ShaderUniformValue::Float)
        }
        ShaderUniformKind::Vec2 => {
            resolve_vec2(overrides, uniforms, hash, name).map(ShaderUniformValue::Vec2)
        }
        ShaderUniformKind::Vec3 => {
            resolve_vec3(overrides, uniforms, hash, name).map(ShaderUniformValue::Vec3)
        }
        ShaderUniformKind::Vec4 => {
            resolve_vec4(overrides, uniforms, hash, name).map(ShaderUniformValue::Vec4)
        }
        ShaderUniformKind::Int => {
            resolve_i32(overrides, uniforms, hash, name).map(ShaderUniformValue::Int)
        }
    }
}

/// Computes a deterministic zero-allocation `xxh64` digest over `(key, kind, values[0..4].to_bits())`
/// for all records in `overrides`. Returns `0` when `overrides` is empty, and a non-zero digest
/// whenever `overrides` is non-empty.
#[inline]
#[must_use]
pub fn hash_param_overrides(overrides: &[NvParamOverride]) -> u64 {
    if overrides.is_empty() {
        return 0;
    }
    let mut h = Xxh64Hasher::new(PARAM_OVERRIDE_HASH_SEED);
    h.update_u64(overrides.len() as u64);
    for ov in overrides {
        h.update_u64(ov.key);
        h.update_u32(ov.kind);
        for v in ov.values {
            h.update_u32(v.to_bits());
        }
    }
    let digest = h.digest();
    if digest == 0 { 1 } else { digest }
}

/// Mixes `overrides` into an existing `base` cache/uniforms hash using `xxh64`, returning `base`
/// unchanged when `overrides` is empty.
#[inline]
#[must_use]
pub fn combine_uniforms_hash(base: u64, overrides: &[NvParamOverride]) -> u64 {
    let ov_hash = hash_param_overrides(overrides);
    if ov_hash == 0 {
        return base;
    }
    let mut h = Xxh64Hasher::new(base);
    h.update_u64(ov_hash);
    h.digest()
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{ColorRgba, NodeId, NV_PARAM_OVERRIDE_KIND_MAX};
    use nativeview_store::{FlatResource, ValidatedWords};

    use super::*;
    use crate::{
        ShaderPreset, ShaderUniforms, U_COLOR_A, U_SPEED, eval_preset_rgba,
        eval_preset_rgba_with_overrides, pack_preset_wgsl_uniforms_with_overrides,
        render_preset_rgba_buffer, render_preset_rgba_buffer_with_overrides,
    };

    fn make_sorted(mut items: Vec<NvParamOverride>) -> Vec<NvParamOverride> {
        items.sort_by_key(|o| o.key);
        items
    }

    #[test]
    fn resolves_all_six_param_override_kinds_and_clamps_color_rgba() {
        let n = NodeId::new(1, 1);
        let uniforms = ShaderUniforms::new()
            .with_float("uF", 1.0)
            .with_vec2("uV2", [1.0, 2.0])
            .with_vec3("uV3", [1.0, 2.0, 3.0])
            .with_vec4("uV4", [1.0, 2.0, 3.0, 4.0])
            .with_color("uCol", ColorRgba::rgb(10, 20, 30))
            .with_int("uI", 7);
        let mut words = Vec::new();
        assert!(uniforms.write_words(&mut words));
        let view = ShaderUniforms::view(ValidatedWords::<ShaderUniforms>::try_new(&words).unwrap());

        let overrides = make_sorted(vec![
            NvParamOverride::f32(n, UniformNameHash::of("uF").0, 4.5),
            NvParamOverride::vec2(n, UniformNameHash::of("uV2").0, [9.0, -3.0]),
            NvParamOverride::vec3(n, UniformNameHash::of("uV3").0, [0.25, 0.5, 0.75]),
            NvParamOverride::vec4(n, UniformNameHash::of("uV4").0, [2.0, -1.0, 3.5, 4.5]),
            NvParamOverride::color_rgba(
                n,
                UniformNameHash::of("uCol").0,
                [-0.5, 0.5, 1.8, f32::NAN],
            ),
            NvParamOverride::i32(n, UniformNameHash::of("uI").0, -42),
        ]);

        assert_eq!(
            resolve_f32(&overrides, Some(view), UniformNameHash::of("uF"), "uF"),
            Some(4.5)
        );
        assert_eq!(
            resolve_vec2(&overrides, Some(view), UniformNameHash::of("uV2"), "uV2"),
            Some([9.0, -3.0])
        );
        assert_eq!(
            resolve_vec3(&overrides, Some(view), UniformNameHash::of("uV3"), "uV3"),
            Some([0.25, 0.5, 0.75])
        );
        assert_eq!(
            resolve_vec4(&overrides, Some(view), UniformNameHash::of("uV4"), "uV4"),
            Some([2.0, -1.0, 3.5, 4.5])
        );
        assert_eq!(
            resolve_vec4(&overrides, Some(view), UniformNameHash::of("uCol"), "uCol"),
            Some([0.0, 0.5, 1.0, 0.0])
        );
        assert_eq!(
            resolve_i32(&overrides, Some(view), UniformNameHash::of("uI"), "uI"),
            Some(-42)
        );

        // Edge-case negative i32 values whose raw bits correspond to NaN float patterns.
        for neg in [i32::MIN, -1, -123_456, i32::MAX, 0] {
            let single = [NvParamOverride::i32(n, UniformNameHash::of("uI").0, neg)];
            assert_eq!(
                resolve_i32(&single, Some(view), UniformNameHash::of("uI"), "uI"),
                Some(neg)
            );
            assert_eq!(
                param_override_as_value(&single[0]),
                Some(ShaderUniformValue::Int(neg))
            );
        }

        // Unknown override kind yields None.
        let invalid = NvParamOverride {
            node_id: n,
            kind: NV_PARAM_OVERRIDE_KIND_MAX + 1,
            key: 1,
            values: [1.0; 4],
        };
        assert_eq!(param_override_as_value(&invalid), None);
    }

    #[test]
    fn kind_mismatch_falls_back_cleanly_to_authored_uniforms() {
        let n = NodeId::new(2, 1);
        let uniforms = ShaderUniforms::new()
            .with_float("uF", 3.25)
            .with_vec2("uV2", [0.2, 0.8])
            .with_vec3("uV3", [0.1, 0.2, 0.3])
            .with_vec4("uV4", [0.4, 0.5, 0.6, 0.7])
            .with_int("uI", 19);
        let mut words = Vec::new();
        assert!(uniforms.write_words(&mut words));
        let view = ShaderUniforms::view(ValidatedWords::<ShaderUniforms>::try_new(&words).unwrap());

        // Every override intentionally has the WRONG kind for its slot.
        let mismatched = make_sorted(vec![
            NvParamOverride::i32(n, UniformNameHash::of("uF").0, 99),
            NvParamOverride::f32(n, UniformNameHash::of("uV2").0, 9.0),
            NvParamOverride::vec4(n, UniformNameHash::of("uV3").0, [9.0; 4]),
            NvParamOverride::vec3(n, UniformNameHash::of("uV4").0, [9.0; 3]),
            NvParamOverride::f32(n, UniformNameHash::of("uI").0, 9.0),
        ]);

        assert_eq!(
            resolve_uniform_for_kind(
                &mismatched,
                Some(view),
                UniformNameHash::of("uF"),
                "uF",
                ShaderUniformKind::Float
            ),
            Some(ShaderUniformValue::Float(3.25))
        );
        assert_eq!(
            resolve_uniform_for_kind(
                &mismatched,
                Some(view),
                UniformNameHash::of("uV2"),
                "uV2",
                ShaderUniformKind::Vec2
            ),
            Some(ShaderUniformValue::Vec2([0.2, 0.8]))
        );
        assert_eq!(
            resolve_uniform_for_kind(
                &mismatched,
                Some(view),
                UniformNameHash::of("uV3"),
                "uV3",
                ShaderUniformKind::Vec3
            ),
            Some(ShaderUniformValue::Vec3([0.1, 0.2, 0.3]))
        );
        assert_eq!(
            resolve_uniform_for_kind(
                &mismatched,
                Some(view),
                UniformNameHash::of("uV4"),
                "uV4",
                ShaderUniformKind::Vec4
            ),
            Some(ShaderUniformValue::Vec4([0.4, 0.5, 0.6, 0.7]))
        );
        assert_eq!(
            resolve_uniform_for_kind(
                &mismatched,
                Some(view),
                UniformNameHash::of("uI"),
                "uI",
                ShaderUniformKind::Int
            ),
            Some(ShaderUniformValue::Int(19))
        );
        // Miss on both overrides and uniforms returns None.
        assert_eq!(
            resolve_f32(&mismatched, Some(view), UniformNameHash::of("uMissing"), "uMissing"),
            None
        );
    }

    #[test]
    fn hashing_is_deterministic_empty_zero_and_bit_exact() {
        let n = NodeId::new(5, 1);
        assert_eq!(hash_param_overrides(&[]), 0);
        assert_eq!(combine_uniforms_hash(0x1234_5678, &[]), 0x1234_5678);

        let a = [NvParamOverride::i32(n, 10, -1)];
        let b = [NvParamOverride::i32(n, 10, -2)];
        let c = [NvParamOverride::f32(n, 10, 0.0)];
        let ha = hash_param_overrides(&a);
        let hb = hash_param_overrides(&b);
        let hc = hash_param_overrides(&c);
        assert_ne!(ha, 0);
        assert_ne!(ha, hb);
        assert_ne!(ha, hc);
        assert_eq!(ha, hash_param_overrides(&a));
        assert_ne!(
            combine_uniforms_hash(0x1234_5678, &a),
            combine_uniforms_hash(0x1234_5678, &b)
        );
    }

    #[test]
    fn cpu_preset_and_wgsl_pack_honor_overrides_and_kind_fallback() {
        let n = NodeId::new(3, 1);
        let uniforms = ShaderUniforms::new()
            .with_color("uColorA", ColorRgba::rgb(0, 0, 255))
            .with_float("uSpeed", 1.0);
        let mut words = Vec::new();
        assert!(uniforms.write_words(&mut words));
        let view = ShaderUniforms::view(ValidatedWords::<ShaderUniforms>::try_new(&words).unwrap());

        let base_px = eval_preset_rgba(ShaderPreset::MeshGradient, 0.01, 0.01, 0.0, Some(view));
        let mut base_buf = vec![0u8; 8 * 8 * 4];
        assert!(render_preset_rgba_buffer(
            ShaderPreset::MeshGradient,
            8,
            8,
            0.0,
            Some(view),
            &mut base_buf
        ));

        // Override uColorA -> pure red, uSpeed -> 2.5
        let ovs = make_sorted(vec![
            NvParamOverride::color_rgba(n, U_COLOR_A.0, [1.0, 0.0, 0.0, 1.0]),
            NvParamOverride::f32(n, U_SPEED.0, 2.5),
        ]);
        let ov_px = eval_preset_rgba_with_overrides(
            ShaderPreset::MeshGradient,
            0.01,
            0.01,
            0.0,
            Some(view),
            &ovs,
        );
        assert!(ov_px[0] > 200 && ov_px[2] < 60, "expected red override, got {ov_px:?}");
        assert_ne!(ov_px, base_px);

        let mut ov_buf = vec![0u8; 8 * 8 * 4];
        assert!(render_preset_rgba_buffer_with_overrides(
            ShaderPreset::MeshGradient,
            8,
            8,
            0.0,
            Some(view),
            &ovs,
            &mut ov_buf
        ));
        assert_ne!(ov_buf, base_buf);

        // Kind mismatch falls back to authored uniforms.
        let bad_ovs = [NvParamOverride::i32(n, U_COLOR_A.0, 123)];
        let fallback_px = eval_preset_rgba_with_overrides(
            ShaderPreset::MeshGradient,
            0.01,
            0.01,
            0.0,
            Some(view),
            &bad_ovs,
        );
        assert_eq!(fallback_px, base_px);

        // WGSL uniform packer picks up overrides with strict kind matching.
        let mut wgsl_buf = [0u8; 80];
        assert_eq!(
            pack_preset_wgsl_uniforms_with_overrides(
                ShaderPreset::MeshGradient,
                32.0,
                32.0,
                0.0,
                Some(view),
                &ovs,
                &mut wgsl_buf
            ),
            Some(80)
        );
        let speed = f32::from_le_bytes(wgsl_buf[12..16].try_into().unwrap());
        let color_a_r = f32::from_le_bytes(wgsl_buf[16..20].try_into().unwrap());
        assert_eq!(speed, 2.5);
        assert_eq!(color_a_r, 1.0);
    }
}
