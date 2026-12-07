package io.github.nativeview.modules.shader;

import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;

/**
 * Deterministic CPU reference evaluator matching {@code packages/modules/shader/src/cpu.rs}
 * across all 5 built-in presets + {@code Custom} fallback, plus Android 13+ AGSL (SkSL-compatible)
 * preset shader sources matching {@code packages/modules/shader/src/lower/sksl.rs}.
 */
public final class ShaderPresetEvaluator {
    public static final long U_COLOR_A = Xxh64.constId("uColorA");
    public static final long U_COLOR_B = Xxh64.constId("uColorB");
    public static final long U_COLOR_C = Xxh64.constId("uColorC");
    public static final long U_COLOR_D = Xxh64.constId("uColorD");
    public static final long U_PRIMARY = Xxh64.constId("uPrimary");
    public static final long U_SECONDARY = Xxh64.constId("uSecondary");
    public static final long U_BACKGROUND = Xxh64.constId("uBackground");
    public static final long U_TINT = Xxh64.constId("uTint");
    public static final long U_CENTER = Xxh64.constId("uCenter");
    public static final long U_SPEED = Xxh64.constId("uSpeed");
    public static final long U_INTENSITY = Xxh64.constId("uIntensity");
    public static final long U_FREQUENCY = Xxh64.constId("uFrequency");
    public static final long U_AMPLITUDE = Xxh64.constId("uAmplitude");
    public static final long U_AMOUNT = Xxh64.constId("uAmount");
    public static final long U_SCALE = Xxh64.constId("uScale");
    public static final long U_DISPERSION = Xxh64.constId("uDispersion");

    static final int DEF_MESH_A = ShaderUniforms.packRgb(37, 99, 235);
    static final int DEF_MESH_B = ShaderUniforms.packRgb(124, 58, 237);
    static final int DEF_MESH_C = ShaderUniforms.packRgb(14, 165, 233);
    static final int DEF_MESH_D = ShaderUniforms.packRgb(236, 72, 153);

    static final int DEF_AURORA_PRIMARY = ShaderUniforms.packRgb(34, 211, 238);
    static final int DEF_AURORA_SECONDARY = ShaderUniforms.packRgb(168, 85, 247);
    static final int DEF_AURORA_BG = ShaderUniforms.packRgb(9, 13, 28);

    static final int DEF_RIPPLE_A = ShaderUniforms.packRgb(15, 23, 42);
    static final int DEF_RIPPLE_B = ShaderUniforms.packRgb(56, 189, 248);

    static final int DEF_NOISE_TINT = ShaderUniforms.packRgb(226, 232, 240);
    static final int DEF_NOISE_BG = ShaderUniforms.packRgb(24, 24, 32);

    static final int DEF_GLASS_TINT = ShaderUniforms.packRgb(30, 41, 59);

    public static final int CUSTOM_FALLBACK_ARGB = (0xFF << 24) | (15 << 16) | (23 << 8) | 42;

    private static final float PI = (float) Math.PI;
    private static final float TAU = (float) (Math.PI * 2.0);

    private ShaderPresetEvaluator() {}

    /** Returns the Android 13+ AGSL (SkSL-compatible) source for a built-in preset, or {@code null} for {@code Custom}. */
    public static String agslSource(int preset) {
        switch (preset) {
            case ShaderPreset.MESH_GRADIENT: return AGSL_MESH_GRADIENT;
            case ShaderPreset.AURORA_GLOW: return AGSL_AURORA_GLOW;
            case ShaderPreset.RIPPLE_WAVE: return AGSL_RIPPLE_WAVE;
            case ShaderPreset.NOISE_GRAIN: return AGSL_NOISE_GRAIN;
            case ShaderPreset.CHROMATIC_GLASS: return AGSL_CHROMATIC_GLASS;
            default: return null;
        }
    }

    /** Evaluates {@code preset} at normalized {@code (u, v)} and {@code timeS}, returning Android ARGB8888. */
    public static int evalArgb(int preset, float u, float v, float timeS, ShaderUniforms.View uniforms) {
        final float su = ShaderUniforms.sanitizeF32(u);
        final float sv = ShaderUniforms.sanitizeF32(v);
        final float time = ShaderUniforms.sanitizeF32(timeS);
        final float[] c0 = new float[4];
        final float[] c1 = new float[4];
        final float[] c2 = new float[4];
        final float[] c3 = new float[4];
        final float[] v2 = new float[2];
        switch (preset) {
            case ShaderPreset.MESH_GRADIENT: {
                rgbaOr(uniforms, U_COLOR_A, c0, DEF_MESH_A);
                rgbaOr(uniforms, U_COLOR_B, c1, DEF_MESH_B);
                rgbaOr(uniforms, U_COLOR_C, c2, DEF_MESH_C);
                rgbaOr(uniforms, U_COLOR_D, c3, DEF_MESH_D);
                final float speed = floatOr(uniforms, U_SPEED, 1.0f);
                return evalMesh(su, sv, time * speed, c0, c1, c2, c3);
            }
            case ShaderPreset.AURORA_GLOW: {
                rgbaOr(uniforms, U_PRIMARY, c0, DEF_AURORA_PRIMARY);
                rgbaOr(uniforms, U_SECONDARY, c1, DEF_AURORA_SECONDARY);
                rgbaOr(uniforms, U_BACKGROUND, c2, DEF_AURORA_BG);
                final float intensity = clamp(floatOr(uniforms, U_INTENSITY, 0.85f), 0.0f, 2.0f);
                final float speed = floatOr(uniforms, U_SPEED, 1.0f);
                return evalAurora(su, sv, time * speed, c0, c1, c2, intensity);
            }
            case ShaderPreset.RIPPLE_WAVE: {
                rgbaOr(uniforms, U_COLOR_A, c0, DEF_RIPPLE_A);
                rgbaOr(uniforms, U_COLOR_B, c1, DEF_RIPPLE_B);
                vec2Or(uniforms, U_CENTER, v2, 0.5f, 0.5f);
                final float freq = floatOr(uniforms, U_FREQUENCY, 18.0f);
                final float amp = floatOr(uniforms, U_AMPLITUDE, 0.65f);
                final float speed = floatOr(uniforms, U_SPEED, 2.5f);
                return evalRipple(su, sv, time, c0, c1, v2[0], v2[1], freq, amp, speed);
            }
            case ShaderPreset.NOISE_GRAIN: {
                rgbaOr(uniforms, U_TINT, c0, DEF_NOISE_TINT);
                rgbaOr(uniforms, U_BACKGROUND, c1, DEF_NOISE_BG);
                final float amount = clamp01(floatOr(uniforms, U_AMOUNT, 0.28f));
                final float scale = Math.max(floatOr(uniforms, U_SCALE, 64.0f), 1.0f);
                return evalNoise(su, sv, time, c0, c1, amount, scale);
            }
            case ShaderPreset.CHROMATIC_GLASS: {
                rgbaOr(uniforms, U_TINT, c0, DEF_GLASS_TINT);
                final float dispersion = floatOr(uniforms, U_DISPERSION, 0.25f);
                final float intensity = clamp01(floatOr(uniforms, U_INTENSITY, 0.75f));
                final float speed = floatOr(uniforms, U_SPEED, 1.0f);
                return evalGlass(su, sv, time * speed, c0, dispersion, intensity);
            }
            default:
                return CUSTOM_FALLBACK_ARGB;
        }
    }

    /** Renders {@code preset} into tightly packed Android ARGB8888 pixels ({@code width * height}). */
    public static boolean renderArgbPixels(
            int preset,
            int width,
            int height,
            float timeS,
            ShaderUniforms.View uniforms,
            int[] outArgb) {
        if (width <= 0 || height <= 0 || outArgb == null || outArgb.length < (long) width * height) {
            return false;
        }
        final float time = ShaderUniforms.sanitizeF32(timeS);
        final float invW = 1.0f / width;
        final float invH = 1.0f / height;
        final float[] c0 = new float[4];
        final float[] c1 = new float[4];
        final float[] c2 = new float[4];
        final float[] c3 = new float[4];
        final float[] v2 = new float[2];
        int idx = 0;

        switch (preset) {
            case ShaderPreset.MESH_GRADIENT: {
                rgbaOr(uniforms, U_COLOR_A, c0, DEF_MESH_A);
                rgbaOr(uniforms, U_COLOR_B, c1, DEF_MESH_B);
                rgbaOr(uniforms, U_COLOR_C, c2, DEF_MESH_C);
                rgbaOr(uniforms, U_COLOR_D, c3, DEF_MESH_D);
                final float t = time * floatOr(uniforms, U_SPEED, 1.0f);
                for (int y = 0; y < height; y++) {
                    final float v = (y + 0.5f) * invH;
                    for (int x = 0; x < width; x++) {
                        outArgb[idx++] = evalMesh((x + 0.5f) * invW, v, t, c0, c1, c2, c3);
                    }
                }
                return true;
            }
            case ShaderPreset.AURORA_GLOW: {
                rgbaOr(uniforms, U_PRIMARY, c0, DEF_AURORA_PRIMARY);
                rgbaOr(uniforms, U_SECONDARY, c1, DEF_AURORA_SECONDARY);
                rgbaOr(uniforms, U_BACKGROUND, c2, DEF_AURORA_BG);
                final float intensity = clamp(floatOr(uniforms, U_INTENSITY, 0.85f), 0.0f, 2.0f);
                final float t = time * floatOr(uniforms, U_SPEED, 1.0f);
                for (int y = 0; y < height; y++) {
                    final float v = (y + 0.5f) * invH;
                    for (int x = 0; x < width; x++) {
                        outArgb[idx++] = evalAurora((x + 0.5f) * invW, v, t, c0, c1, c2, intensity);
                    }
                }
                return true;
            }
            case ShaderPreset.RIPPLE_WAVE: {
                rgbaOr(uniforms, U_COLOR_A, c0, DEF_RIPPLE_A);
                rgbaOr(uniforms, U_COLOR_B, c1, DEF_RIPPLE_B);
                vec2Or(uniforms, U_CENTER, v2, 0.5f, 0.5f);
                final float freq = floatOr(uniforms, U_FREQUENCY, 18.0f);
                final float amp = floatOr(uniforms, U_AMPLITUDE, 0.65f);
                final float speed = floatOr(uniforms, U_SPEED, 2.5f);
                for (int y = 0; y < height; y++) {
                    final float v = (y + 0.5f) * invH;
                    for (int x = 0; x < width; x++) {
                        outArgb[idx++] = evalRipple((x + 0.5f) * invW, v, time, c0, c1, v2[0], v2[1], freq, amp, speed);
                    }
                }
                return true;
            }
            case ShaderPreset.NOISE_GRAIN: {
                rgbaOr(uniforms, U_TINT, c0, DEF_NOISE_TINT);
                rgbaOr(uniforms, U_BACKGROUND, c1, DEF_NOISE_BG);
                final float amount = clamp01(floatOr(uniforms, U_AMOUNT, 0.28f));
                final float scale = Math.max(floatOr(uniforms, U_SCALE, 64.0f), 1.0f);
                for (int y = 0; y < height; y++) {
                    final float v = (y + 0.5f) * invH;
                    for (int x = 0; x < width; x++) {
                        outArgb[idx++] = evalNoise((x + 0.5f) * invW, v, time, c0, c1, amount, scale);
                    }
                }
                return true;
            }
            case ShaderPreset.CHROMATIC_GLASS: {
                rgbaOr(uniforms, U_TINT, c0, DEF_GLASS_TINT);
                final float dispersion = floatOr(uniforms, U_DISPERSION, 0.25f);
                final float intensity = clamp01(floatOr(uniforms, U_INTENSITY, 0.75f));
                final float t = time * floatOr(uniforms, U_SPEED, 1.0f);
                for (int y = 0; y < height; y++) {
                    final float v = (y + 0.5f) * invH;
                    for (int x = 0; x < width; x++) {
                        outArgb[idx++] = evalGlass((x + 0.5f) * invW, v, t, c0, dispersion, intensity);
                    }
                }
                return true;
            }
            default: {
                final int total = width * height;
                for (int i = 0; i < total; i++) outArgb[i] = CUSTOM_FALLBACK_ARGB;
                return true;
            }
        }
    }

    private static int evalMesh(
            float u, float v, float t, float[] ca, float[] cb, float[] cc, float[] cd) {
        final float wx = clamp01(u + 0.12f * (float) Math.sin(v * PI + t));
        final float wy = clamp01(v + 0.12f * (float) Math.cos(u * PI - t * 0.8f));
        final float sx = wx * wx * (3.0f - 2.0f * wx);
        final float sy = wy * wy * (3.0f - 2.0f * wy);
        final float tr = ca[0] + (cb[0] - ca[0]) * sx;
        final float tg = ca[1] + (cb[1] - ca[1]) * sx;
        final float tb = ca[2] + (cb[2] - ca[2]) * sx;
        final float br = cc[0] + (cd[0] - cc[0]) * sx;
        final float bg = cc[1] + (cd[1] - cc[1]) * sx;
        final float bb = cc[2] + (cd[2] - cc[2]) * sx;
        return packArgb(tr + (br - tr) * sy, tg + (bg - tg) * sy, tb + (bb - tb) * sy);
    }

    private static int evalAurora(
            float u, float v, float t, float[] primary, float[] secondary, float[] bg, float intensity) {
        final float wave1 =
                0.35f + 0.16f * (float) Math.sin(u * 4.2f + t * 0.9f) + 0.08f * (float) Math.cos(u * 7.5f - t * 0.6f);
        final float wave2 =
                0.62f + 0.14f * (float) Math.cos(u * 3.4f - t * 0.7f) + 0.07f * (float) Math.sin(u * 6.3f + t * 1.1f);
        final float d1 = v - wave1;
        final float d2 = v - wave2;
        final float band1 = (float) Math.exp(-18.0f * d1 * d1);
        final float band2 = (float) Math.exp(-14.0f * d2 * d2);
        return packArgb(
                bg[0] + (primary[0] * band1 + secondary[0] * band2) * intensity,
                bg[1] + (primary[1] * band1 + secondary[1] * band2) * intensity,
                bg[2] + (primary[2] * band1 + secondary[2] * band2) * intensity);
    }

    private static int evalRipple(
            float u, float v, float time, float[] ca, float[] cb,
            float cx, float cy, float freq, float amp, float speed) {
        final float dx = u - cx;
        final float dy = v - cy;
        final float dist = (float) Math.sqrt(dx * dx + dy * dy);
        final float wave = 0.5f + 0.5f * (float) Math.sin(dist * freq - time * speed);
        final float atten = (float) Math.exp(-dist * 2.5f);
        final float k = clamp01(wave * atten * amp + (1.0f - atten) * 0.25f);
        return packArgb(
                ca[0] + (cb[0] - ca[0]) * k,
                ca[1] + (cb[1] - ca[1]) * k,
                ca[2] + (cb[2] - ca[2]) * k);
    }

    private static int evalNoise(
            float u, float v, float time, float[] tint, float[] bg, float amount, float scale) {
        final float gx = (float) Math.floor(u * scale);
        final float gy = (float) Math.floor(v * scale);
        final float grain = 0.5f
                + 0.5f * (float) Math.sin(gx * 12.9898f + gy * 78.233f + time * 1.7f)
                        * (float) Math.cos(gx * 37.719f - gy * 19.137f);
        final float k = clamp01(grain * amount);
        return packArgb(
                bg[0] + (tint[0] - bg[0]) * k,
                bg[1] + (tint[1] - bg[1]) * k,
                bg[2] + (tint[2] - bg[2]) * k);
    }

    private static int evalGlass(
            float u, float v, float t, float[] tint, float dispersion, float intensity) {
        final float phase = (u * 0.7f + v * 0.5f) * TAU + t;
        final float disp = dispersion * PI;
        final float ir = 0.5f + 0.5f * (float) Math.sin(phase);
        final float ig = 0.5f + 0.5f * (float) Math.sin(phase + disp);
        final float ib = 0.5f + 0.5f * (float) Math.sin(phase + disp * 2.0f);
        final float edge = 1.0f - 4.0f * Math.min(Math.min(u, 1.0f - u), Math.min(v, 1.0f - v));
        final float sheen = clamp01(edge) * 0.35f + 0.65f * (0.5f + 0.5f * (float) Math.cos((u - v) * 4.5f - t * 0.6f));
        final float mixK = intensity * 0.55f;
        final float add = sheen * intensity * 0.22f;
        return packArgb(
                tint[0] + (ir - tint[0]) * mixK + add,
                tint[1] + (ig - tint[1]) * mixK + add,
                tint[2] + (ib - tint[2]) * mixK + add);
    }

    static void rgbaOr(ShaderUniforms.View u, long hash, float[] out, int defRgba) {
        if (u != null) {
            u.rgbaByHashOr(hash, out, defRgba);
        } else {
            ShaderUniforms.unpackRgbaF32(defRgba, out);
        }
    }

    static float floatOr(ShaderUniforms.View u, long hash, float def) {
        return u != null ? u.floatByHashOr(hash, def) : def;
    }

    static void vec2Or(ShaderUniforms.View u, long hash, float[] out, float dx, float dy) {
        if (u != null) {
            u.vec2ByHashOr(hash, out, dx, dy);
        } else {
            out[0] = dx;
            out[1] = dy;
        }
    }

    private static float clamp01(float v) {
        return v < 0.0f ? 0.0f : (v > 1.0f ? 1.0f : v);
    }

    private static float clamp(float v, float lo, float hi) {
        return v < lo ? lo : (v > hi ? hi : v);
    }

    private static int toU8(float v) {
        final float clamped = Float.isFinite(v) ? clamp01(v) : 0.0f;
        return (int) (clamped * 255.0f + 0.5f);
    }

    private static int packArgb(float r, float g, float b) {
        return (0xFF << 24) | (toU8(r) << 16) | (toU8(g) << 8) | toU8(b);
    }

    private static final String AGSL_MESH_GRADIENT =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float4 uColorA;\n"
            + "uniform float4 uColorB;\n"
            + "uniform float4 uColorC;\n"
            + "uniform float4 uColorD;\n"
            + "uniform float uSpeed;\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 res = max(iResolution, float2(1.0));\n"
            + "    float2 uv = fragCoord / res;\n"
            + "    float t = iTime * uSpeed;\n"
            + "    float wx = clamp(uv.x + 0.12 * sin(uv.y * 3.1415926 + t), 0.0, 1.0);\n"
            + "    float wy = clamp(uv.y + 0.12 * cos(uv.x * 3.1415926 - t * 0.8), 0.0, 1.0);\n"
            + "    float sx = wx * wx * (3.0 - 2.0 * wx);\n"
            + "    float sy = wy * wy * (3.0 - 2.0 * wy);\n"
            + "    float3 top = mix(uColorA.rgb, uColorB.rgb, sx);\n"
            + "    float3 bot = mix(uColorC.rgb, uColorD.rgb, sx);\n"
            + "    float3 rgb = clamp(mix(top, bot, sy), 0.0, 1.0);\n"
            + "    return half4(half3(rgb), 1.0);\n"
            + "}\n";

    private static final String AGSL_AURORA_GLOW =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float4 uPrimary;\n"
            + "uniform float4 uSecondary;\n"
            + "uniform float4 uBackground;\n"
            + "uniform float uIntensity;\n"
            + "uniform float uSpeed;\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 res = max(iResolution, float2(1.0));\n"
            + "    float2 uv = fragCoord / res;\n"
            + "    float t = iTime * uSpeed;\n"
            + "    float wave1 = 0.35 + 0.16 * sin(uv.x * 4.2 + t * 0.9) + 0.08 * cos(uv.x * 7.5 - t * 0.6);\n"
            + "    float wave2 = 0.62 + 0.14 * cos(uv.x * 3.4 - t * 0.7) + 0.07 * sin(uv.x * 6.3 + t * 1.1);\n"
            + "    float d1 = uv.y - wave1;\n"
            + "    float d2 = uv.y - wave2;\n"
            + "    float band1 = exp(-18.0 * d1 * d1);\n"
            + "    float band2 = exp(-14.0 * d2 * d2);\n"
            + "    float inten = clamp(uIntensity, 0.0, 2.0);\n"
            + "    float3 rgb = clamp(uBackground.rgb + (uPrimary.rgb * band1 + uSecondary.rgb * band2) * inten, 0.0, 1.0);\n"
            + "    return half4(half3(rgb), 1.0);\n"
            + "}\n";

    private static final String AGSL_RIPPLE_WAVE =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float4 uColorA;\n"
            + "uniform float4 uColorB;\n"
            + "uniform float2 uCenter;\n"
            + "uniform float uFrequency;\n"
            + "uniform float uAmplitude;\n"
            + "uniform float uSpeed;\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 res = max(iResolution, float2(1.0));\n"
            + "    float2 uv = fragCoord / res;\n"
            + "    float2 delta = uv - uCenter;\n"
            + "    float dist = sqrt(delta.x * delta.x + delta.y * delta.y);\n"
            + "    float wave = 0.5 + 0.5 * sin(dist * uFrequency - iTime * uSpeed);\n"
            + "    float atten = exp(-dist * 2.5);\n"
            + "    float k = clamp(wave * atten * uAmplitude + (1.0 - atten) * 0.25, 0.0, 1.0);\n"
            + "    float3 rgb = clamp(mix(uColorA.rgb, uColorB.rgb, k), 0.0, 1.0);\n"
            + "    return half4(half3(rgb), 1.0);\n"
            + "}\n";

    private static final String AGSL_NOISE_GRAIN =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float4 uTint;\n"
            + "uniform float4 uBackground;\n"
            + "uniform float uAmount;\n"
            + "uniform float uScale;\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 res = max(iResolution, float2(1.0));\n"
            + "    float2 uv = fragCoord / res;\n"
            + "    float sc = max(uScale, 1.0);\n"
            + "    float gx = floor(uv.x * sc);\n"
            + "    float gy = floor(uv.y * sc);\n"
            + "    float grain = 0.5 + 0.5 * sin(gx * 12.9898 + gy * 78.233 + iTime * 1.7) * cos(gx * 37.719 - gy * 19.137);\n"
            + "    float k = clamp(grain * clamp(uAmount, 0.0, 1.0), 0.0, 1.0);\n"
            + "    float3 rgb = clamp(mix(uBackground.rgb, uTint.rgb, k), 0.0, 1.0);\n"
            + "    return half4(half3(rgb), 1.0);\n"
            + "}\n";

    private static final String AGSL_CHROMATIC_GLASS =
            "uniform float2 iResolution;\n"
            + "uniform float iTime;\n"
            + "uniform float4 uTint;\n"
            + "uniform float uDispersion;\n"
            + "uniform float uIntensity;\n"
            + "uniform float uSpeed;\n"
            + "half4 main(float2 fragCoord) {\n"
            + "    float2 res = max(iResolution, float2(1.0));\n"
            + "    float2 uv = fragCoord / res;\n"
            + "    float t = iTime * uSpeed;\n"
            + "    float phase = (uv.x * 0.7 + uv.y * 0.5) * 6.2831853 + t;\n"
            + "    float disp = uDispersion * 3.1415926;\n"
            + "    float3 irid = float3(\n"
            + "        0.5 + 0.5 * sin(phase),\n"
            + "        0.5 + 0.5 * sin(phase + disp),\n"
            + "        0.5 + 0.5 * sin(phase + disp * 2.0)\n"
            + "    );\n"
            + "    float edge = 1.0 - 4.0 * min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));\n"
            + "    float sheen = clamp(edge, 0.0, 1.0) * 0.35 + 0.65 * (0.5 + 0.5 * cos((uv.x - uv.y) * 4.5 - t * 0.6));\n"
            + "    float k = clamp(uIntensity, 0.0, 1.0);\n"
            + "    float3 rgb = clamp(mix(uTint.rgb, irid, k * 0.55) + float3(sheen * k * 0.22), 0.0, 1.0);\n"
            + "    return half4(half3(rgb), 1.0);\n"
            + "}\n";
}
