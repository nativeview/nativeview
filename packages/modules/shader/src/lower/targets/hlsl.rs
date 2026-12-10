//! Compiled Direct3D HLSL (`SM 5.0`) built-in presets emitted from `packages/modules/shader/shaders/*.wesl`.
//!
//! Do not edit by hand; regenerate with:
//! `cargo run -p nativeview-shader-compiler --example gen_presets -- --write`

use crate::presets::ShaderPreset;

pub(crate) const fn lower(preset: ShaderPreset) -> Option<&'static str> {
    match preset {
        ShaderPreset::Custom => None,
        ShaderPreset::MeshGradient => Some(HLSL_MESH_GRADIENT),
        ShaderPreset::AuroraGlow => Some(HLSL_AURORA_GLOW),
        ShaderPreset::RippleWave => Some(HLSL_RIPPLE_WAVE),
        ShaderPreset::NoiseGrain => Some(HLSL_NOISE_GRAIN),
        ShaderPreset::ChromaticGlass => Some(HLSL_CHROMATIC_GLASS),
    }
}

const HLSL_MESH_GRADIENT: &str = r#"struct Uniforms {
    float2 iResolution;
    float iTime;
    float uSpeed;
    float4 uColorA;
    float4 uColorB;
    float4 uColorC;
    float4 uColorD;
};

cbuffer u : register(b0) { Uniforms u; }

struct FragmentInput_fs_main {
    float4 pos_2 : SV_Position;
};

float2 package_common_1nv_uv(float4 pos_1, float2 res)
{
    return (pos_1.xy / max(res, (1.0).xx));
}

float package_common_1nv_smoothstep01_(float x)
{
    float c = clamp(x, 0.0, 1.0);
    return ((c * c) * (3.0 - (2.0 * c)));
}

float4 package_common_2nv_rgba_opaque(float3 rgb)
{
    return float4(clamp(rgb, (0.0).xxx, (1.0).xxx), 1.0);
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    float4 pos = float4(fragmentinput_fs_main.pos_2.xyz, 1.0 / fragmentinput_fs_main.pos_2.w);
    float2 _e3 = u.iResolution;
    const float2 _e4 = package_common_1nv_uv(pos, _e3);
    float _e7 = u.iTime;
    float _e10 = u.uSpeed;
    float t = (_e7 * _e10);
    const float _e21 = package_common_1nv_smoothstep01_((_e4.x + (0.12 * sin(((_e4.y * 3.1415927) + t)))));
    const float _e33 = package_common_1nv_smoothstep01_((_e4.y + (0.12 * cos(((_e4.x * 3.1415927) - (t * 0.8))))));
    float4 _e36 = u.uColorA;
    float4 _e40 = u.uColorB;
    float3 top = lerp(_e36.xyz, _e40.xyz, _e21);
    float4 _e45 = u.uColorC;
    float4 _e49 = u.uColorD;
    float3 bot = lerp(_e45.xyz, _e49.xyz, _e21);
    const float4 _e53 = package_common_2nv_rgba_opaque(lerp(top, bot, _e33));
    return _e53;
}
"#;

const HLSL_AURORA_GLOW: &str = r#"struct Uniforms {
    float2 iResolution;
    float iTime;
    float uSpeed;
    float4 uPrimary;
    float4 uSecondary;
    float4 uBackground;
    float uIntensity;
    int _end_pad_0;
    int _end_pad_1;
    int _end_pad_2;
};

cbuffer u : register(b0) { Uniforms u; }

struct FragmentInput_fs_main {
    float4 pos_2 : SV_Position;
};

float2 package_common_1nv_uv(float4 pos_1, float2 res)
{
    return (pos_1.xy / max(res, (1.0).xx));
}

float4 package_common_2nv_rgba_opaque(float3 rgb)
{
    return float4(clamp(rgb, (0.0).xxx, (1.0).xxx), 1.0);
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    float4 pos = float4(fragmentinput_fs_main.pos_2.xyz, 1.0 / fragmentinput_fs_main.pos_2.w);
    float2 _e3 = u.iResolution;
    const float2 _e4 = package_common_1nv_uv(pos, _e3);
    float _e7 = u.iTime;
    float _e10 = u.uSpeed;
    float t = (_e7 * _e10);
    float wave1_ = ((0.35 + (0.16 * sin(((_e4.x * 4.2) + (t * 0.9))))) + (0.08 * cos(((_e4.x * 7.5) - (t * 0.6)))));
    float wave2_ = ((0.62 + (0.14 * cos(((_e4.x * 3.4) - (t * 0.7))))) + (0.07 * sin(((_e4.x * 6.3) + (t * 1.1)))));
    float d1_ = (_e4.y - wave1_);
    float d2_ = (_e4.y - wave2_);
    float band1_ = exp(((-18.0 * d1_) * d1_));
    float band2_ = exp(((-14.0 * d2_) * d2_));
    float _e68 = u.uIntensity;
    float inten = clamp(_e68, 0.0, 2.0);
    float4 _e74 = u.uBackground;
    float4 _e78 = u.uPrimary;
    float4 _e83 = u.uSecondary;
    float3 rgb_1 = (_e74.xyz + (((_e78.xyz * band1_) + (_e83.xyz * band2_)) * inten));
    const float4 _e89 = package_common_2nv_rgba_opaque(rgb_1);
    return _e89;
}
"#;

const HLSL_RIPPLE_WAVE: &str = r#"struct Uniforms {
    float2 iResolution;
    float iTime;
    float uSpeed;
    float4 uColorA;
    float4 uColorB;
    float2 uCenter;
    float uFrequency;
    float uAmplitude;
};

cbuffer u : register(b0) { Uniforms u; }

struct FragmentInput_fs_main {
    float4 pos_2 : SV_Position;
};

float2 package_common_1nv_uv(float4 pos_1, float2 res)
{
    return (pos_1.xy / max(res, (1.0).xx));
}

float4 package_common_2nv_rgba_opaque(float3 rgb)
{
    return float4(clamp(rgb, (0.0).xxx, (1.0).xxx), 1.0);
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    float4 pos = float4(fragmentinput_fs_main.pos_2.xyz, 1.0 / fragmentinput_fs_main.pos_2.w);
    float2 _e3 = u.iResolution;
    const float2 _e4 = package_common_1nv_uv(pos, _e3);
    float2 _e7 = u.uCenter;
    float2 delta = (_e4 - _e7);
    float dist = sqrt(((delta.x * delta.x) + (delta.y * delta.y)));
    float _e19 = u.uFrequency;
    float _e23 = u.iTime;
    float _e26 = u.uSpeed;
    float wave = (0.5 + (0.5 * sin(((dist * _e19) - (_e23 * _e26)))));
    float atten = exp((-(dist) * 2.5));
    float _e41 = u.uAmplitude;
    float k = clamp((((wave * atten) * _e41) + ((1.0 - atten) * 0.25)), 0.0, 1.0);
    float4 _e53 = u.uColorA;
    float4 _e57 = u.uColorB;
    const float4 _e60 = package_common_2nv_rgba_opaque(lerp(_e53.xyz, _e57.xyz, k));
    return _e60;
}
"#;

const HLSL_NOISE_GRAIN: &str = r#"struct Uniforms {
    float2 iResolution;
    float iTime;
    float uAmount;
    float4 uTint;
    float4 uBackground;
    float uScale;
    int _end_pad_0;
    int _end_pad_1;
    int _end_pad_2;
};

cbuffer u : register(b0) { Uniforms u; }

struct FragmentInput_fs_main {
    float4 pos_2 : SV_Position;
};

float2 package_common_1nv_uv(float4 pos_1, float2 res)
{
    return (pos_1.xy / max(res, (1.0).xx));
}

float4 package_common_2nv_rgba_opaque(float3 rgb)
{
    return float4(clamp(rgb, (0.0).xxx, (1.0).xxx), 1.0);
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    float4 pos = float4(fragmentinput_fs_main.pos_2.xyz, 1.0 / fragmentinput_fs_main.pos_2.w);
    float2 _e3 = u.iResolution;
    const float2 _e4 = package_common_1nv_uv(pos, _e3);
    float _e7 = u.uScale;
    float sc = max(_e7, 1.0);
    float gx = floor((_e4.x * sc));
    float gy = floor((_e4.y * sc));
    float _e23 = u.iTime;
    float grain = (0.5 + ((0.5 * sin((((gx * 12.9898) + (gy * 78.233)) + (_e23 * 1.7)))) * cos(((gx * 37.719) - (gy * 19.137)))));
    float _e41 = u.uAmount;
    float k = clamp((grain * clamp(_e41, 0.0, 1.0)), 0.0, 1.0);
    float4 _e51 = u.uBackground;
    float4 _e55 = u.uTint;
    const float4 _e58 = package_common_2nv_rgba_opaque(lerp(_e51.xyz, _e55.xyz, k));
    return _e58;
}
"#;

const HLSL_CHROMATIC_GLASS: &str = r#"struct Uniforms {
    float2 iResolution;
    float iTime;
    float uSpeed;
    float4 uTint;
    float uDispersion;
    float uIntensity;
    int _end_pad_0;
    int _end_pad_1;
};

cbuffer u : register(b0) { Uniforms u; }

struct FragmentInput_fs_main {
    float4 pos_2 : SV_Position;
};

float2 package_common_1nv_uv(float4 pos_1, float2 res)
{
    return (pos_1.xy / max(res, (1.0).xx));
}

float4 package_common_2nv_rgba_opaque(float3 rgb)
{
    return float4(clamp(rgb, (0.0).xxx, (1.0).xxx), 1.0);
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    float4 pos = float4(fragmentinput_fs_main.pos_2.xyz, 1.0 / fragmentinput_fs_main.pos_2.w);
    float2 _e3 = u.iResolution;
    const float2 _e4 = package_common_1nv_uv(pos, _e3);
    float _e7 = u.iTime;
    float _e10 = u.uSpeed;
    float t = (_e7 * _e10);
    float phase = ((((_e4.x * 0.7) + (_e4.y * 0.5)) * 6.2831855) + t);
    float _e24 = u.uDispersion;
    float disp = (_e24 * 3.1415927);
    float3 irid = float3((0.5 + (0.5 * sin(phase))), (0.5 + (0.5 * sin((phase + disp)))), (0.5 + (0.5 * sin((phase + (disp * 2.0))))));
    float edge = (1.0 - (4.0 * min(min(_e4.x, (1.0 - _e4.x)), min(_e4.y, (1.0 - _e4.y)))));
    float sheen = ((clamp(edge, 0.0, 1.0) * 0.35) + (0.65 * (0.5 + (0.5 * cos((((_e4.x - _e4.y) * 4.5) - (t * 0.6)))))));
    float _e85 = u.uIntensity;
    float k = clamp(_e85, 0.0, 1.0);
    float4 _e91 = u.uTint;
    float3 rgb_1 = (lerp(_e91.xyz, irid, (k * 0.55)) + (((sheen * k) * 0.22)).xxx);
    const float4 _e101 = package_common_2nv_rgba_opaque(rgb_1);
    return _e101;
}
"#;
