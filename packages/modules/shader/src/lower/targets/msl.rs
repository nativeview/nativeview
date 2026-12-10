//! Compiled Apple Metal Shading Language (`MSL 2.3`) built-in presets emitted from `packages/modules/shader/shaders/*.wesl`.
//!
//! Do not edit by hand; regenerate with:
//! `cargo run -p nativeview-shader-compiler --example gen_presets -- --write`

use crate::presets::ShaderPreset;

pub(crate) const fn lower(preset: ShaderPreset) -> Option<&'static str> {
    match preset {
        ShaderPreset::Custom => None,
        ShaderPreset::MeshGradient => Some(MSL_MESH_GRADIENT),
        ShaderPreset::AuroraGlow => Some(MSL_AURORA_GLOW),
        ShaderPreset::RippleWave => Some(MSL_RIPPLE_WAVE),
        ShaderPreset::NoiseGrain => Some(MSL_NOISE_GRAIN),
        ShaderPreset::ChromaticGlass => Some(MSL_CHROMATIC_GLASS),
    }
}

const MSL_MESH_GRADIENT: &str = r#"// language: metal2.3
#include <metal_stdlib>
#include <simd/simd.h>

using metal::uint;

struct Uniforms {
    metal::float2 iResolution;
    float iTime;
    float uSpeed;
    metal::float4 uColorA;
    metal::float4 uColorB;
    metal::float4 uColorC;
    metal::float4 uColorD;
};

metal::float2 package_common_1nv_uv(
    metal::float4 pos_1,
    metal::float2 res
) {
    return pos_1.xy / metal::max(res, metal::float2(1.0));
}

float package_common_1nv_smoothstep01_(
    float x
) {
    float c = metal::clamp(x, 0.0, 1.0);
    return (c * c) * (3.0 - (2.0 * c));
}

metal::float4 package_common_2nv_rgba_opaque(
    metal::float3 rgb
) {
    return metal::float4(metal::clamp(rgb, metal::float3(0.0), metal::float3(1.0)), 1.0);
}

struct fs_mainInput {
};
struct fs_mainOutput {
    metal::float4 member [[color(0)]];
};
fragment fs_mainOutput fs_main(
  metal::float4 pos [[position]]
, constant Uniforms& u [[buffer(0)]]
) {
    metal::float2 _e3 = u.iResolution;
    metal::float2 _e4 = package_common_1nv_uv(pos, _e3);
    float _e7 = u.iTime;
    float _e10 = u.uSpeed;
    float t = _e7 * _e10;
    float _e21 = package_common_1nv_smoothstep01_(_e4.x + (0.12 * metal::sin((_e4.y * 3.1415927) + t)));
    float _e33 = package_common_1nv_smoothstep01_(_e4.y + (0.12 * metal::cos((_e4.x * 3.1415927) - (t * 0.8))));
    metal::float4 _e36 = u.uColorA;
    metal::float4 _e40 = u.uColorB;
    metal::float3 top = metal::mix(_e36.xyz, _e40.xyz, _e21);
    metal::float4 _e45 = u.uColorC;
    metal::float4 _e49 = u.uColorD;
    metal::float3 bot = metal::mix(_e45.xyz, _e49.xyz, _e21);
    metal::float4 _e53 = package_common_2nv_rgba_opaque(metal::mix(top, bot, _e33));
    return fs_mainOutput { _e53 };
}
"#;

const MSL_AURORA_GLOW: &str = r#"// language: metal2.3
#include <metal_stdlib>
#include <simd/simd.h>

using metal::uint;

struct Uniforms {
    metal::float2 iResolution;
    float iTime;
    float uSpeed;
    metal::float4 uPrimary;
    metal::float4 uSecondary;
    metal::float4 uBackground;
    float uIntensity;
    char _pad7[12];
};

metal::float2 package_common_1nv_uv(
    metal::float4 pos_1,
    metal::float2 res
) {
    return pos_1.xy / metal::max(res, metal::float2(1.0));
}

metal::float4 package_common_2nv_rgba_opaque(
    metal::float3 rgb
) {
    return metal::float4(metal::clamp(rgb, metal::float3(0.0), metal::float3(1.0)), 1.0);
}

struct fs_mainInput {
};
struct fs_mainOutput {
    metal::float4 member [[color(0)]];
};
fragment fs_mainOutput fs_main(
  metal::float4 pos [[position]]
, constant Uniforms& u [[buffer(0)]]
) {
    metal::float2 _e3 = u.iResolution;
    metal::float2 _e4 = package_common_1nv_uv(pos, _e3);
    float _e7 = u.iTime;
    float _e10 = u.uSpeed;
    float t = _e7 * _e10;
    float wave1_ = (0.35 + (0.16 * metal::sin((_e4.x * 4.2) + (t * 0.9)))) + (0.08 * metal::cos((_e4.x * 7.5) - (t * 0.6)));
    float wave2_ = (0.62 + (0.14 * metal::cos((_e4.x * 3.4) - (t * 0.7)))) + (0.07 * metal::sin((_e4.x * 6.3) + (t * 1.1)));
    float d1_ = _e4.y - wave1_;
    float d2_ = _e4.y - wave2_;
    float band1_ = metal::exp((-18.0 * d1_) * d1_);
    float band2_ = metal::exp((-14.0 * d2_) * d2_);
    float _e68 = u.uIntensity;
    float inten = metal::clamp(_e68, 0.0, 2.0);
    metal::float4 _e74 = u.uBackground;
    metal::float4 _e78 = u.uPrimary;
    metal::float4 _e83 = u.uSecondary;
    metal::float3 rgb_1 = _e74.xyz + (((_e78.xyz * band1_) + (_e83.xyz * band2_)) * inten);
    metal::float4 _e89 = package_common_2nv_rgba_opaque(rgb_1);
    return fs_mainOutput { _e89 };
}
"#;

const MSL_RIPPLE_WAVE: &str = r#"// language: metal2.3
#include <metal_stdlib>
#include <simd/simd.h>

using metal::uint;

struct Uniforms {
    metal::float2 iResolution;
    float iTime;
    float uSpeed;
    metal::float4 uColorA;
    metal::float4 uColorB;
    metal::float2 uCenter;
    float uFrequency;
    float uAmplitude;
};

metal::float2 package_common_1nv_uv(
    metal::float4 pos_1,
    metal::float2 res
) {
    return pos_1.xy / metal::max(res, metal::float2(1.0));
}

metal::float4 package_common_2nv_rgba_opaque(
    metal::float3 rgb
) {
    return metal::float4(metal::clamp(rgb, metal::float3(0.0), metal::float3(1.0)), 1.0);
}

struct fs_mainInput {
};
struct fs_mainOutput {
    metal::float4 member [[color(0)]];
};
fragment fs_mainOutput fs_main(
  metal::float4 pos [[position]]
, constant Uniforms& u [[buffer(0)]]
) {
    metal::float2 _e3 = u.iResolution;
    metal::float2 _e4 = package_common_1nv_uv(pos, _e3);
    metal::float2 _e7 = u.uCenter;
    metal::float2 delta = _e4 - _e7;
    float dist = metal::sqrt((delta.x * delta.x) + (delta.y * delta.y));
    float _e19 = u.uFrequency;
    float _e23 = u.iTime;
    float _e26 = u.uSpeed;
    float wave = 0.5 + (0.5 * metal::sin((dist * _e19) - (_e23 * _e26)));
    float atten = metal::exp(-(dist) * 2.5);
    float _e41 = u.uAmplitude;
    float k = metal::clamp(((wave * atten) * _e41) + ((1.0 - atten) * 0.25), 0.0, 1.0);
    metal::float4 _e53 = u.uColorA;
    metal::float4 _e57 = u.uColorB;
    metal::float4 _e60 = package_common_2nv_rgba_opaque(metal::mix(_e53.xyz, _e57.xyz, k));
    return fs_mainOutput { _e60 };
}
"#;

const MSL_NOISE_GRAIN: &str = r#"// language: metal2.3
#include <metal_stdlib>
#include <simd/simd.h>

using metal::uint;

struct Uniforms {
    metal::float2 iResolution;
    float iTime;
    float uAmount;
    metal::float4 uTint;
    metal::float4 uBackground;
    float uScale;
    char _pad6[12];
};

metal::float2 package_common_1nv_uv(
    metal::float4 pos_1,
    metal::float2 res
) {
    return pos_1.xy / metal::max(res, metal::float2(1.0));
}

metal::float4 package_common_2nv_rgba_opaque(
    metal::float3 rgb
) {
    return metal::float4(metal::clamp(rgb, metal::float3(0.0), metal::float3(1.0)), 1.0);
}

struct fs_mainInput {
};
struct fs_mainOutput {
    metal::float4 member [[color(0)]];
};
fragment fs_mainOutput fs_main(
  metal::float4 pos [[position]]
, constant Uniforms& u [[buffer(0)]]
) {
    metal::float2 _e3 = u.iResolution;
    metal::float2 _e4 = package_common_1nv_uv(pos, _e3);
    float _e7 = u.uScale;
    float sc = metal::max(_e7, 1.0);
    float gx = metal::floor(_e4.x * sc);
    float gy = metal::floor(_e4.y * sc);
    float _e23 = u.iTime;
    float grain = 0.5 + ((0.5 * metal::sin(((gx * 12.9898) + (gy * 78.233)) + (_e23 * 1.7))) * metal::cos((gx * 37.719) - (gy * 19.137)));
    float _e41 = u.uAmount;
    float k = metal::clamp(grain * metal::clamp(_e41, 0.0, 1.0), 0.0, 1.0);
    metal::float4 _e51 = u.uBackground;
    metal::float4 _e55 = u.uTint;
    metal::float4 _e58 = package_common_2nv_rgba_opaque(metal::mix(_e51.xyz, _e55.xyz, k));
    return fs_mainOutput { _e58 };
}
"#;

const MSL_CHROMATIC_GLASS: &str = r#"// language: metal2.3
#include <metal_stdlib>
#include <simd/simd.h>

using metal::uint;

struct Uniforms {
    metal::float2 iResolution;
    float iTime;
    float uSpeed;
    metal::float4 uTint;
    float uDispersion;
    float uIntensity;
    char _pad6[8];
};

metal::float2 package_common_1nv_uv(
    metal::float4 pos_1,
    metal::float2 res
) {
    return pos_1.xy / metal::max(res, metal::float2(1.0));
}

metal::float4 package_common_2nv_rgba_opaque(
    metal::float3 rgb
) {
    return metal::float4(metal::clamp(rgb, metal::float3(0.0), metal::float3(1.0)), 1.0);
}

struct fs_mainInput {
};
struct fs_mainOutput {
    metal::float4 member [[color(0)]];
};
fragment fs_mainOutput fs_main(
  metal::float4 pos [[position]]
, constant Uniforms& u [[buffer(0)]]
) {
    metal::float2 _e3 = u.iResolution;
    metal::float2 _e4 = package_common_1nv_uv(pos, _e3);
    float _e7 = u.iTime;
    float _e10 = u.uSpeed;
    float t = _e7 * _e10;
    float phase = (((_e4.x * 0.7) + (_e4.y * 0.5)) * 6.2831855) + t;
    float _e24 = u.uDispersion;
    float disp = _e24 * 3.1415927;
    metal::float3 irid = metal::float3(0.5 + (0.5 * metal::sin(phase)), 0.5 + (0.5 * metal::sin(phase + disp)), 0.5 + (0.5 * metal::sin(phase + (disp * 2.0))));
    float edge = 1.0 - (4.0 * metal::min(metal::min(_e4.x, 1.0 - _e4.x), metal::min(_e4.y, 1.0 - _e4.y)));
    float sheen = (metal::clamp(edge, 0.0, 1.0) * 0.35) + (0.65 * (0.5 + (0.5 * metal::cos(((_e4.x - _e4.y) * 4.5) - (t * 0.6)))));
    float _e85 = u.uIntensity;
    float k = metal::clamp(_e85, 0.0, 1.0);
    metal::float4 _e91 = u.uTint;
    metal::float3 rgb_1 = metal::mix(_e91.xyz, irid, k * 0.55) + metal::float3((sheen * k) * 0.22);
    metal::float4 _e101 = package_common_2nv_rgba_opaque(rgb_1);
    return fs_mainOutput { _e101 };
}
"#;
