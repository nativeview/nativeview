// Compiled Android AGSL (SkSL-compatible) built-in presets emitted from
// `packages/modules/shader/shaders/*.wesl`.
//
// Do not edit by hand; regenerate with:
// `cargo run -p nativeview-shader-compiler --example gen_presets -- --write`

package io.github.nativeview.modules.shader;

import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;

final class ShaderPresetAgslSources {
    private ShaderPresetAgslSources() {}

    static String forPreset(int preset) {
        switch (preset) {
            case ShaderPreset.MESH_GRADIENT: return MESH_GRADIENT;
            case ShaderPreset.AURORA_GLOW: return AURORA_GLOW;
            case ShaderPreset.RIPPLE_WAVE: return RIPPLE_WAVE;
            case ShaderPreset.NOISE_GRAIN: return NOISE_GRAIN;
            case ShaderPreset.CHROMATIC_GLASS: return CHROMATIC_GLASS;
            default: return null;
        }
    }

    static final String MESH_GRADIENT =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float uSpeed;\n"
            + "uniform float4 uColorA;\n"
            + "uniform float4 uColorB;\n"
            + "uniform float4 uColorC;\n"
            + "uniform float4 uColorD;\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res);\n"
            + "float package_common_u_1nv_smoothstep01(float x);\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb);\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res) {\n"
            + "    return (((pos).xy) / (max(res, float2(1.0))));\n"
            + "}\n"
            + "\n"
            + "float package_common_u_1nv_smoothstep01(float x) {\n"
            + "    float _nv_e3 = clamp(x, 0.0, 1.0);\n"
            + "    return ((((_nv_e3) * (_nv_e3))) * (((3.0) - (((2.0) * (_nv_e3))))));\n"
            + "}\n"
            + "\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb) {\n"
            + "    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);\n"
            + "}\n"
            + "\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);\n"
            + "    float _nv_e11 = ((iTime) * (uSpeed));\n"
            + "    float _nv_e21 = package_common_u_1nv_smoothstep01((((_nv_e4).x) + (((0.12) * (sin((((((_nv_e4).y) * (3.1415927))) + (_nv_e11))))))));\n"
            + "    float _nv_e33 = package_common_u_1nv_smoothstep01((((_nv_e4).y) + (((0.12) * (cos((((((_nv_e4).x) * (3.1415927))) - (((_nv_e11) * (0.8))))))))));\n"
            + "    float3 _nv_e42 = mix((uColorA).xyz, (uColorB).xyz, _nv_e21);\n"
            + "    float3 _nv_e51 = mix((uColorC).xyz, (uColorD).xyz, _nv_e21);\n"
            + "    float4 _nv_e53 = package_common_u_2nv_rgba_opaque(mix(_nv_e42, _nv_e51, _nv_e33));\n"
            + "    return half4(_nv_e53);\n"
            + "}\n";

    static final String AURORA_GLOW =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float uSpeed;\n"
            + "uniform float4 uPrimary;\n"
            + "uniform float4 uSecondary;\n"
            + "uniform float4 uBackground;\n"
            + "uniform float uIntensity;\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res);\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb);\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res) {\n"
            + "    return (((pos).xy) / (max(res, float2(1.0))));\n"
            + "}\n"
            + "\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb) {\n"
            + "    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);\n"
            + "}\n"
            + "\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);\n"
            + "    float _nv_e11 = ((iTime) * (uSpeed));\n"
            + "    float _nv_e32 = ((((0.35) + (((0.16) * (sin((((((_nv_e4).x) * (4.2))) + (((_nv_e11) * (0.9)))))))))) + (((0.08) * (cos((((((_nv_e4).x) * (7.5))) - (((_nv_e11) * (0.6)))))))));\n"
            + "    float _nv_e53 = ((((0.62) + (((0.14) * (cos((((((_nv_e4).x) * (3.4))) - (((_nv_e11) * (0.7)))))))))) + (((0.07) * (sin((((((_nv_e4).x) * (6.3))) + (((_nv_e11) * (1.1)))))))));\n"
            + "    float _nv_e55 = (((_nv_e4).y) - (_nv_e32));\n"
            + "    float _nv_e57 = (((_nv_e4).y) - (_nv_e53));\n"
            + "    float _nv_e61 = exp(((((-18.0) * (_nv_e55))) * (_nv_e55)));\n"
            + "    float _nv_e65 = exp(((((-14.0) * (_nv_e57))) * (_nv_e57)));\n"
            + "    float _nv_e71 = clamp(uIntensity, 0.0, 2.0);\n"
            + "    float3 _nv_e88 = (((uBackground).xyz) + ((((((((uPrimary).xyz) * (_nv_e61))) + ((((uSecondary).xyz) * (_nv_e65))))) * (_nv_e71))));\n"
            + "    float4 _nv_e89 = package_common_u_2nv_rgba_opaque(_nv_e88);\n"
            + "    return half4(_nv_e89);\n"
            + "}\n";

    static final String RIPPLE_WAVE =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float uSpeed;\n"
            + "uniform float4 uColorA;\n"
            + "uniform float4 uColorB;\n"
            + "uniform float2 uCenter;\n"
            + "uniform float uFrequency;\n"
            + "uniform float uAmplitude;\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res);\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb);\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res) {\n"
            + "    return (((pos).xy) / (max(res, float2(1.0))));\n"
            + "}\n"
            + "\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb) {\n"
            + "    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);\n"
            + "}\n"
            + "\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);\n"
            + "    float2 _nv_e8 = ((_nv_e4) - (uCenter));\n"
            + "    float _nv_e16 = sqrt((((((_nv_e8).x) * ((_nv_e8).x))) + ((((_nv_e8).y) * ((_nv_e8).y)))));\n"
            + "    float _nv_e33 = ((0.5) + (((0.5) * (sin(((((_nv_e16) * (uFrequency))) - (((iTime) * (uSpeed)))))))));\n"
            + "    float _nv_e37 = exp((((-(_nv_e16))) * (2.5)));\n"
            + "    float _nv_e50 = clamp(((((((_nv_e33) * (_nv_e37))) * (uAmplitude))) + (((((1.0) - (_nv_e37))) * (0.25)))), 0.0, 1.0);\n"
            + "    float4 _nv_e60 = package_common_u_2nv_rgba_opaque(mix((uColorA).xyz, (uColorB).xyz, _nv_e50));\n"
            + "    return half4(_nv_e60);\n"
            + "}\n";

    static final String NOISE_GRAIN =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float uAmount;\n"
            + "uniform float4 uTint;\n"
            + "uniform float4 uBackground;\n"
            + "uniform float uScale;\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res);\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb);\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res) {\n"
            + "    return (((pos).xy) / (max(res, float2(1.0))));\n"
            + "}\n"
            + "\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb) {\n"
            + "    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);\n"
            + "}\n"
            + "\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);\n"
            + "    float _nv_e9 = max(uScale, 1.0);\n"
            + "    float _nv_e12 = floor((((_nv_e4).x) * (_nv_e9)));\n"
            + "    float _nv_e15 = floor((((_nv_e4).y) * (_nv_e9)));\n"
            + "    float _nv_e38 = ((0.5) + (((((0.5) * (sin(((((((_nv_e12) * (12.9898))) + (((_nv_e15) * (78.233))))) + (((iTime) * (1.7)))))))) * (cos(((((_nv_e12) * (37.719))) - (((_nv_e15) * (19.137)))))))));\n"
            + "    float _nv_e48 = clamp(((_nv_e38) * (clamp(uAmount, 0.0, 1.0))), 0.0, 1.0);\n"
            + "    float4 _nv_e58 = package_common_u_2nv_rgba_opaque(mix((uBackground).xyz, (uTint).xyz, _nv_e48));\n"
            + "    return half4(_nv_e58);\n"
            + "}\n";

    static final String CHROMATIC_GLASS =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float uSpeed;\n"
            + "uniform float4 uTint;\n"
            + "uniform float uDispersion;\n"
            + "uniform float uIntensity;\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res);\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb);\n"
            + "\n"
            + "float2 package_common_u_1nv_uv(float4 pos, float2 res) {\n"
            + "    return (((pos).xy) / (max(res, float2(1.0))));\n"
            + "}\n"
            + "\n"
            + "float4 package_common_u_2nv_rgba_opaque(float3 rgb) {\n"
            + "    return float4(clamp(rgb, float3(0.0), float3(1.0)), 1.0);\n"
            + "}\n"
            + "\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 _nv_e4 = package_common_u_1nv_uv(float4(fragCoord, 0.0, 1.0), iResolution);\n"
            + "    float _nv_e11 = ((iTime) * (uSpeed));\n"
            + "    float _nv_e21 = (((((((((_nv_e4).x) * (0.7))) + ((((_nv_e4).y) * (0.5))))) * (6.2831855))) + (_nv_e11));\n"
            + "    float _nv_e26 = ((uDispersion) * (3.1415927));\n"
            + "    float3 _nv_e46 = float3(((0.5) + (((0.5) * (sin(_nv_e21))))), ((0.5) + (((0.5) * (sin(((_nv_e21) + (_nv_e26))))))), ((0.5) + (((0.5) * (sin(((_nv_e21) + (((_nv_e26) * (2.0))))))))));\n"
            + "    float _nv_e61 = ((1.0) - (((4.0) * (min(min((_nv_e4).x, ((1.0) - ((_nv_e4).x))), min((_nv_e4).y, ((1.0) - ((_nv_e4).y))))))));\n"
            + "    float _nv_e82 = ((((clamp(_nv_e61, 0.0, 1.0)) * (0.35))) + (((0.65) * (((0.5) + (((0.5) * (cos((((((((_nv_e4).x) - ((_nv_e4).y))) * (4.5))) - (((_nv_e11) * (0.6)))))))))))));\n"
            + "    float _nv_e88 = clamp(uIntensity, 0.0, 1.0);\n"
            + "    float3 _nv_e100 = ((mix((uTint).xyz, _nv_e46, ((_nv_e88) * (0.55)))) + (float3(((((_nv_e82) * (_nv_e88))) * (0.22)))));\n"
            + "    float4 _nv_e101 = package_common_u_2nv_rgba_opaque(_nv_e100);\n"
            + "    return half4(_nv_e101);\n"
            + "}\n";
}
