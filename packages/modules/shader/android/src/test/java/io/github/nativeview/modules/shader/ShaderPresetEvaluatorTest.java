package io.github.nativeview.modules.shader;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;
import org.junit.jupiter.api.Test;

public class ShaderPresetEvaluatorTest {
    private static final int[] BUILTINS = {
        ShaderPreset.MESH_GRADIENT,
        ShaderPreset.AURORA_GLOW,
        ShaderPreset.RIPPLE_WAVE,
        ShaderPreset.NOISE_GRAIN,
        ShaderPreset.CHROMATIC_GLASS,
    };

    @Test
    public void allBuiltinsProvideValidAgslAndDeterministicCpuPixels() {
        for (int preset : BUILTINS) {
            final String agsl = ShaderPresetEvaluator.agslSource(preset);
            assertNotNull(agsl, "preset " + preset + " must provide AGSL");
            assertNull(ShaderSource.validateText(ShaderSource.LANG_SKSL, agsl), "AGSL must validate for preset " + preset);

            final int pxA = ShaderPresetEvaluator.evalArgb(preset, 0.15f, 0.25f, 0.4f, null);
            final int pxB = ShaderPresetEvaluator.evalArgb(preset, 0.5f, 0.5f, 0.4f, null);
            assertEquals(0xFF, pxA >>> 24);
            assertEquals(0xFF, pxB >>> 24);
            assertNotEquals(pxA, pxB, "preset " + preset + " should vary spatially");

            final int[] pixels = new int[16 * 12];
            assertTrue(ShaderPresetEvaluator.renderArgbPixels(preset, 16, 12, 0.4f, null, pixels));
            final int expectedCenter = ShaderPresetEvaluator.evalArgb(preset, 8.5f / 16f, 6.5f / 12f, 0.4f, null);
            assertEquals(expectedCenter, pixels[6 * 16 + 8]);
        }

        // RippleWave radial symmetry check around default (0.5, 0.5)
        assertEquals(
                ShaderPresetEvaluator.evalArgb(ShaderPreset.RIPPLE_WAVE, 0.15f, 0.25f, 0.4f, null),
                ShaderPresetEvaluator.evalArgb(ShaderPreset.RIPPLE_WAVE, 0.85f, 0.75f, 0.4f, null));

        // Custom fallback
        assertNull(ShaderPresetEvaluator.agslSource(ShaderPreset.CUSTOM));
        assertEquals(
                ShaderPresetEvaluator.CUSTOM_FALLBACK_ARGB,
                ShaderPresetEvaluator.evalArgb(ShaderPreset.CUSTOM, 0.5f, 0.5f, 1.0f, null));

        // Invalid dimensions / undersized output rejected
        assertFalse(ShaderPresetEvaluator.renderArgbPixels(ShaderPreset.MESH_GRADIENT, 0, 8, 0f, null, new int[8]));
        assertFalse(ShaderPresetEvaluator.renderArgbPixels(ShaderPreset.MESH_GRADIENT, 8, 8, 0f, null, new int[10]));
    }

    @Test
    public void uniformOverridesAndNonFiniteSanitizationWork() {
        final byte[] uniformBytes = new ShaderUniforms.Builder()
                .setColor("uColorA", 255, 0, 0, 255)
                .setColor("uColorB", 255, 0, 0, 255)
                .setColor("uColorC", 255, 0, 0, 255)
                .setColor("uColorD", 255, 0, 0, 255)
                .setFloat("uSpeed", 0.0f)
                .encode();
        final ShaderUniforms.View uview = ShaderUniforms.View.tryDecode(uniformBytes);
        assertNotNull(uview);
        assertEquals(
                0xFFFF0000,
                ShaderPresetEvaluator.evalArgb(ShaderPreset.MESH_GRADIENT, 0.5f, 0.5f, 1.25f, uview));

        final byte[] vec4Bytes = new ShaderUniforms.Builder()
                .setVec4("uColorA", 0f, 1f, 0f, 1f)
                .setVec4("uColorB", 0f, 1f, 0f, 1f)
                .setVec4("uColorC", 0f, 1f, 0f, 1f)
                .setVec4("uColorD", 0f, 1f, 0f, 1f)
                .encode();
        final ShaderUniforms.View vec4View = ShaderUniforms.View.tryDecode(vec4Bytes);
        assertNotNull(vec4View);
        assertEquals(
                0xFF00FF00,
                ShaderPresetEvaluator.evalArgb(ShaderPreset.MESH_GRADIENT, 0.3f, 0.7f, 0f, vec4View));

        assertEquals(
                ShaderPresetEvaluator.evalArgb(ShaderPreset.AURORA_GLOW, 0f, 0f, 0f, null),
                ShaderPresetEvaluator.evalArgb(
                        ShaderPreset.AURORA_GLOW, Float.NaN, Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY, null));
    }

    private static int argb(int r, int g, int b, int a) {
        return ((a & 0xFF) << 24) | ((r & 0xFF) << 16) | ((g & 0xFF) << 8) | (b & 0xFF);
    }

    @Test
    public void canonicalRustPixelParityVectors() {
        // Exact pixels emitted by Rust `nativeview_shader::eval_preset_rgba(..., None)` (same as `cxx/tests/core.cpp`).
        final int[][] defaultSamples = {
            {ShaderPreset.CUSTOM, Float.floatToRawIntBits(0.15f), Float.floatToRawIntBits(0.25f), Float.floatToRawIntBits(0.4f), argb(15, 23, 42, 255)},
            {ShaderPreset.CUSTOM, Float.floatToRawIntBits(0.85f), Float.floatToRawIntBits(0.75f), Float.floatToRawIntBits(1.25f), argb(15, 23, 42, 255)},
            {ShaderPreset.CUSTOM, Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.0f), argb(15, 23, 42, 255)},
            {ShaderPreset.MESH_GRADIENT, Float.floatToRawIntBits(0.15f), Float.floatToRawIntBits(0.25f), Float.floatToRawIntBits(0.4f), argb(52, 110, 230, 255)},
            {ShaderPreset.MESH_GRADIENT, Float.floatToRawIntBits(0.85f), Float.floatToRawIntBits(0.75f), Float.floatToRawIntBits(1.25f), argb(196, 79, 174, 255)},
            {ShaderPreset.MESH_GRADIENT, Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.0f), argb(130, 87, 208, 255)},
            {ShaderPreset.AURORA_GLOW, Float.floatToRawIntBits(0.15f), Float.floatToRawIntBits(0.25f), Float.floatToRawIntBits(0.4f), argb(17, 56, 77, 255)},
            {ShaderPreset.AURORA_GLOW, Float.floatToRawIntBits(0.85f), Float.floatToRawIntBits(0.75f), Float.floatToRawIntBits(1.25f), argb(109, 66, 177, 255)},
            {ShaderPreset.AURORA_GLOW, Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.0f), argb(159, 237, 255, 255)},
            {ShaderPreset.RIPPLE_WAVE, Float.floatToRawIntBits(0.15f), Float.floatToRawIntBits(0.25f), Float.floatToRawIntBits(0.4f), argb(28, 77, 109, 255)},
            {ShaderPreset.RIPPLE_WAVE, Float.floatToRawIntBits(0.85f), Float.floatToRawIntBits(0.75f), Float.floatToRawIntBits(1.25f), argb(22, 50, 76, 255)},
            {ShaderPreset.RIPPLE_WAVE, Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.0f), argb(28, 77, 109, 255)},
            {ShaderPreset.NOISE_GRAIN, Float.floatToRawIntBits(0.15f), Float.floatToRawIntBits(0.25f), Float.floatToRawIntBits(0.4f), argb(56, 57, 65, 255)},
            {ShaderPreset.NOISE_GRAIN, Float.floatToRawIntBits(0.85f), Float.floatToRawIntBits(0.75f), Float.floatToRawIntBits(1.25f), argb(32, 32, 40, 255)},
            {ShaderPreset.NOISE_GRAIN, Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.0f), argb(63, 64, 72, 255)},
            {ShaderPreset.CHROMATIC_GLASS, Float.floatToRawIntBits(0.15f), Float.floatToRawIntBits(0.25f), Float.floatToRawIntBits(0.4f), argb(151, 133, 103, 255)},
            {ShaderPreset.CHROMATIC_GLASS, Float.floatToRawIntBits(0.85f), Float.floatToRawIntBits(0.75f), Float.floatToRawIntBits(1.25f), argb(149, 160, 146, 255)},
            {ShaderPreset.CHROMATIC_GLASS, Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.5f), Float.floatToRawIntBits(0.0f), argb(67, 52, 72, 255)},
        };
        for (int[] s : defaultSamples) {
            final int got = ShaderPresetEvaluator.evalArgb(
                    s[0], Float.intBitsToFloat(s[1]), Float.intBitsToFloat(s[2]), Float.intBitsToFloat(s[3]), null);
            assertEquals(s[4], got, "default preset " + s[0]);
        }

        final ShaderUniforms.View uv = ShaderUniforms.View.tryDecode(ShaderCodecsTest.wordsToBytes(ShaderCodecsTest.RUST_UNIFORM_WORDS));
        assertNotNull(uv);
        final int[][] customSamples = {
            {ShaderPreset.CUSTOM, argb(15, 23, 42, 255)},
            {ShaderPreset.MESH_GRADIENT, argb(92, 135, 186, 255)},
            {ShaderPreset.AURORA_GLOW, argb(255, 202, 255, 255)},
            {ShaderPreset.RIPPLE_WAVE, argb(180, 113, 62, 255)},
            {ShaderPreset.NOISE_GRAIN, argb(61, 66, 85, 255)},
            {ShaderPreset.CHROMATIC_GLASS, argb(92, 155, 255, 255)},
        };
        for (int[] s : customSamples) {
            final int got = ShaderPresetEvaluator.evalArgb(s[0], 0.35f, 0.62f, 0.75f, uv);
            assertEquals(s[1], got, "custom uniforms preset " + s[0]);
        }
    }
}
