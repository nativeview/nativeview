package io.github.nativeview.modules.shader;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.internal.NvBoxContour;

/**
 * Paints one shader surface into a {@link Canvas}: rounded clip, {@code RuntimeShader} on a hardware
 * canvas, else the CPU preset bitmap. Holds the scratch objects, so a frame allocates nothing.
 */
final class ShaderPainter {
    private final Paint shaderPaint = NvAndroidPaintComponent.newFillPaint();
    private final Paint bitmapPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Rect srcRect = new Rect();
    private final RectF dstRect = new RectF();
    private final Path clipPath = new Path();

    void paint(
            Canvas canvas,
            ShaderRuntimeCache runtimeCache,
            int preset,
            ShaderSource.View source,
            ShaderUniforms.View uniforms,
            float timeS,
            int shaderFlags,
            float cornerRadiusDp,
            boolean continuousCorners,
            int widthPx,
            int heightPx,
            float density) {
        paint(canvas, runtimeCache, preset, source, uniforms, null, timeS, shaderFlags,
                cornerRadiusDp, continuousCorners, widthPx, heightPx, density);
    }

    void paint(
            Canvas canvas,
            ShaderRuntimeCache runtimeCache,
            int preset,
            ShaderSource.View source,
            ShaderUniforms.View uniforms,
            ShaderUniforms.ParamOverrideOverlay overrides,
            float timeS,
            int shaderFlags,
            float cornerRadiusDp,
            boolean continuousCorners,
            int widthPx,
            int heightPx,
            float density) {
        if (widthPx <= 0 || heightPx <= 0) return;
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final boolean clip = ShaderFlags.isClipToBounds(shaderFlags);
        dstRect.set(0f, 0f, widthPx, heightPx);
        final int saveCount = clip ? canvas.save() : -1;
        if (clip) clipToCorners(canvas, Math.min(cornerRadiusDp * d, Math.min(widthPx, heightPx) * 0.5f), continuousCorners);
        try {
            if (canvas.isHardwareAccelerated()) {
                final Shader runtime = runtimeCache.prepareRuntimeShader(
                        preset, source, widthPx, heightPx, timeS, d, uniforms, overrides);
                if (runtime != null) {
                    shaderPaint.setShader(runtime);
                    try {
                        canvas.drawRect(dstRect, shaderPaint);
                        return;
                    } catch (IllegalArgumentException | UnsupportedOperationException ignored) {
                        // Fall back to CPU preset bitmap if the Canvas rejects hardware RuntimeShader.
                    } finally {
                        shaderPaint.setShader(null);
                    }
                }
            }
            final Bitmap fallback = runtimeCache.getOrRenderFallbackBitmap(preset, widthPx, heightPx, timeS, uniforms, overrides);
            if (fallback != null) {
                srcRect.set(0, 0, fallback.getWidth(), fallback.getHeight());
                canvas.drawBitmap(fallback, srcRect, dstRect, bitmapPaint);
            }
        } finally {
            if (clip) canvas.restoreToCount(saveCount);
        }
    }

    private void clipToCorners(Canvas canvas, float radiusPx, boolean continuousCorners) {
        if (radiusPx <= 0f) {
            canvas.clipRect(dstRect);
            return;
        }
        if (continuousCorners) {
            NvBoxContour.continuousPath(clipPath, 0f, 0f, dstRect.right, dstRect.bottom, radiusPx);
        } else {
            clipPath.rewind();
            clipPath.addRoundRect(dstRect, radiusPx, radiusPx, Path.Direction.CW);
        }
        canvas.clipPath(clipPath);
    }
}
