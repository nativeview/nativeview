package io.github.nativeview.android;

import android.graphics.BlendMode;
import android.graphics.ColorMatrix;
import android.graphics.ColorMatrixColorFilter;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffColorFilter;
import android.graphics.RenderEffect;
import android.graphics.Shader;

import io.github.nativeview.host.FilterStages;
import io.github.nativeview.host.Rgba;

/**
 * Android graphics for lowered filter stages ({@link FilterStages}), shared by Android Views and
 * Jetpack Compose: a {@link RenderEffect} chain (API 31+) and the composed color matrix used
 * below API 31.
 */
public final class NvFilterEffects {
    private NvFilterEffects() {}

    /**
     * The {@link RenderEffect} of {@code stages} at {@code density} px per dp: blurs with
     * transparent edges, {@link ColorMatrixColorFilter}s, and drop shadows as an offset, blurred,
     * tinted copy of the input blended under it. {@code null} for a chain with no effect.
     */
    @android.annotation.TargetApi(31)
    public static RenderEffect renderEffect(FilterStages stages, float density) {
        RenderEffect chain = null;
        for (int i = 0; i < stages.count(); i++) {
            switch (stages.kind(i)) {
                case FilterStages.BLUR: {
                    final float r = FilterStages.androidBlurRadius(stages.f(i, 0) * density);
                    if (r <= 0f) break;
                    chain = chain == null
                            ? RenderEffect.createBlurEffect(r, r, Shader.TileMode.DECAL)
                            : RenderEffect.createBlurEffect(r, r, chain, Shader.TileMode.DECAL);
                    break;
                }
                case FilterStages.MATRIX: {
                    final ColorMatrixColorFilter cf = new ColorMatrixColorFilter(stages.androidColorMatrix(i));
                    chain = chain == null ? RenderEffect.createColorFilterEffect(cf) : RenderEffect.createColorFilterEffect(cf, chain);
                    break;
                }
                case FilterStages.MORPHOLOGY: {
                    if (android.os.Build.VERSION.SDK_INT < 33) break;  // no shader effects before API 33
                    chain = morphology(chain, stages.f(i, 0) != 0f, stages.f(i, 1) * density, stages.f(i, 2) * density);
                    break;
                }
                case FilterStages.DIRECTIONAL_BLUR: {
                    if (android.os.Build.VERSION.SDK_INT < 33) break;
                    chain = directionalBlur(chain, stages.f(i, 0) * density, stages.f(i, 1));
                    break;
                }
                case FilterStages.DROP_SHADOW: {
                    final RenderEffect input = chain != null ? chain : RenderEffect.createOffsetEffect(0f, 0f);
                    final int argb = Rgba.toArgb(stages.rgba(i));
                    final float spread = stages.f(i, 3) * density;
                    final RenderEffect silhouette = spread != 0f && android.os.Build.VERSION.SDK_INT >= 33
                            ? morphology(input, spread < 0f, Math.abs(spread), Math.abs(spread)) : input;
                    RenderEffect shadow = RenderEffect.createColorFilterEffect(
                            new PorterDuffColorFilter(argb, PorterDuff.Mode.SRC_IN), silhouette);
                    final float r = FilterStages.androidBlurRadius(stages.f(i, 2) * density);
                    if (r > 0f) shadow = RenderEffect.createBlurEffect(r, r, shadow, Shader.TileMode.DECAL);
                    shadow = RenderEffect.createOffsetEffect(stages.f(i, 0) * density, stages.f(i, 1) * density, shadow);
                    chain = RenderEffect.createBlendModeEffect(shadow, input, BlendMode.SRC_OVER);
                    break;
                }
            }
        }
        return chain;
    }

    /** Rectangular dilate (or erode) of the input by {@code rx} by {@code ry} px (AGSL, API 33+). */
    @android.annotation.TargetApi(33)
    static RenderEffect morphology(RenderEffect input, boolean erode, float rx, float ry) {
        final android.graphics.RuntimeShader shader = new android.graphics.RuntimeShader(MORPHOLOGY_AGSL);
        shader.setFloatUniform("radius", Math.min(rx, MAX_RADIUS), Math.min(ry, MAX_RADIUS));
        shader.setIntUniform("erode", erode ? 1 : 0);
        return input == null
                ? RenderEffect.createRuntimeShaderEffect(shader, "content")
                : RenderEffect.createChainEffect(RenderEffect.createRuntimeShaderEffect(shader, "content"), input);
    }

    /** A Gaussian of deviation {@code sigma} px along {@code angleDeg} (AGSL, API 33+). */
    @android.annotation.TargetApi(33)
    static RenderEffect directionalBlur(RenderEffect input, float sigma, float angleDeg) {
        final android.graphics.RuntimeShader shader = new android.graphics.RuntimeShader(DIRECTIONAL_AGSL);
        final double a = Math.toRadians(angleDeg);
        shader.setFloatUniform("dir", (float) Math.cos(a), (float) Math.sin(a));
        shader.setFloatUniform("sigma", Math.min(sigma, MAX_RADIUS / 3f));
        return input == null
                ? RenderEffect.createRuntimeShaderEffect(shader, "content")
                : RenderEffect.createChainEffect(RenderEffect.createRuntimeShaderEffect(shader, "content"), input);
    }

    /** Largest morphology radius / directional reach in px (bounds the shader loops). */
    private static final float MAX_RADIUS = 32f;

    private static final String MORPHOLOGY_AGSL = ""
            + "uniform shader content; uniform float2 radius; uniform int erode;\n"
            + "half4 main(float2 p) {\n"
            + "  half4 acc = erode == 1 ? half4(1) : half4(0);\n"
            + "  for (int y = -32; y <= 32; y++) { if (abs(float(y)) > radius.y) continue;\n"
            + "    for (int x = -32; x <= 32; x++) { if (abs(float(x)) > radius.x) continue;\n"
            + "      half4 c = content.eval(p + float2(x, y));\n"
            + "      acc = erode == 1 ? min(acc, c) : max(acc, c); } }\n"
            + "  return acc; }\n";

    private static final String DIRECTIONAL_AGSL = ""
            + "uniform shader content; uniform float2 dir; uniform float sigma;\n"
            + "half4 main(float2 p) {\n"
            + "  half4 acc = half4(0); float sum = 0;\n"
            + "  for (int t = -96; t <= 96; t++) { if (abs(float(t)) > 3.0 * sigma) continue;\n"
            + "    float w = exp(-float(t * t) / (2.0 * sigma * sigma));\n"
            + "    acc += content.eval(p + dir * float(t)) * w; sum += w; }\n"
            + "  return acc / sum; }\n";

    /** The product of the matrix stages (applied in order), or {@code null} without any. */
    public static float[] composedMatrix(FilterStages stages) {
        ColorMatrix acc = null;
        for (int i = 0; i < stages.count(); i++) {
            if (stages.kind(i) != FilterStages.MATRIX) continue;
            final ColorMatrix m = new ColorMatrix(stages.androidColorMatrix(i));
            if (acc == null) acc = m;
            else acc.postConcat(m);
        }
        return acc == null ? null : acc.getArray();
    }
}
