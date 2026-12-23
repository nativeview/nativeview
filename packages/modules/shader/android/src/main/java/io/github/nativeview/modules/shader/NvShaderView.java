package io.github.nativeview.modules.shader;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.os.SystemClock;
import android.view.View;
import io.github.nativeview.host.ClipGeometry;
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;
import java.nio.ByteBuffer;

/**
 * Standalone Android {@link View} rendering {@code nv.shader} presets and custom AGSL/SkSL shaders
 * via {@link ShaderRuntimeCache} (API 33+ {@code RuntimeShader} with bounded-LRU CPU preset
 * {@link Bitmap} fallback) and on-demand {@link #postOnAnimation} ticks (0 Hz at rest).
 *
 * <p>Requires zero {@code SceneReader} or {@code FrameHost}.
 */
public final class NvShaderView extends View {
    private final ShaderRuntimeCache runtimeCache;
    private final ShaderAnimClock animClock = new ShaderAnimClock();
    private final Paint shaderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint bitmapPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Rect srcRect = new Rect();
    private final RectF dstRect = new RectF();
    private final Path clipPath = new Path();
    private final ClipGeometry.PathSink clipPathSink = new ClipGeometry.PathSink() {
        @Override public void moveTo(float px, float py) { clipPath.moveTo(px, py); }
        @Override public void lineTo(float px, float py) { clipPath.lineTo(px, py); }
        @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float px, float py) {
            clipPath.cubicTo(c1x, c1y, c2x, c2y, px, py);
        }
        @Override public void close() { clipPath.close(); }
    };
    private final Runnable tickRunnable = this::onTick;

    private int preset = ShaderPreset.MESH_GRADIENT;
    private ShaderSource.View source;
    private ShaderUniforms.View uniforms;
    private float timeS = 0f;
    private int shaderFlags = ShaderFlags.DEFAULT;
    private float cornerRadiusDp = 0f;
    private boolean continuousCorners = false;
    private boolean tickScheduled = false;

    public NvShaderView(Context context) {
        this(context, new ShaderRuntimeCache());
    }

    public NvShaderView(Context context, ShaderRuntimeCache runtimeCache) {
        super(context);
        this.runtimeCache = runtimeCache != null ? runtimeCache : new ShaderRuntimeCache();
        shaderPaint.setStyle(Paint.Style.FILL);
    }

    public ShaderRuntimeCache runtimeCache() {
        return runtimeCache;
    }

    public void setPreset(int preset) {
        this.preset = preset;
        invalidate();
    }

    public void setSourceBytes(byte[] bytes) {
        this.source = (bytes != null && bytes.length > 0)
                ? ShaderSource.tryDecode(ByteBuffer.wrap(bytes))
                : null;
        invalidate();
    }

    public void setUniformsBytes(byte[] bytes) {
        this.uniforms = (bytes != null && bytes.length > 0)
                ? ShaderUniforms.tryDecode(ByteBuffer.wrap(bytes))
                : null;
        invalidate();
    }

    public void setTimeS(float timeS) {
        this.timeS = ShaderUniforms.sanitizeF32(timeS);
        animClock.sync(this.timeS, shaderFlags, SystemClock.uptimeMillis());
        invalidate();
    }

    public void setAnimate(boolean animate) {
        if (animate) shaderFlags |= ShaderFlags.ANIMATE;
        else shaderFlags &= ~ShaderFlags.ANIMATE;
        animClock.sync(timeS, shaderFlags, SystemClock.uptimeMillis());
        syncTicker();
        invalidate();
    }

    public void setPaused(boolean paused) {
        if (paused) shaderFlags |= ShaderFlags.PAUSED;
        else shaderFlags &= ~ShaderFlags.PAUSED;
        animClock.sync(timeS, shaderFlags, SystemClock.uptimeMillis());
        syncTicker();
        invalidate();
    }

    public void setClipToBounds(boolean clipToBounds) {
        if (clipToBounds) shaderFlags |= ShaderFlags.CLIP_TO_BOUNDS;
        else shaderFlags &= ~ShaderFlags.CLIP_TO_BOUNDS;
        invalidate();
    }

    public void setCornerRadiusDp(float dp, boolean continuous) {
        this.cornerRadiusDp = Float.isFinite(dp) && dp > 0f ? dp : 0f;
        this.continuousCorners = continuous;
        invalidate();
    }

    public boolean isRunning() {
        return ShaderFlags.isRunning(shaderFlags);
    }

    private void syncTicker() {
        if (isAttachedToWindow() && isRunning()) {
            if (!tickScheduled) {
                tickScheduled = true;
                postOnAnimation(tickRunnable);
            }
        } else if (tickScheduled) {
            tickScheduled = false;
            removeCallbacks(tickRunnable);
        }
    }

    private void onTick() {
        tickScheduled = false;
        if (!isAttachedToWindow() || !isRunning()) return;
        invalidate();
        tickScheduled = true;
        postOnAnimation(tickRunnable);
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        animClock.sync(timeS, shaderFlags, SystemClock.uptimeMillis());
        syncTicker();
    }

    @Override
    protected void onDetachedFromWindow() {
        super.onDetachedFromWindow();
        if (tickScheduled) {
            tickScheduled = false;
            removeCallbacks(tickRunnable);
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        final int w = getWidth();
        final int h = getHeight();
        if (w <= 0 || h <= 0) return;

        final float density = getResources() != null && getResources().getDisplayMetrics() != null
                ? getResources().getDisplayMetrics().density
                : 1f;
        final float resolvedTime = animClock.resolvedTimeS(timeS, shaderFlags, SystemClock.uptimeMillis());
        final boolean clip = ShaderFlags.isClipToBounds(shaderFlags);

        final int save = clip ? canvas.save() : 0;
        if (clip) {
            final float rPx = Math.min(cornerRadiusDp * density, 0.5f * Math.min(w, h));
            if (rPx > 0f) {
                clipPath.rewind();
                if (continuousCorners) {
                    ClipGeometry.emitContinuousRRect(0f, 0f, w, h, rPx, clipPathSink);
                } else {
                    dstRect.set(0f, 0f, w, h);
                    clipPath.addRoundRect(dstRect, rPx, rPx, Path.Direction.CW);
                }
                canvas.clipPath(clipPath);
            } else {
                canvas.clipRect(0f, 0f, w, h);
            }
        }

        try {
            final Shader runtime = runtimeCache.resolveRuntimeShader(
                    preset, source, uniforms, (float) w, (float) h, resolvedTime, density);
            if (runtime != null) {
                shaderPaint.setShader(runtime);
                canvas.drawRect(0f, 0f, w, h, shaderPaint);
                shaderPaint.setShader(null);
                return;
            }
            final Bitmap bmp = runtimeCache.resolveCpuBitmap(
                    preset, source, uniforms, (float) w, (float) h, resolvedTime, density);
            if (bmp != null) {
                srcRect.set(0, 0, bmp.getWidth(), bmp.getHeight());
                dstRect.set(0f, 0f, w, h);
                canvas.drawBitmap(bmp, srcRect, dstRect, bitmapPaint);
            }
        } finally {
            if (clip) canvas.restoreToCount(save);
        }
    }
}
