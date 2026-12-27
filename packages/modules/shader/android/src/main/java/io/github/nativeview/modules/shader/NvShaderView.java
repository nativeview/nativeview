package io.github.nativeview.modules.shader;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.SystemClock;
import android.view.View;
import io.github.nativeview.android.NvReducedMotionObserver;
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;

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
    private final ShaderPainter painter = new ShaderPainter();
    private final Runnable tickRunnable = this::onTick;

    private int preset = ShaderPreset.MESH_GRADIENT;
    private ShaderSource.View source;
    private ShaderUniforms.View uniforms;
    private float timeS = 0f;
    private int shaderFlags = ShaderFlags.DEFAULT;
    private float cornerRadiusDp = 0f;
    private boolean continuousCorners = false;
    private final NvReducedMotionObserver motionObserver;
    private boolean reducedMotion;
    private boolean tickScheduled = false;

    public NvShaderView(Context context) {
        this(context, new ShaderRuntimeCache());
    }

    public NvShaderView(Context context, ShaderRuntimeCache runtimeCache) {
        super(context);
        motionObserver = new NvReducedMotionObserver(context, null, reduced -> {
            reducedMotion = reduced;
            animClock.setReducedMotion(reduced, SystemClock.uptimeMillis());
            syncTicker();
            invalidate();
        });
        motionObserver.sync();
        this.runtimeCache = runtimeCache != null ? runtimeCache : new ShaderRuntimeCache();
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
                ? ShaderSource.View.tryDecode(bytes)
                : null;
        invalidate();
    }

    public void setUniformsBytes(byte[] bytes) {
        this.uniforms = (bytes != null && bytes.length > 0)
                ? ShaderUniforms.View.tryDecode(bytes)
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
        return !reducedMotion && ShaderFlags.isRunning(shaderFlags);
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
        motionObserver.register();
        animClock.sync(timeS, shaderFlags, SystemClock.uptimeMillis());
        syncTicker();
    }

    @Override
    protected void onDetachedFromWindow() {
        motionObserver.unregister();
        super.onDetachedFromWindow();
        if (tickScheduled) {
            tickScheduled = false;
            removeCallbacks(tickRunnable);
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        painter.paint(
                canvas, runtimeCache, preset, source, uniforms,
                animClock.resolveTimeS(shaderFlags, SystemClock.uptimeMillis()), shaderFlags,
                cornerRadiusDp, continuousCorners, getWidth(), getHeight(),
                getResources().getDisplayMetrics().density);
    }
}
