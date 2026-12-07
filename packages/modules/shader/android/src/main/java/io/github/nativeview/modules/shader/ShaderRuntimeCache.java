package io.github.nativeview.modules.shader;

import android.graphics.Bitmap;
import android.graphics.RuntimeShader;
import android.graphics.Shader;
import android.os.Build;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;

/**
 * Bounded LRU cache shared by Android Views and Jetpack Compose for:
 * <ol>
 *   <li>Compiled Android 13+ (API >= 33) {@code RuntimeShader} instances (with negative caching
 *       for invalid AGSL programs so failed shaders are never recompiled every frame).</li>
 *   <li>Deterministic CPU-evaluated fallback {@link Bitmap}s for API < 33 or environments where
 *       hardware {@code RuntimeShader} is unavailable.</li>
 * </ol>
 */
public final class ShaderRuntimeCache {
    public static final int DEFAULT_MAX_SHADERS = 64;
    public static final int DEFAULT_MAX_BITMAPS = 48;
    public static final int DEFAULT_MAX_RASTER_DIM = 512;
    public static final float DEFAULT_TIME_QUANTIZE_HZ = 60.0f;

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
        final int quantizedTime;
        final int width;
        final int height;

        BitmapKey(int preset, long uniformHash, int quantizedTime, int width, int height) {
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
            h = 31 * h + quantizedTime;
            h = 31 * h + width;
            h = 31 * h + height;
            return h;
        }
    }

    private static final Object FAILED_SENTINEL = new Object();

    private final int maxShaders;
    private final int maxBitmaps;
    private final int maxRasterDim;
    private final float timeQuantizeHz;
    private final boolean runtimeShaderEnabled;

    private final LinkedHashMap<ProgramKey, Object> shaders;
    private final LinkedHashMap<BitmapKey, Bitmap> bitmaps;
    private final float[] scratchColor = new float[4];
    private final float[] scratchVec2 = new float[2];
    private int compileAttempts;
    private int bitmapRenders;

    public ShaderRuntimeCache() {
        this(DEFAULT_MAX_SHADERS, DEFAULT_MAX_BITMAPS, DEFAULT_MAX_RASTER_DIM, DEFAULT_TIME_QUANTIZE_HZ, true);
    }

    public ShaderRuntimeCache(
            int maxShaders,
            int maxBitmaps,
            int maxRasterDim,
            float timeQuantizeHz,
            boolean runtimeShaderEnabled) {
        this.maxShaders = Math.max(1, maxShaders);
        this.maxBitmaps = Math.max(1, maxBitmaps);
        this.maxRasterDim = Math.max(1, maxRasterDim);
        this.timeQuantizeHz = timeQuantizeHz > 0f ? timeQuantizeHz : DEFAULT_TIME_QUANTIZE_HZ;
        this.runtimeShaderEnabled = runtimeShaderEnabled;
        this.shaders = new LinkedHashMap<>(16, 0.75f, true);
        this.bitmaps = new LinkedHashMap<>(16, 0.75f, true);
    }

    public int shaderCacheSize() {
        return shaders.size();
    }

    public int bitmapCacheSize() {
        return bitmaps.size();
    }

    public int compileAttempts() {
        return compileAttempts;
    }

    public int bitmapRenders() {
        return bitmapRenders;
    }

    /**
     * Resolves or compiles a {@code RuntimeShader} on API >= 33 and binds uniforms. Returns
     * {@code null} on API < 33, when RuntimeShader is unavailable, or when compilation fails
     * (negative-cached).
     */
    public Shader prepareRuntimeShader(
            int preset,
            ShaderSource.View customSource,
            float width,
            float height,
            float timeS,
            float density,
            ShaderUniforms.View uniforms) {
        if (!runtimeShaderEnabled || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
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
            final Object compiled = Api33.tryCompile(agsl);
            if (compiled == null) {
                putShader(key, FAILED_SENTINEL);
                return null;
            }
            putShader(key, compiled);
            cached = compiled;
        }
        final Shader bound = Api33.bindUniforms(
                cached, preset, width, height, timeS, density, uniforms, scratchColor, scratchVec2);
        if (bound == null) {
            putShader(key, FAILED_SENTINEL);
        }
        return bound;
    }

    /** Returns a cached CPU-evaluated {@link Bitmap} for {@code (preset, uniforms, timeS, widthPx, heightPx)}. */
    public Bitmap getOrRenderFallbackBitmap(
            int preset,
            int widthPx,
            int heightPx,
            float timeS,
            ShaderUniforms.View uniforms) {
        if (widthPx <= 0 || heightPx <= 0) return null;
        int rw = widthPx;
        int rh = heightPx;
        if (rw > maxRasterDim || rh > maxRasterDim) {
            final float scale = (float) maxRasterDim / (float) Math.max(rw, rh);
            rw = Math.max(1, Math.min(maxRasterDim, Math.round(rw * scale)));
            rh = Math.max(1, Math.min(maxRasterDim, Math.round(rh * scale)));
        }
        final float sanitizedTime = ShaderUniforms.sanitizeF32(timeS);
        final int qTime = Math.round(sanitizedTime * timeQuantizeHz);
        final long uHash = uniforms != null ? uniforms.contentHash() : 0L;
        final BitmapKey key = new BitmapKey(preset, uHash, qTime, rw, rh);
        final Bitmap hit = bitmaps.get(key);
        if (hit != null && !hit.isRecycled()) {
            return hit;
        }
        final int[] pixels = new int[rw * rh];
        if (!ShaderPresetEvaluator.renderArgbPixels(preset, rw, rh, sanitizedTime, uniforms, pixels)) {
            return null;
        }
        final Bitmap bmp = Bitmap.createBitmap(rw, rh, Bitmap.Config.ARGB_8888);
        bmp.setPixels(pixels, 0, rw, 0, 0, rw, rh);
        bitmapRenders++;
        putBitmap(key, bmp);
        return bmp;
    }

    /** Trims caches in response to {@code NvAbi.MEMORY_PRESSURE_*}. */
    public void onMemoryPressure(int level) {
        if (level == NvAbi.MEMORY_PRESSURE_MODERATE) {
            trimMap(shaders, maxShaders / 2);
            trimMap(bitmaps, maxBitmaps / 2);
        } else {
            clear();
        }
    }

    public void clear() {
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
                Object shaderObj,
                int preset,
                float width,
                float height,
                float timeS,
                float density,
                ShaderUniforms.View uniforms,
                float[] scratchC,
                float[] scratchV2) {
            try {
                final RuntimeShader rs = (RuntimeShader) shaderObj;
                final float w = Math.max(1.0f, ShaderUniforms.sanitizeF32(width));
                final float h = Math.max(1.0f, ShaderUniforms.sanitizeF32(height));
                final float t = ShaderUniforms.sanitizeF32(timeS);
                if (preset == ShaderPreset.CUSTOM) {
                    trySetFloat2(rs, "iResolution", w, h);
                    trySetFloat1(rs, "iTime", t);
                    trySetFloat1(rs, "iScale", Float.isFinite(density) && density > 0f ? density : 1.0f);
                    if (uniforms != null) {
                        uniforms.forEach((hash, name, tag, f0, f1, f2, f3, intOrRgba) -> {
                            switch (tag) {
                                case ShaderUniforms.TAG_FLOAT:
                                    trySetFloat1(rs, name, f0);
                                    break;
                                case ShaderUniforms.TAG_VEC2:
                                    trySetFloat2(rs, name, f0, f1);
                                    break;
                                case ShaderUniforms.TAG_VEC3:
                                    trySetFloat3(rs, name, f0, f1, f2);
                                    break;
                                case ShaderUniforms.TAG_VEC4:
                                    trySetFloat4(rs, name, f0, f1, f2, f3);
                                    break;
                                case ShaderUniforms.TAG_COLOR:
                                    ShaderUniforms.unpackRgbaF32(intOrRgba, scratchC);
                                    trySetFloat4(rs, name, scratchC[0], scratchC[1], scratchC[2], scratchC[3]);
                                    break;
                                case ShaderUniforms.TAG_INT:
                                    trySetInt1(rs, name, intOrRgba);
                                    break;
                                default:
                                    break;
                            }
                        });
                    }
                    return rs;
                }

                rs.setFloatUniform("iResolution", w, h);
                rs.setFloatUniform("iTime", t);
                switch (preset) {
                    case ShaderPreset.MESH_GRADIENT:
                        bindColor(rs, "uColorA", uniforms, ShaderPresetEvaluator.U_COLOR_A, ShaderPresetEvaluator.DEF_MESH_A, scratchC);
                        bindColor(rs, "uColorB", uniforms, ShaderPresetEvaluator.U_COLOR_B, ShaderPresetEvaluator.DEF_MESH_B, scratchC);
                        bindColor(rs, "uColorC", uniforms, ShaderPresetEvaluator.U_COLOR_C, ShaderPresetEvaluator.DEF_MESH_C, scratchC);
                        bindColor(rs, "uColorD", uniforms, ShaderPresetEvaluator.U_COLOR_D, ShaderPresetEvaluator.DEF_MESH_D, scratchC);
                        rs.setFloatUniform("uSpeed", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SPEED, 1.0f));
                        break;
                    case ShaderPreset.AURORA_GLOW:
                        bindColor(rs, "uPrimary", uniforms, ShaderPresetEvaluator.U_PRIMARY, ShaderPresetEvaluator.DEF_AURORA_PRIMARY, scratchC);
                        bindColor(rs, "uSecondary", uniforms, ShaderPresetEvaluator.U_SECONDARY, ShaderPresetEvaluator.DEF_AURORA_SECONDARY, scratchC);
                        bindColor(rs, "uBackground", uniforms, ShaderPresetEvaluator.U_BACKGROUND, ShaderPresetEvaluator.DEF_AURORA_BG, scratchC);
                        rs.setFloatUniform("uIntensity", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_INTENSITY, 0.85f));
                        rs.setFloatUniform("uSpeed", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SPEED, 1.0f));
                        break;
                    case ShaderPreset.RIPPLE_WAVE:
                        bindColor(rs, "uColorA", uniforms, ShaderPresetEvaluator.U_COLOR_A, ShaderPresetEvaluator.DEF_RIPPLE_A, scratchC);
                        bindColor(rs, "uColorB", uniforms, ShaderPresetEvaluator.U_COLOR_B, ShaderPresetEvaluator.DEF_RIPPLE_B, scratchC);
                        ShaderPresetEvaluator.vec2Or(uniforms, ShaderPresetEvaluator.U_CENTER, scratchV2, 0.5f, 0.5f);
                        rs.setFloatUniform("uCenter", scratchV2[0], scratchV2[1]);
                        rs.setFloatUniform("uFrequency", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_FREQUENCY, 18.0f));
                        rs.setFloatUniform("uAmplitude", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_AMPLITUDE, 0.65f));
                        rs.setFloatUniform("uSpeed", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SPEED, 2.5f));
                        break;
                    case ShaderPreset.NOISE_GRAIN:
                        bindColor(rs, "uTint", uniforms, ShaderPresetEvaluator.U_TINT, ShaderPresetEvaluator.DEF_NOISE_TINT, scratchC);
                        bindColor(rs, "uBackground", uniforms, ShaderPresetEvaluator.U_BACKGROUND, ShaderPresetEvaluator.DEF_NOISE_BG, scratchC);
                        rs.setFloatUniform("uAmount", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_AMOUNT, 0.28f));
                        rs.setFloatUniform("uScale", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SCALE, 64.0f));
                        break;
                    case ShaderPreset.CHROMATIC_GLASS:
                        bindColor(rs, "uTint", uniforms, ShaderPresetEvaluator.U_TINT, ShaderPresetEvaluator.DEF_GLASS_TINT, scratchC);
                        rs.setFloatUniform("uDispersion", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_DISPERSION, 0.25f));
                        rs.setFloatUniform("uIntensity", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_INTENSITY, 0.75f));
                        rs.setFloatUniform("uSpeed", ShaderPresetEvaluator.floatOr(uniforms, ShaderPresetEvaluator.U_SPEED, 1.0f));
                        break;
                    default:
                        return null;
                }
                return rs;
            } catch (Throwable t) {
                return null;
            }
        }

        private static void bindColor(
                RuntimeShader rs, String name, ShaderUniforms.View u, long hash, int defRgba, float[] scratchC) {
            ShaderPresetEvaluator.rgbaOr(u, hash, scratchC, defRgba);
            rs.setFloatUniform(name, scratchC[0], scratchC[1], scratchC[2], scratchC[3]);
        }

        private static void trySetFloat1(RuntimeShader rs, String name, float v0) {
            try { rs.setFloatUniform(name, v0); } catch (IllegalArgumentException ignored) {}
        }

        private static void trySetFloat2(RuntimeShader rs, String name, float v0, float v1) {
            try { rs.setFloatUniform(name, v0, v1); } catch (IllegalArgumentException ignored) {}
        }

        private static void trySetFloat3(RuntimeShader rs, String name, float v0, float v1, float v2) {
            try { rs.setFloatUniform(name, v0, v1, v2); } catch (IllegalArgumentException ignored) {}
        }

        private static void trySetFloat4(RuntimeShader rs, String name, float v0, float v1, float v2, float v3) {
            try { rs.setFloatUniform(name, v0, v1, v2, v3); } catch (IllegalArgumentException ignored) {}
        }

        private static void trySetInt1(RuntimeShader rs, String name, int v0) {
            try { rs.setIntUniform(name, v0); } catch (IllegalArgumentException ignored) {}
        }
    }
}
