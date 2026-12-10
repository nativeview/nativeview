//! Compiled SkSL (`SkRuntimeEffect` / Android AGSL) built-in presets emitted from `packages/modules/shader/shaders/*.wesl`.
//!
//! Do not edit by hand; regenerate with:
//! `cargo run -p nativeview-shader-compiler --example gen_presets -- --write`

use crate::presets::ShaderPreset;

pub(crate) const fn lower(preset: ShaderPreset) -> Option<&'static str> {
    match preset {
        ShaderPreset::Custom => None,
        ShaderPreset::MeshGradient => Some(SKSL_MESH_GRADIENT),
        ShaderPreset::AuroraGlow => Some(SKSL_AURORA_GLOW),
        ShaderPreset::RippleWave => Some(SKSL_RIPPLE_WAVE),
        ShaderPreset::NoiseGrain => Some(SKSL_NOISE_GRAIN),
        ShaderPreset::ChromaticGlass => Some(SKSL_CHROMATIC_GLASS),
    }
}

const SKSL_MESH_GRADIENT: &str = r#"uniform float2 iResolution;
uniform float iTime;
uniform float uSpeed;
uniform float4 uColorA;
uniform float4 uColorB;
uniform float4 uColorC;
uniform float4 uColorD;

float2 package_common_u_1nv_uv(float4 pos, float2 res);
float package_common_u_1nv_smoothstep01(float x);
float4 package_common_u_2nv_rgba_opaque(float3 rgb);

float2 package_common_u_1nv_uv(float4 pos, float2 res) {
    return (((pos).xy) / (max(res, float2(1.0))));
}

float package_common_u_1nv_smoothstep01(float x) {
    float _nv_e3 = clamp(x, 0.0, 1.0);
    return ((((_nv_e3) * (_nv_e3))) * (((3.0) - (((2.0) * (_nv_e3))))));
}

float4 package_common_u_2nv_rgba_opaque(float3 rgb) {
    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);
}

half4 main(float2 fragCoord) {
    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);
    float _nv_e11 = ((iTime) * (uSpeed));
    float _nv_e21 = package_common_u_1nv_smoothstep01((((_nv_e4).x) + (((0.12) * (sin((((((_nv_e4).y) * (3.1415927))) + (_nv_e11))))))));
    float _nv_e33 = package_common_u_1nv_smoothstep01((((_nv_e4).y) + (((0.12) * (cos((((((_nv_e4).x) * (3.1415927))) - (((_nv_e11) * (0.8))))))))));
    float3 _nv_e42 = mix((uColorA).xyz, (uColorB).xyz, _nv_e21);
    float3 _nv_e51 = mix((uColorC).xyz, (uColorD).xyz, _nv_e21);
    float4 _nv_e53 = package_common_u_2nv_rgba_opaque(mix(_nv_e42, _nv_e51, _nv_e33));
    return half4(_nv_e53);
}
"#;

const SKSL_AURORA_GLOW: &str = r#"uniform float2 iResolution;
uniform float iTime;
uniform float uSpeed;
uniform float4 uPrimary;
uniform float4 uSecondary;
uniform float4 uBackground;
uniform float uIntensity;

float2 package_common_u_1nv_uv(float4 pos, float2 res);
float4 package_common_u_2nv_rgba_opaque(float3 rgb);

float2 package_common_u_1nv_uv(float4 pos, float2 res) {
    return (((pos).xy) / (max(res, float2(1.0))));
}

float4 package_common_u_2nv_rgba_opaque(float3 rgb) {
    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);
}

half4 main(float2 fragCoord) {
    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);
    float _nv_e11 = ((iTime) * (uSpeed));
    float _nv_e32 = ((((0.35) + (((0.16) * (sin((((((_nv_e4).x) * (4.2))) + (((_nv_e11) * (0.9)))))))))) + (((0.08) * (cos((((((_nv_e4).x) * (7.5))) - (((_nv_e11) * (0.6)))))))));
    float _nv_e53 = ((((0.62) + (((0.14) * (cos((((((_nv_e4).x) * (3.4))) - (((_nv_e11) * (0.7)))))))))) + (((0.07) * (sin((((((_nv_e4).x) * (6.3))) + (((_nv_e11) * (1.1)))))))));
    float _nv_e55 = (((_nv_e4).y) - (_nv_e32));
    float _nv_e57 = (((_nv_e4).y) - (_nv_e53));
    float _nv_e61 = exp(((((-18.0) * (_nv_e55))) * (_nv_e55)));
    float _nv_e65 = exp(((((-14.0) * (_nv_e57))) * (_nv_e57)));
    float _nv_e71 = clamp(uIntensity, 0.0, 2.0);
    float3 _nv_e88 = (((uBackground).xyz) + ((((((((uPrimary).xyz) * (_nv_e61))) + ((((uSecondary).xyz) * (_nv_e65))))) * (_nv_e71))));
    float4 _nv_e89 = package_common_u_2nv_rgba_opaque(_nv_e88);
    return half4(_nv_e89);
}
"#;

const SKSL_RIPPLE_WAVE: &str = r#"uniform float2 iResolution;
uniform float iTime;
uniform float uSpeed;
uniform float4 uColorA;
uniform float4 uColorB;
uniform float2 uCenter;
uniform float uFrequency;
uniform float uAmplitude;

float2 package_common_u_1nv_uv(float4 pos, float2 res);
float4 package_common_u_2nv_rgba_opaque(float3 rgb);

float2 package_common_u_1nv_uv(float4 pos, float2 res) {
    return (((pos).xy) / (max(res, float2(1.0))));
}

float4 package_common_u_2nv_rgba_opaque(float3 rgb) {
    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);
}

half4 main(float2 fragCoord) {
    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);
    float2 _nv_e8 = ((_nv_e4) - (uCenter));
    float _nv_e16 = sqrt((((((_nv_e8).x) * ((_nv_e8).x))) + ((((_nv_e8).y) * ((_nv_e8).y)))));
    float _nv_e33 = ((0.5) + (((0.5) * (sin(((((_nv_e16) * (uFrequency))) - (((iTime) * (uSpeed)))))))));
    float _nv_e37 = exp((((-(_nv_e16))) * (2.5)));
    float _nv_e50 = clamp(((((((_nv_e33) * (_nv_e37))) * (uAmplitude))) + (((((1.0) - (_nv_e37))) * (0.25)))), 0.0, 1.0);
    float4 _nv_e60 = package_common_u_2nv_rgba_opaque(mix((uColorA).xyz, (uColorB).xyz, _nv_e50));
    return half4(_nv_e60);
}
"#;

const SKSL_NOISE_GRAIN: &str = r#"uniform float2 iResolution;
uniform float iTime;
uniform float uAmount;
uniform float4 uTint;
uniform float4 uBackground;
uniform float uScale;

float2 package_common_u_1nv_uv(float4 pos, float2 res);
float4 package_common_u_2nv_rgba_opaque(float3 rgb);

float2 package_common_u_1nv_uv(float4 pos, float2 res) {
    return (((pos).xy) / (max(res, float2(1.0))));
}

float4 package_common_u_2nv_rgba_opaque(float3 rgb) {
    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);
}

half4 main(float2 fragCoord) {
    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);
    float _nv_e9 = max(uScale, 1.0);
    float _nv_e12 = floor((((_nv_e4).x) * (_nv_e9)));
    float _nv_e15 = floor((((_nv_e4).y) * (_nv_e9)));
    float _nv_e38 = ((0.5) + (((((0.5) * (sin(((((((_nv_e12) * (12.9898))) + (((_nv_e15) * (78.233))))) + (((iTime) * (1.7)))))))) * (cos(((((_nv_e12) * (37.719))) - (((_nv_e15) * (19.137)))))))));
    float _nv_e48 = clamp(((_nv_e38) * (clamp(uAmount, 0.0, 1.0))), 0.0, 1.0);
    float4 _nv_e58 = package_common_u_2nv_rgba_opaque(mix((uBackground).xyz, (uTint).xyz, _nv_e48));
    return half4(_nv_e58);
}
"#;

const SKSL_CHROMATIC_GLASS: &str = r#"uniform float2 iResolution;
uniform float iTime;
uniform float uSpeed;
uniform float4 uTint;
uniform float uDispersion;
uniform float uIntensity;

float2 package_common_u_1nv_uv(float4 pos, float2 res);
float4 package_common_u_2nv_rgba_opaque(float3 rgb);

float2 package_common_u_1nv_uv(float4 pos, float2 res) {
    return (((pos).xy) / (max(res, float2(1.0))));
}

float4 package_common_u_2nv_rgba_opaque(float3 rgb) {
    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);
}

half4 main(float2 fragCoord) {
    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);
    float _nv_e11 = ((iTime) * (uSpeed));
    float _nv_e21 = (((((((((_nv_e4).x) * (0.7))) + ((((_nv_e4).y) * (0.5))))) * (6.2831855))) + (_nv_e11));
    float _nv_e26 = ((uDispersion) * (3.1415927));
    float3 _nv_e46 = float3(((0.5) + (((0.5) * (sin(_nv_e21))))), ((0.5) + (((0.5) * (sin(((_nv_e21) + (_nv_e26))))))), ((0.5) + (((0.5) * (sin(((_nv_e21) + (((_nv_e26) * (2.0))))))))));
    float _nv_e61 = ((1.0) - (((4.0) * (min(min((_nv_e4).x, ((1.0) - ((_nv_e4).x))), min((_nv_e4).y, ((1.0) - ((_nv_e4).y))))))));
    float _nv_e82 = ((((clamp(_nv_e61, 0.0, 1.0)) * (0.35))) + (((0.65) * (((0.5) + (((0.5) * (cos((((((((_nv_e4).x) - ((_nv_e4).y))) * (4.5))) - (((_nv_e11) * (0.6)))))))))))));
    float _nv_e88 = clamp(uIntensity, 0.0, 1.0);
    float3 _nv_e100 = ((mix((uTint).xyz, _nv_e46, ((_nv_e88) * (0.55)))) + (float3(((((_nv_e82) * (_nv_e88))) * (0.22)))));
    float4 _nv_e101 = package_common_u_2nv_rgba_opaque(_nv_e100);
    return half4(_nv_e101);
}
"#;
