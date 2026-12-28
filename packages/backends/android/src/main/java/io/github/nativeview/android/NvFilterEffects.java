package io.github.nativeview.android;

import android.graphics.BlendMode;
import android.graphics.ColorMatrix;
import android.graphics.ColorMatrixColorFilter;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffColorFilter;
import android.graphics.RenderEffect;
import android.graphics.Shader;

import java.util.LinkedHashMap;
import java.util.Map;

import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvFilterListView;
import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * Android graphics for lowered filter stages ({@link NvFilterListView}), shared by Android Views and
 * Jetpack Compose: a stage-hash-cached {@link RenderEffect} chain (API 31+) and the composed color
 * matrix used below API 31.
 */
public final class NvFilterEffects {
    private NvFilterEffects() {}

    private static final int MAX_RENDER_EFFECT_CACHE = 128;

    private static final Map<Long, RenderEffect> RENDER_EFFECT_CACHE =
            new LinkedHashMap<Long, RenderEffect>(32, 0.75f, true) {
                @Override
                protected boolean removeEldestEntry(Map.Entry<Long, RenderEffect> eldest) {
                    return size() > MAX_RENDER_EFFECT_CACHE;
                }
            };

    private static int canonFloatBits(float v) {
        if (Float.isNaN(v)) return 0x7FC00000;
        return v == 0f ? 0 : Float.floatToRawIntBits(v);
    }

    private static long mix64(long h, long k) {
        h ^= k;
        h *= 0x9E3779B97F4A7C15L;
        h ^= h >>> 30;
        return h;
    }

    /** Deterministic 64-bit hash over {@code stages}, {@code density}, and {@code tile}. */
    static long stageCacheKey(NvFilterListView stages, float density, Shader.TileMode tile) {
        long h = 0x46494C5453544731L;
        h = mix64(h, stages.stageCount);
        h = mix64(h, canonFloatBits(density));
        h = mix64(h, tile == null ? 0 : tile.ordinal() + 1);
        for (int i = 0; i < stages.stageCount; i++) {
            final int kind = stages.stageKind(i);
            h = mix64(h, kind);
            switch (kind) {
                case NvRuntimeAbi.FILTER_STAGE_BLUR:
                    h = mix64(h, canonFloatBits(stages.stageF(i, 0)));
                    break;
                case NvRuntimeAbi.FILTER_STAGE_MATRIX:
                    for (int k = 0; k < 20; k++) {
                        h = mix64(h, canonFloatBits(stages.stageF(i, k)));
                    }
                    break;
                case NvRuntimeAbi.FILTER_STAGE_DROP_SHADOW:
                    for (int k = 0; k < 4; k++) {
                        h = mix64(h, canonFloatBits(stages.stageF(i, k)));
                    }
                    h = mix64(h, stages.stageColor(i) & 0xFFFFFFFFL);
                    break;
                case NvRuntimeAbi.FILTER_STAGE_MORPHOLOGY:
                    for (int k = 0; k < 3; k++) {
                        h = mix64(h, canonFloatBits(stages.stageF(i, k)));
                    }
                    break;
                case NvRuntimeAbi.FILTER_STAGE_DIRECTIONAL_BLUR:
                    h = mix64(h, canonFloatBits(stages.stageF(i, 0)));
                    h = mix64(h, canonFloatBits(stages.stageF(i, 1)));
                    break;
                default:
                    break;
            }
        }
        return h;
    }

    /** Clears the process-wide {@link RenderEffect} cache (e.g. under memory pressure or in tests). */
    public static void clearCache() {
        synchronized (RENDER_EFFECT_CACHE) {
            RENDER_EFFECT_CACHE.clear();
        }
    }

    /** Current number of cached {@link RenderEffect} chains (telemetry and unit tests). */
    public static int cacheSize() {
        synchronized (RENDER_EFFECT_CACHE) {
            return RENDER_EFFECT_CACHE.size();
        }
    }

    /** Maximum number of cached {@link RenderEffect} chains kept before LRU eviction. */
    static int maxCacheSize() {
        return MAX_RENDER_EFFECT_CACHE;
    }

    /** Android blur radius of a deviation: the inverse of Skia's {@code sigma = 0.57735 r + 0.5}. */
    static float blurRadius(float sigma) {
        return sigma <= 0.5f ? 0f : (sigma - 0.5f) / 0.57735f;
    }

    /** The 4x5 matrix of matrix stage {@code i} for {@link ColorMatrix}, whose bias is in 0..255. */
    static float[] colorMatrix(NvFilterListView stages, int i) {
        final float[] m = new float[20];
        for (int k = 0; k < 20; k++) m[k] = stages.stageF(i, k) * (k % 5 == 4 ? 255f : 1f);
        return m;
    }

    /**
     * The {@link RenderEffect} of {@code stages} at {@code density} px per dp: blurs with
     * transparent edges, {@link ColorMatrixColorFilter}s, and drop shadows as an offset, blurred,
     * tinted copy of the input blended under it. {@code null} for a chain with no effect.
     */
    @android.annotation.TargetApi(31)
    public static RenderEffect renderEffect(NvFilterListView stages, float density) {
        return renderEffect(stages, density, Shader.TileMode.DECAL);
    }

    /**
     * {@link #renderEffect(NvFilterListView, float)} with blurs sampling outside the input through
     * {@code tile}: {@link Shader.TileMode#DECAL} (transparent) for content, {@link
     * Shader.TileMode#CLAMP} for a backdrop, whose edges continue the pixels behind them.
     * Results are cached by stage hash, density, and tile mode so steady frames never rebuild
     * {@link RenderEffect} chains. Blur, color-matrix, and zero-spread drop-shadow stages run on
     * API 31+; AGSL {@link android.graphics.RuntimeShader} stages (morphology, directional blur,
     * and non-zero drop-shadow spread) require API 33+ and are skipped gracefully on API 31–32.
     */
    @android.annotation.TargetApi(31)
    public static RenderEffect renderEffect(NvFilterListView stages, float density, Shader.TileMode tile) {
        if (stages == null || stages.stageCount == 0) return null;
        final long key = stageCacheKey(stages, density, tile);
        synchronized (RENDER_EFFECT_CACHE) {
            final RenderEffect cached = RENDER_EFFECT_CACHE.get(key);
            if (cached != null) return cached;
        }
        RenderEffect chain = buildRenderEffect(stages, density, tile);
        if (chain != null) {
            synchronized (RENDER_EFFECT_CACHE) {
                RENDER_EFFECT_CACHE.put(key, chain);
            }
        }
        return chain;
    }

    @android.annotation.TargetApi(31)
    private static RenderEffect buildRenderEffect(NvFilterListView stages, float density, Shader.TileMode tile) {
        RenderEffect chain = null;
        for (int i = 0; i < stages.stageCount; i++) {
            switch (stages.stageKind(i)) {
                case NvRuntimeAbi.FILTER_STAGE_BLUR: {
                    final float r = blurRadius(stages.stageF(i, 0) * density);
                    if (r <= 0f) break;
                    chain = chain == null
                            ? RenderEffect.createBlurEffect(r, r, tile)
                            : RenderEffect.createBlurEffect(r, r, chain, tile);
                    break;
                }
                case NvRuntimeAbi.FILTER_STAGE_MATRIX: {
                    final ColorMatrixColorFilter cf = new ColorMatrixColorFilter(colorMatrix(stages, i));
                    chain = chain == null ? RenderEffect.createColorFilterEffect(cf) : RenderEffect.createColorFilterEffect(cf, chain);
                    break;
                }
                case NvRuntimeAbi.FILTER_STAGE_MORPHOLOGY: {
                    if (android.os.Build.VERSION.SDK_INT < 33) break;  // no shader effects before API 33
                    chain = morphology(chain, stages.stageF(i, 0) != 0f, stages.stageF(i, 1) * density, stages.stageF(i, 2) * density);
                    break;
                }
                case NvRuntimeAbi.FILTER_STAGE_DIRECTIONAL_BLUR: {
                    if (android.os.Build.VERSION.SDK_INT < 33) break;
                    chain = directionalBlur(chain, stages.stageF(i, 0) * density, stages.stageF(i, 1));
                    break;
                }
                case NvRuntimeAbi.FILTER_STAGE_DROP_SHADOW: {
                    final RenderEffect input = chain != null ? chain : RenderEffect.createOffsetEffect(0f, 0f);
                    final int argb = Rgba.toArgb(stages.stageColor(i));
                    final float spread = stages.stageF(i, 3) * density;
                    final RenderEffect silhouette = spread != 0f && android.os.Build.VERSION.SDK_INT >= 33
                            ? morphology(input, spread < 0f, Math.abs(spread), Math.abs(spread)) : input;
                    RenderEffect shadow = RenderEffect.createColorFilterEffect(
                            new PorterDuffColorFilter(argb, PorterDuff.Mode.SRC_IN), silhouette);
                    final float r = blurRadius(stages.stageF(i, 2) * density);
                    if (r > 0f) shadow = RenderEffect.createBlurEffect(r, r, shadow, Shader.TileMode.DECAL);
                    shadow = RenderEffect.createOffsetEffect(stages.stageF(i, 0) * density, stages.stageF(i, 1) * density, shadow);
                    chain = RenderEffect.createBlendModeEffect(shadow, input, BlendMode.SRC_OVER);
                    break;
                }
            }
        }
        return chain;
    }

    /**
     * Rectangular dilate (or erode) of the input by {@code rx} by {@code ry} px (AGSL, API 33+):
     * a max (min) along x, then along y, which equals the rectangle's max (min) at a fraction of
     * the taps; one 2-D loop over the rectangle is rejected by the shader compiler as too large.
     */
    @android.annotation.TargetApi(33)
    static RenderEffect morphology(RenderEffect input, boolean erode, float rx, float ry) {
        RenderEffect out = input;
        if (rx > 0f) out = morphologyPass(out, erode, 1f, 0f, rx);
        if (ry > 0f) out = morphologyPass(out, erode, 0f, 1f, ry);
        return out;
    }

    @android.annotation.TargetApi(33)
    private static RenderEffect morphologyPass(RenderEffect input, boolean erode, float dx, float dy, float radius) {
        final android.graphics.RuntimeShader shader = new android.graphics.RuntimeShader(MORPHOLOGY_AGSL);
        shader.setFloatUniform("dir", dx, dy);
        shader.setFloatUniform("radius", Math.min(radius, MAX_RADIUS));
        shader.setIntUniform("erode", erode ? 1 : 0);
        return shaderEffect(shader, input);
    }

    @android.annotation.TargetApi(33)
    private static RenderEffect shaderEffect(android.graphics.RuntimeShader shader, RenderEffect input) {
        final RenderEffect effect = RenderEffect.createRuntimeShaderEffect(shader, "content");
        return input == null ? effect : RenderEffect.createChainEffect(effect, input);
    }

    /** A Gaussian of deviation {@code sigma} px along {@code angleDeg} (AGSL, API 33+). */
    @android.annotation.TargetApi(33)
    static RenderEffect directionalBlur(RenderEffect input, float sigma, float angleDeg) {
        final android.graphics.RuntimeShader shader = new android.graphics.RuntimeShader(DIRECTIONAL_AGSL);
        final double a = Math.toRadians(angleDeg);
        shader.setFloatUniform("dir", (float) Math.cos(a), (float) Math.sin(a));
        final float s = Math.min(sigma, MAX_SIGMA);
        shader.setFloatUniform("sigma", s);
        // 65 taps cover +-3 sigma; past 32 px they spread out (bilinear samples in between).
        shader.setFloatUniform("stride", Math.max(1f, 3f * s / 32f));
        return shaderEffect(shader, input);
    }

    /** Largest morphology radius in px (bounds the shader loop). */
    private static final float MAX_RADIUS = 32f;
    /** Largest directional deviation in px. */
    private static final float MAX_SIGMA = 64f;

    private static final String MORPHOLOGY_AGSL = ""
            + "uniform shader content; uniform float2 dir; uniform float radius; uniform int erode;\n"
            + "half4 main(float2 p) {\n"
            + "  half4 acc = erode == 1 ? half4(1) : half4(0);\n"
            + "  for (int t = -32; t <= 32; t++) { if (abs(float(t)) > radius) continue;\n"
            + "    half4 c = content.eval(p + dir * float(t));\n"
            + "    acc = erode == 1 ? min(acc, c) : max(acc, c); }\n"
            + "  return acc; }\n";

    private static final String DIRECTIONAL_AGSL = ""
            + "uniform shader content; uniform float2 dir; uniform float sigma; uniform float stride;\n"
            + "half4 main(float2 p) {\n"
            + "  half4 acc = half4(0); float sum = 0;\n"
            + "  for (int t = -32; t <= 32; t++) { float x = float(t) * stride; if (abs(x) > 3.0 * sigma) continue;\n"
            + "    float w = exp(-x * x / (2.0 * sigma * sigma));\n"
            + "    acc += content.eval(p + dir * x) * w; sum += w; }\n"
            + "  return acc / sum; }\n";

    /** The product of the matrix stages (applied in order), or {@code null} without any. */
    public static float[] composedMatrix(NvFilterListView stages) {
        ColorMatrix acc = null;
        for (int i = 0; i < stages.stageCount; i++) {
            if (stages.stageKind(i) != NvRuntimeAbi.FILTER_STAGE_MATRIX) continue;
            final ColorMatrix m = new ColorMatrix(colorMatrix(stages, i));
            if (acc == null) acc = m;
            else acc.postConcat(m);
        }
        return acc == null ? null : acc.getArray();
    }
}
