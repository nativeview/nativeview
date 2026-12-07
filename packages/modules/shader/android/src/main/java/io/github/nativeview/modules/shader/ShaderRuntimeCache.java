package io.github.nativeview.modules.shader;

import android.graphics.Bitmap;
import android.graphics.RuntimeShader;
import android.graphics.Shader;
import android.os.Build;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.modules.shader.generated.NvShaderPolicy;
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;
import java.util.HashMap;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;

/**
 * Thread-safe bounded LRU cache shared by Android Views and Jetpack Compose for:
 * <ol>
 *   <li>Compiled Android 13+ (API >= 33) {@code RuntimeShader} instances (with negative caching
 *       only for AGSL compile failures and per-instance custom uniform tracking to prevent stale
 *       uniform leakage across nodes sharing a cached custom shader).</li>
 *   <li>Deterministic CPU-evaluated fallback {@link Bitmap}s for API < 33 or environments where
 *       hardware {@code RuntimeShader} is unavailable.</li>
 * </ol>
 */
public final class ShaderRuntimeCache {
    public static final int DEFAULT_MAX_SHADERS = 64;
    public static final int DEFAULT_MAX_BITMAPS = 48;
    public static final int DEFAULT_MAX_RASTER_DIM = NvShaderPolicy.MAX_SHADER_RASTER_DIM;
    public static final double DEFAULT_TIME_QUANTIZE_HZ = 60.0;
    private static final double MAX_QUANTIZE_BUCKET = 1e15;

    /** Package-private sink abstracting {@code RuntimeShader} uniform writes for JVM unit tests. */
    interface UniformSink {
        void setFloat1(String name, float v0);
        void setFloat2(String name, float v0, float v1);
        void setFloat3(String name, float v0, float v1, float v2);
        void setFloat4(String name, float v0, float v1, float v2, float v3);
        void setInt1(String name, int v0);
    }

    /** Package-private compiler/binder hook allowing deterministic JVM tests of custom uniform isolation. */
    interface RuntimeShaderFactory {
        Object tryCompile(String agsl);
        UniformSink sinkFor(Object compiled);
        Shader asShader(Object compiled);
    }

    private static final class CachedShader {
        final Object compiled;
        final Map<String, Integer> boundCustomUniforms = new HashMap<>();

        CachedShader(Object compiled) {
            this.compiled = compiled;
        }
    }

    private static final class ProgramKey {
        final long sourceHash;
        final int preset;
        final String source;

        ProgramKey(long sourceHash, int preset, String source) {
            this.sourceHash = sourceHash;
            this.preset = preset;
            this.source = source;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ProgramKey)) return false;
            final ProgramKey k = (ProgramKey) o;
            return sourceHash == k.sourceHash && preset == k.preset && Objects.equals(source, k.source);
        }

        @Override
        public int hashCode() {
            int h = Long.hashCode(sourceHash);
            h = 31 * h + preset;
            return h;
        }
    }

    private static final class BitmapKey {
        final int preset;
        final long uniformHash;
        final long quantizedTime;
        final int width;
        final int height;

        BitmapKey(int preset, long uniformHash, long quantizedTime, int width, int height) {
            this.preset = preset;
            this.uniformHash = uniformHash;
            this.quantizedTime = quantizedTime;
            this.width = width;
            this.height = height;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof BitmapKey)) return false;
            final BitmapKey k = (BitmapKey) o;
            return preset == k.preset
                    && uniformHash == k.uniformHash
                    && quantizedTime == k.quantizedTime
                    && width == k.width
                    && height == k.height;
        }

        @Override
        public int hashCode() {
            int h = preset;
            h = 31 * h + Long.hashCode(uniformHash);
            h = 31 * h + Long.hashCode(quantizedTime);
            h = 31 * h + width;
            h = 31 * h + height;
            return h;
        }
    }

    private static final Object FAILED_SENTINEL = new Object();

    private final int maxShaders;
    private final int maxBitmaps;
    private final int maxRasterDim;
    private final double timeQuantizeHz;
    private final boolean runtimeShaderEnabled;
    private final RuntimeShaderFactory factory;

    private final LinkedHashMap<ProgramKey, Object> shaders;
    private final LinkedHashMap<BitmapKey, Bitmap> bitmaps;
    private final float[] scratchColor = new float[4];
    private final float[] scratchVec2 = new float[2];
    private final Map<String, Integer> scratchCurrentCustom = new HashMap<>();
    private int compileAttempts;
    private int bitmapRenders;

    public ShaderRuntimeCache() {
        this(DEFAULT_MAX_SHADERS, DEFAULT_MAX_BITMAPS, DEFAULT_MAX_RASTER_DIM, (float) DEFAULT_TIME_QUANTIZE_HZ, true);
    }

    public ShaderRuntimeCache(
            int maxShaders,
            int maxBitmaps,
            int maxRasterDim,
            float timeQuantizeHz,
            boolean runtimeShaderEnabled) {
        this(maxShaders, maxBitmaps, maxRasterDim, timeQuantizeHz, runtimeShaderEnabled, null);
    }

    ShaderRuntimeCache(
            int maxShaders,
            int maxBitmaps,
            int maxRasterDim,
            float timeQuantizeHz,
            boolean runtimeShaderEnabled,
            RuntimeShaderFactory factory) {
        this.maxShaders = Math.max(1, maxShaders);
        this.maxBitmaps = Math.max(1, maxBitmaps);
        this.maxRasterDim = Math.max(1, maxRasterDim);
        this.timeQuantizeHz = (Double.isFinite(timeQuantizeHz) && timeQuantizeHz > 0.0)
                ? timeQuantizeHz
                : DEFAULT_TIME_QUANTIZE_HZ;
        this.runtimeShaderEnabled = runtimeShaderEnabled;
        this.factory = factory;
        this.shaders = new LinkedHashMap<>(16, 0.75f, true);
        this.bitmaps = new LinkedHashMap<>(16, 0.75f, true);
    }

    /** Quantizes {@code timeS} into overflow-safe 64-bit buckets matching {@code ShaderPaintState}. */
    public static long quantizeTimeS(float timeS, double hz) {
        final float sanitized = ShaderUniforms.sanitizeF32(timeS);
        final double freq = (Double.isFinite(hz) && hz > 0.0) ? hz : DEFAULT_TIME_QUANTIZE_HZ;
        final double scaled = Math.max(-MAX_QUANTIZE_BUCKET, Math.min(MAX_QUANTIZE_BUCKET, (double) sanitized * freq));
        return Math.round(scaled);
    }

    /** Converts a quantized bucket back to seconds for deterministic rendering. */
    public static float dequantizeTimeS(long bucket, double hz) {
        final double freq = (Double.isFinite(hz) && hz > 0.0) ? hz : DEFAULT_TIME_QUANTIZE_HZ;
        return ShaderUniforms.sanitizeF32((float) ((double) bucket / freq));
    }

    /**
     * Computes bounded integer raster dimensions {@code (w, h)} in {@code double} preserving aspect
     * ratio before {@code int} conversion (matching {@code resolve_raster_dimensions}).
     */
    public static boolean resolveRasterDimensions(double width, double height, int maxDim, int[] outWH) {
        if (!Double.isFinite(width) || !Double.isFinite(height) || width <= 0.0 || height <= 0.0) {
            outWH[0] = 0;
            outWH[1] = 0;
            return false;
        }
        final double cap = Math.max(1, maxDim);
        double pw = Math.ceil(width);
        double ph = Math.ceil(height);
        if (!Double.isFinite(pw) || !Double.isFinite(ph)) {
            final double maxL = Math.max(width, height);
            pw = Math.floor((width / maxL) * cap);
            ph = Math.floor((height / maxL) * cap);
        } else if (pw > cap || ph > cap) {
            final double ratio = cap / Math.max(pw, ph);
            pw = Math.floor(pw * ratio);
            ph = Math.floor(ph * ratio);
        }
        outWH[0] = (int) Math.max(1.0, Math.min(cap, pw));
        outWH[1] = (int) Math.max(1.0, Math.min(cap, ph));
        return true;
    }

    public int maxRasterDim() {
        return maxRasterDim;
    }

    public synchronized int shaderCacheSize() {
        return shaders.size();
    }

    public synchronized int bitmapCacheSize() {
        return bitmaps.size();
    }

    public synchronized int compileAttempts() {
        return compileAttempts;
    }

    public synchronized int bitmapRenders() {
        return bitmapRenders;
    }

    /**
     * Resolves or compiles a {@code RuntimeShader} on API >= 33 and binds uniforms. Returns
     * {@code null} on API < 33, when RuntimeShader is unavailable, or when compilation fails
     * (negative-cached). Never poisons a validly compiled shader if binding throws.
     */
    public synchronized Shader prepareRuntimeShader(
            int preset,
            ShaderSource.View customSource,
            float width,
            float height,
            float timeS,
            float density,
            ShaderUniforms.View uniforms) {
        if (!runtimeShaderEnabled) {
            return null;
        }
        if (factory == null && Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            return null;
        }
        final String agsl = preset == ShaderPreset.CUSTOM
                ? (customSource != null ? customSource.sksl() : null)
                : ShaderPresetEvaluator.agslSource(preset);
        if (agsl == null || agsl.isEmpty()) {
            return null;
        }
        final ProgramKey key = new ProgramKey(Xxh64.constId(agsl), preset, agsl);
        Object cached = shaders.get(key);
        if (cached == FAILED_SENTINEL) {
            return null;
        }
        if (cached == null) {
            compileAttempts++;
            final Object compiled = factory != null ? factory.tryCompile(agsl) : Api33.tryCompile(agsl);
            if (compiled == null) {
                putShader(key, FAILED_SENTINEL);
                return null;
            }
            cached = new CachedShader(compiled);
            putShader(key, cached);
        }
        final CachedShader entry = (CachedShader) cached;
        // Only compile failure stores FAILED_SENTINEL; binding failure returns null without
        // poisoning the validly compiled cached shader.
        if (factory != null) {
            try {
                final UniformSink sink = factory.sinkFor(entry.compiled);
                if (sink == null || !bindToSink(sink, entry.boundCustomUniforms, preset, width, height, timeS, density, uniforms)) {
                    return null;
                }
                return factory.asShader(entry.compiled);
            } catch (Throwable t) {
                return null;
            }
        }
        return Api33.bindUniforms(
                entry, preset, width, height, timeS, density, uniforms, scratchColor, scratchVec2, scratchCurrentCustom);
    }

    /** Returns a cached CPU-evaluated {@link Bitmap} for {@code (preset, uniforms, timeS, widthPx, heightPx)}. */
    public synchronized Bitmap getOrRenderFallbackBitmap(
            int preset,
            int widthPx,
            int heightPx,
            float timeS,
            ShaderUniforms.View uniforms) {
        return getOrRenderFallbackBitmapDouble(preset, widthPx, heightPx, timeS, uniforms);
    }

    /**
     * Overflow-safe {@code double}-dimension overload used by Compose so huge finite bounds clamp
     * with aspect preservation before integer conversion.
     */
    public synchronized Bitmap getOrRenderFallbackBitmapDouble(
            int preset,
            double widthPx,
            double heightPx,
            float timeS,
            ShaderUniforms.View uniforms) {
        final int[] dims = new int[2];
        if (!resolveRasterDimensions(widthPx, heightPx, maxRasterDim, dims)) {
            return null;
        }
        final int rw = dims[0];
        final int rh = dims[1];
        final long qTime = quantizeTimeS(timeS, timeQuantizeHz);
        final float renderTime = dequantizeTimeS(qTime, timeQuantizeHz);
        final long uHash = uniforms != null ? uniforms.contentHash() : 0L;
        final BitmapKey key = new BitmapKey(preset, uHash, qTime, rw, rh);
        final Bitmap hit = bitmaps.get(key);
        if (hit != null && !hit.isRecycled()) {
            return hit;
        }
        final int[] pixels = new int[rw * rh];
        if (!ShaderPresetEvaluator.renderArgbPixels(preset, rw, rh, renderTime, uniforms, pixels)) {
            return null;
        }
        final Bitmap bmp = Bitmap.createBitmap(rw, rh, Bitmap.Config.ARGB_8888);
        bmp.setPixels(pixels, 0, rw, 0, 0, rw, rh);
        bitmapRenders++;
        putBitmap(key, bmp);
        return bmp;
    }

    /** Trims caches in response to {@code NvAbi.MEMORY_PRESSURE_*}. */
    public synchronized void onMemoryPressure(int level) {
        if (level == NvAbi.MEMORY_PRESSURE_MODERATE) {
            trimMap(shaders, maxShaders / 2);
            trimMap(bitmaps, maxBitmaps / 2);
        } else {
            clear();
        }
    }

    public synchronized void clear() {
        shaders.clear();
        bitmaps.clear();
    }

    private void putShader(ProgramKey key, Object value) {
        shaders.put(key, value);
        trimMap(shaders, maxShaders);
    }

    private void putBitmap(BitmapKey key, Bitmap value) {
        bitmaps.put(key, value);
        trimMap(bitmaps, maxBitmaps);
    }

    private static <K, V> void trimMap(LinkedHashMap<K, V> map, int targetSize) {
        final int limit = Math.max(0, targetSize);
        final Iterator<Map.Entry<K, V>> it = map.entrySet().iterator();
        while (map.size() > limit && it.hasNext()) {
            it.next();
            it.remove();
        }
    }

    private boolean bindToSink(
            UniformSink sink,
            Map<String, Integer> boundCustomUniforms,
            int preset,
            float width,
            float height,
            float timeS,
            float density,
            ShaderUniforms.View uniforms) {
        return bindUniformsInternal(
                sink, boundCustomUniforms, preset, width, height, timeS, density, uniforms,
                scratchColor, scratchVec2, scratchCurrentCustom);
    }

    static boolean bindUniformsInternal(
            UniformSink sink,
            Map<String, Integer> prevCustomUniforms,
            int preset,
            float width,
            float height,
            float timeS,
            float density,
            ShaderUniforms.View uniforms,
            float[] scratchC,
            float[] scratchV2,
            Map<String, Integer> currentCustom) {
        final float w = Math.max(1.0f, ShaderUniforms.sanitizeF32(width));
        final float h = Math.max(1.0f, ShaderUniforms.sanitizeF32(height));
        final float t = ShaderUniforms.sanitizeF32(timeS);
        if (preset == ShaderPreset.CUSTOM) {
            sink.setFloat2("iResolution", w, h);
            sink.setFloat1("iTime", t);
            sink.setFloat1("iScale", Float.isFinite(density) && density > 0f ? density : 1.0f);
            currentCustom.clear();
            if (uniforms != null) {
                uniforms.forEach((hash, name, tag, f0, f1, f2, f3, intOrRgba) -> {
                    currentCustom.put(name, tag);
                });
            }
            // Zero-reset any uniform previously bound on this cached RuntimeShader instance
            // that is omitted (or changed kind) in the current draw to prevent cross-node leakage.
            if (!prevCustomUniforms.isEmpty()) {
                for (Map.Entry<String, Integer> prev : prevCustomUniforms.entrySet()) {
                    final String prevName = prev.getKey();
                    final int prevTag = prev.getValue();
                    final Integer nextTag = currentCustom.get(prevName);
                    if (nextTag == null || !sameUniformShape(prevTag, nextTag)) {
                        zeroResetUniform(sink, prevName, prevTag);
                    }
                }
            }
            if (uniforms != null) {
                uniforms.forEach((hash, name, tag, f0, f1, f2, f3, intOrRgba) -> {
                    switch (tag) {
                        case ShaderUniforms.TAG_FLOAT:
                            sink.setFloat1(name, f0);
                            break;
                        case ShaderUniforms.TAG_VEC2:
                            sink.setFloat2(name, f0, f1);
                            break;
                        case ShaderUniforms.TAG_VEC3:
                            sink.setFloat3(name, f0, f1, f2);
                            break;
                        case ShaderUniforms.TAG_VEC4:
                            sink.setFloat4(name, f0, f1, f2, f3);
                            break;
                        case ShaderUniforms.TAG_COLOR:
                            ShaderUniforms.unpackRgbaF32(intOrRgba, scratchC);
                            sink.setFloat4(name, scratchC[0], scratchC[1], scratchC[2], scratchC[3]);
                            break;
                        case ShaderUniforms.TAG_INT:
                            sink.setInt1(name, intOrRgba);
                            break;
                        default:
                            break;
                    }
                });
            }
            prevCustomUniforms.clear();
            prevCustomUniforms.putAll(currentCustom);
            currentCustom.clear();
            return true;
        }

        sink.setFloat2("iResolution", w, h);
        sink.setFloat1("iTime", t);
        switch (preset) {
            case ShaderPreset.MESH_GRADIENT:
                bindColor(sink, "uColorA", uniforms, ShaderPresetEvaluator.U_COLOR_A, ShaderPresetEvaluator.DEF_MESH_A, scratchC);
                bindColor(sink, "uColorB", uniforms, ShaderPresetEvaluator.U_COLOR_B, ShaderPresetEvaluator.DEF_MESH_B, scratchC);
                bindColor(sink, "uColorC", uniforms, ShaderPresetEvaluator.U_COLOR_C, ShaderPresetEvaluator.DEF_MESH_C, scratchC);
                bindColor(sink, "uColorD", uniforms, ShaderPresetEvaluator.U_COLOR_D, ShaderPresetEvaluator.DEF_MESH_D, scratchC);
                sink.setFloat1("uSpeed", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SPEED, 1.0f));
                return true;
            case ShaderPreset.AURORA_GLOW:
                bindColor(sink, "uPrimary", uniforms, ShaderPresetEvaluator.U_PRIMARY, ShaderPresetEvaluator.DEF_AURORA_PRIMARY, scratchC);
                bindColor(sink, "uSecondary", uniforms, ShaderPresetEvaluator.U_SECONDARY, ShaderPresetEvaluator.DEF_AURORA_SECONDARY, scratchC);
                bindColor(sink, "uBackground", uniforms, ShaderPresetEvaluator.U_BACKGROUND, ShaderPresetEvaluator.DEF_AURORA_BG, scratchC);
                sink.setFloat1("uIntensity", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_INTENSITY, 0.85f));
                sink.setFloat1("uSpeed", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SPEED, 1.0f));
                return true;
            case ShaderPreset.RIPPLE_WAVE:
                bindColor(sink, "uColorA", uniforms, ShaderPresetEvaluator.U_COLOR_A, ShaderPresetEvaluator.DEF_RIPPLE_A, scratchC);
                bindColor(sink, "uColorB", uniforms, ShaderPresetEvaluator.U_COLOR_B, ShaderPresetEvaluator.DEF_RIPPLE_B, scratchC);
                ShaderPresetEvaluator.vec2Or(uniforms, ShaderPresetEvaluator.U_CENTER, scratchV2, 0.5f, 0.5f);
                sink.setFloat2("uCenter", scratchV2[0], scratchV2[1]);
                sink.setFloat1("uFrequency", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_FREQUENCY, 18.0f));
                sink.setFloat1("uAmplitude", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_AMPLITUDE, 0.65f));
                sink.setFloat1("uSpeed", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SPEED, 2.5f));
                return true;
            case ShaderPreset.NOISE_GRAIN:
                bindColor(sink, "uTint", uniforms, ShaderPresetEvaluator.U_TINT, ShaderPresetEvaluator.DEF_NOISE_TINT, scratchC);
                bindColor(sink, "uBackground", uniforms, ShaderPresetEvaluator.U_BACKGROUND, ShaderPresetEvaluator.DEF_NOISE_BG, scratchC);
                sink.setFloat1("uAmount", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_AMOUNT, 0.28f));
                sink.setFloat1("uScale", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SCALE, 64.0f));
                return true;
            case ShaderPreset.CHROMATIC_GLASS:
                bindColor(sink, "uTint", uniforms, ShaderPresetEvaluator.U_TINT, ShaderPresetEvaluator.DEF_GLASS_TINT, scratchC);
                sink.setFloat1("uDispersion", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_DISPERSION, 0.25f));
                sink.setFloat1("uIntensity", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_INTENSITY, 0.75f));
                sink.setFloat1("uSpeed", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SPEED, 1.0f));
                return true;
            default:
                return false;
        }
    }

    private static boolean sameUniformShape(int tagA, int tagB) {
        if (tagA == tagB) return true;
        return (tagA == ShaderUniforms.TAG_COLOR && tagB == ShaderUniforms.TAG_VEC4)
                || (tagA == ShaderUniforms.TAG_VEC4 && tagB == ShaderUniforms.TAG_COLOR);
    }

    private static void zeroResetUniform(UniformSink sink, String name, int tag) {
        switch (tag) {
            case ShaderUniforms.TAG_FLOAT:
                sink.setFloat1(name, 0f);
                break;
            case ShaderUniforms.TAG_VEC2:
                sink.setFloat2(name, 0f, 0f);
                break;
            case ShaderUniforms.TAG_VEC3:
                sink.setFloat3(name, 0f, 0f, 0f);
                break;
            case ShaderUniforms.TAG_VEC4:
            case ShaderUniforms.TAG_COLOR:
                sink.setFloat4(name, 0f, 0f, 0f, 0f);
                break;
            case ShaderUniforms.TAG_INT:
                sink.setInt1(name, 0);
                break;
            default:
                break;
        }
    }

    private static void bindColor(
            UniformSink sink, String name, ShaderUniforms.View u, long hash, int defRgba, float[] scratchC) {
        ShaderPresetEvaluator.rgbaOr(u, hash, scratchC, defRgba);
        sink.setFloat4(name, scratchC[0], scratchC[1], scratchC[2], scratchC[3]);
    }

    /** Isolated API 33+ bridge so Dalvik/ART on API 24..32 never resolves {@link RuntimeShader}. */
    @android.annotation.SuppressLint("NewApi")
    private static final class Api33 {
        static Object tryCompile(String agsl) {
            try {
                return new RuntimeShader(agsl);
            } catch (Throwable t) {
                return null;
            }
        }

        static Shader bindUniforms(
                CachedShader cached,
                int preset,
                float width,
                float height,
                float timeS,
                float density,
                ShaderUniforms.View uniforms,
                float[] scratchC,
                float[] scratchV2,
                Map<String, Integer> currentCustom) {
            try {
                final RuntimeShader rs = (RuntimeShader) cached.compiled;
                final boolean custom = preset == ShaderPreset.CUSTOM;
                final UniformSink sink = new UniformSink() {
                    @Override public void setFloat1(String name, float v0) {
                        if (custom) { try { rs.setFloatUniform(name, v0); } catch (IllegalArgumentException ignored) {} }
                        else { rs.setFloatUniform(name, v0); }
                    }
                    @Override public void setFloat2(String name, float v0, float v1) {
                        if (custom) { try { rs.setFloatUniform(name, v0, v1); } catch (IllegalArgumentException ignored) {} }
                        else { rs.setFloatUniform(name, v0, v1); }
                    }
                    @Override public void setFloat3(String name, float v0, float v1, float v2) {
                        if (custom) { try { rs.setFloatUniform(name, v0, v1, v2); } catch (IllegalArgumentException ignored) {} }
                        else { rs.setFloatUniform(name, v0, v1, v2); }
                    }
                    @Override public void setFloat4(String name, float v0, float v1, float v2, float v3) {
                        if (custom) { try { rs.setFloatUniform(name, v0, v1, v2, v3); } catch (IllegalArgumentException ignored) {} }
                        else { rs.setFloatUniform(name, v0, v1, v2, v3); }
                    }
                    @Override public void setInt1(String name, int v0) {
                        if (custom) { try { rs.setIntUniform(name, v0); } catch (IllegalArgumentException ignored) {} }
                        else { rs.setIntUniform(name, v0); }
                    }
                };
                final boolean ok = bindUniformsInternal(
                        sink, cached.boundCustomUniforms, preset, width, height, timeS, density, uniforms,
                        scratchC, scratchV2, currentCustom);
                return ok ? rs : null;
            } catch (Throwable t) {
                return null;
            }
        }
    }
}
