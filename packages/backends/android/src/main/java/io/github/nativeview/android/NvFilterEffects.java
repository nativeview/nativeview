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
                default: {
                    final RenderEffect input = chain != null ? chain : RenderEffect.createOffsetEffect(0f, 0f);
                    final int argb = Rgba.toArgb(stages.rgba(i));
                    RenderEffect shadow = RenderEffect.createColorFilterEffect(
                            new PorterDuffColorFilter(argb, PorterDuff.Mode.SRC_IN), input);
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
