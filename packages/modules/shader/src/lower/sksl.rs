//! SkSL (Skia `SkRuntimeEffect` & Android 13+ AGSL `RuntimeShader`) lowering for built-in presets.

use crate::presets::ShaderPreset;

pub(super) const fn lower(preset: ShaderPreset) -> Option<&'static str> {
    match preset {
        ShaderPreset::Custom => None,
        ShaderPreset::MeshGradient => Some(SKSL_MESH_GRADIENT),
        ShaderPreset::AuroraGlow => Some(SKSL_AURORA_GLOW),
        ShaderPreset::RippleWave => Some(SKSL_RIPPLE_WAVE),
        ShaderPreset::NoiseGrain => Some(SKSL_NOISE_GRAIN),
        ShaderPreset::ChromaticGlass => Some(SKSL_CHROMATIC_GLASS),
    }
}

const SKSL_MESH_GRADIENT: &str = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float4 uColorA;
uniform float4 uColorB;
uniform float4 uColorC;
uniform float4 uColorD;
uniform float uSpeed;

half4 main(float2 fragCoord) {
    float2 res = max(iResolution, float2(1.0));
    float2 uv = fragCoord / res;
    float t = iTime * uSpeed;
    float wx = clamp(uv.x + 0.12 * sin(uv.y * 3.1415926 + t), 0.0, 1.0);
    float wy = clamp(uv.y + 0.12 * cos(uv.x * 3.1415926 - t * 0.8), 0.0, 1.0);
    float sx = wx * wx * (3.0 - 2.0 * wx);
    float sy = wy * wy * (3.0 - 2.0 * wy);
    float3 top = mix(uColorA.rgb, uColorB.rgb, sx);
    float3 bot = mix(uColorC.rgb, uColorD.rgb, sx);
    float3 rgb = clamp(mix(top, bot, sy), 0.0, 1.0);
    return half4(half3(rgb), 1.0);
}
"#;

const SKSL_AURORA_GLOW: &str = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float4 uPrimary;
uniform float4 uSecondary;
uniform float4 uBackground;
uniform float uIntensity;
uniform float uSpeed;

half4 main(float2 fragCoord) {
    float2 res = max(iResolution, float2(1.0));
    float2 uv = fragCoord / res;
    float t = iTime * uSpeed;
    float wave1 = 0.35 + 0.16 * sin(uv.x * 4.2 + t * 0.9) + 0.08 * cos(uv.x * 7.5 - t * 0.6);
    float wave2 = 0.62 + 0.14 * cos(uv.x * 3.4 - t * 0.7) + 0.07 * sin(uv.x * 6.3 + t * 1.1);
    float d1 = uv.y - wave1;
    float d2 = uv.y - wave2;
    float band1 = exp(-18.0 * d1 * d1);
    float band2 = exp(-14.0 * d2 * d2);
    float inten = clamp(uIntensity, 0.0, 2.0);
    float3 rgb = clamp(uBackground.rgb + (uPrimary.rgb * band1 + uSecondary.rgb * band2) * inten, 0.0, 1.0);
    return half4(half3(rgb), 1.0);
}
"#;

const SKSL_RIPPLE_WAVE: &str = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float4 uColorA;
uniform float4 uColorB;
uniform float2 uCenter;
uniform float uFrequency;
uniform float uAmplitude;
uniform float uSpeed;

half4 main(float2 fragCoord) {
    float2 res = max(iResolution, float2(1.0));
    float2 uv = fragCoord / res;
    float2 delta = uv - uCenter;
    float dist = sqrt(delta.x * delta.x + delta.y * delta.y);
    float wave = 0.5 + 0.5 * sin(dist * uFrequency - iTime * uSpeed);
    float atten = exp(-dist * 2.5);
    float k = clamp(wave * atten * uAmplitude + (1.0 - atten) * 0.25, 0.0, 1.0);
    float3 rgb = clamp(mix(uColorA.rgb, uColorB.rgb, k), 0.0, 1.0);
    return half4(half3(rgb), 1.0);
}
"#;

const SKSL_NOISE_GRAIN: &str = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float4 uTint;
uniform float4 uBackground;
uniform float uAmount;
uniform float uScale;

half4 main(float2 fragCoord) {
    float2 res = max(iResolution, float2(1.0));
    float2 uv = fragCoord / res;
    float sc = max(uScale, 1.0);
    float gx = floor(uv.x * sc);
    float gy = floor(uv.y * sc);
    float grain = 0.5 + 0.5 * sin(gx * 12.9898 + gy * 78.233 + iTime * 1.7) * cos(gx * 37.719 - gy * 19.137);
    float k = clamp(grain * clamp(uAmount, 0.0, 1.0), 0.0, 1.0);
    float3 rgb = clamp(mix(uBackground.rgb, uTint.rgb, k), 0.0, 1.0);
    return half4(half3(rgb), 1.0);
}
"#;

const SKSL_CHROMATIC_GLASS: &str = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float4 uTint;
uniform float uDispersion;
uniform float uIntensity;
uniform float uSpeed;

half4 main(float2 fragCoord) {
    float2 res = max(iResolution, float2(1.0));
    float2 uv = fragCoord / res;
    float t = iTime * uSpeed;
    float phase = (uv.x * 0.7 + uv.y * 0.5) * 6.2831853 + t;
    float disp = uDispersion * 3.1415926;
    float3 irid = float3(
        0.5 + 0.5 * sin(phase),
        0.5 + 0.5 * sin(phase + disp),
        0.5 + 0.5 * sin(phase + disp * 2.0)
    );
    float edge = 1.0 - 4.0 * min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    float sheen = clamp(edge, 0.0, 1.0) * 0.35 + 0.65 * (0.5 + 0.5 * cos((uv.x - uv.y) * 4.5 - t * 0.6));
    float k = clamp(uIntensity, 0.0, 1.0);
    float3 rgb = clamp(mix(uTint.rgb, irid, k * 0.55) + float3(sheen * k * 0.22), 0.0, 1.0);
    return half4(half3(rgb), 1.0);
}
"#;
