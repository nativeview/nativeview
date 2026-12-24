package io.github.nativeview.modules.particles;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.os.SystemClock;
import android.provider.Settings;
import android.util.AttributeSet;
import android.view.MotionEvent;
import android.view.View;

import io.github.nativeview.modules.particles.generated.NvParticlesTables;

/**
 * Standalone Android Views {@code nv.particles} overlay rendering {@link ParticlePool} directly on
 * {@link Canvas}, with touch pass-through ({@code setClickable(false)}, {@code onTouchEvent -> false})
 * and 0 Hz idle when no particles are active. Works with or without an {@code NvSurface}.
 */
public final class NvParticlesView extends View {
    private final ParticlePool pool;
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    private ParticlesProps props;
    private float density = 1.0f;
    private long lastTickNanos = 0L;
    private boolean wasActive = false;
    private Runnable onBurstCompleteListener;

    public NvParticlesView(Context context) {
        this(context, null, 0);
    }

    public NvParticlesView(Context context, AttributeSet attrs) {
        this(context, attrs, 0);
    }

    public NvParticlesView(Context context, int nodeId) {
        this(context, null, nodeId);
    }

    private NvParticlesView(Context context, AttributeSet attrs, int salt) {
        super(context, attrs);
        this.pool = new ParticlePool(salt);
        if (context != null && context.getResources() != null && context.getResources().getDisplayMetrics() != null) {
            final float d = context.getResources().getDisplayMetrics().density;
            if (Float.isFinite(d) && d > 0.0f) {
                this.density = d;
            }
        }
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
        setClickable(false);
        setFocusable(false);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        setWillNotDraw(false);
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        return false;
    }

    public int activeParticleCount() {
        return pool.activeCount();
    }

    public void setOnBurstCompleteListener(Runnable listener) {
        this.onBurstCompleteListener = listener;
    }

    public void setProps(ParticlesProps next) {
        applyProps(next, this.density);
    }

    /** Triggers a new one-shot burst on the current props (or {@link ParticlesProps#confetti()}). */
    public void fireBurst() {
        final ParticlesProps base = this.props != null ? this.props : ParticlesProps.confetti();
        final int nextSeq = Math.max(base.burstSeq, pool.lastBurstSeq()) + 1;
        setProps(base.withBurstSeq(nextSeq));
    }

    public void detach() {
        pool.reset();
        lastTickNanos = 0L;
        wasActive = false;
    }

    private boolean isSystemReducedMotion() {
        try {
            final float scale = Settings.Global.getFloat(
                    getContext().getContentResolver(),
                    Settings.Global.ANIMATOR_DURATION_SCALE,
                    1.0f);
            return scale <= 0.0f;
        } catch (Throwable ignored) {
            return false;
        }
    }

    public void applyProps(ParticlesProps next, float nextDensity) {
        this.props = next;
        this.density = (Float.isFinite(nextDensity) && nextDensity > 0.0f) ? nextDensity : 1.0f;
        final float w = getWidth() > 0 ? getWidth() / density : 320.0f;
        final float h = getHeight() > 0 ? getHeight() / density : 200.0f;
        final boolean bursted = pool.syncConfig(next, w, h, isSystemReducedMotion());
        if (bursted) {
            lastTickNanos = 0L;
        }
        if (pool.isActive()
                || (!next.isPaused() && next.isStream() && next.birthRate > 0.0f)) {
            postInvalidateOnAnimation();
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        final ParticlesProps p = this.props;
        if (p == null) return;
        final float w = getWidth() / density;
        final float h = getHeight() / density;
        if (w <= 0.0f || h <= 0.0f) return;

        final long now = SystemClock.elapsedRealtimeNanos();
        final float dtS = lastTickNanos == 0L ? 0.016f : Math.max(0.0f, (now - lastTickNanos) * 1e-9f);
        lastTickNanos = now;

        final boolean active = pool.step(p, dtS, w, h, isSystemReducedMotion());
        if (!active) {
            lastTickNanos = 0L;
            if (wasActive && !p.isPaused() && !p.isStream()) {
                wasActive = false;
                final Runnable cb = onBurstCompleteListener;
                if (cb != null) {
                    cb.run();
                }
            }
        } else {
            wasActive = true;
        }

        final int count = pool.activeCount();
        if (count > 0) {
            canvas.save();
            canvas.scale(density, density);
            if (p.clipsToBounds()) {
                canvas.clipRect(0.0f, 0.0f, w, h);
            }
            for (int i = 0; i < count; i++) {
                drawParticle(canvas, i);
            }
            canvas.restore();
        }

        if (active) {
            postInvalidateOnAnimation();
        }
    }

    private void drawParticle(Canvas canvas, int i) {
        final int packed = pool.color[i];
        final int baseA = (packed >>> 24) & 0xFF;
        final int a = Math.max(0, Math.min(255, Math.round(pool.alphaAt(i) * baseA)));
        if (a == 0) return;
        final float sz = pool.size[i] * pool.lifeScaleAt(i);
        if (sz <= 0.25f) return;
        final int r = packed & 0xFF;
        final int g = (packed >>> 8) & 0xFF;
        final int b = (packed >>> 16) & 0xFF;

        canvas.save();
        canvas.translate(pool.x[i], pool.y[i]);
        canvas.rotate((float) Math.toDegrees(pool.rotation[i]));

        final byte sh = pool.shape[i];
        if (sh == NvParticlesTables.Values.ParticleShape.CONFETTI) {
            final float tumble = pool.tumbleScaleXAt(i);
            final float shade = 0.72f + 0.28f * tumble;
            fillPaint.setColor(Color.argb(a, Math.round(r * shade), Math.round(g * shade), Math.round(b * shade)));
            final float hw = sz * 0.34f * tumble;
            final float hh = sz * 0.62f;
            canvas.drawRect(-hw, -hh, hw, hh, fillPaint);
        } else if (sh == NvParticlesTables.Values.ParticleShape.CIRCLE) {
            fillPaint.setColor(Color.argb(a, r, g, b));
            final float rad = sz * 0.5f;
            canvas.drawCircle(0.0f, 0.0f, rad, fillPaint);
            if (rad >= 3.0f) {
                fillPaint.setColor(Color.argb(Math.max(1, Math.round(a * 0.45f)), 255, 255, 255));
                canvas.drawCircle(-rad * 0.28f, -rad * 0.28f, rad * 0.25f, fillPaint);
            }
        } else if (sh == NvParticlesTables.Values.ParticleShape.STAR) {
            fillPaint.setColor(Color.argb(a, r, g, b));
            drawStarPath(canvas, 5, sz * 0.62f, sz * 0.62f * 0.42f, (float) (-Math.PI * 0.5));
        } else if (sh == NvParticlesTables.Values.ParticleShape.SPARKLE) {
            fillPaint.setColor(Color.argb(a, r, g, b));
            final float outer = sz * 0.68f;
            final float inner = outer * 0.22f;
            drawStarPath(canvas, 4, outer, inner, 0.0f);
            fillPaint.setColor(Color.argb(Math.max(1, Math.round(a * 0.7f)), 255, 255, 255));
            canvas.drawCircle(0.0f, 0.0f, inner * 0.85f, fillPaint);
        } else {
            strokePaint.setColor(Color.argb(a, r, g, b));
            strokePaint.setStrokeWidth(Math.max(1.5f, sz * 0.18f));
            canvas.drawCircle(0.0f, 0.0f, sz * 0.52f, strokePaint);
        }
        canvas.restore();
    }

    private void drawStarPath(Canvas canvas, int points, float outer, float inner, float startAngle) {
        path.reset();
        final int total = points * 2;
        final float step = (float) (Math.PI / points);
        for (int k = 0; k < total; k++) {
            final float rad = (k % 2 == 0) ? outer : inner;
            final float th = startAngle + k * step;
            final float px = (float) Math.cos(th) * rad;
            final float py = (float) Math.sin(th) * rad;
            if (k == 0) path.moveTo(px, py);
            else path.lineTo(px, py);
        }
        path.close();
        canvas.drawPath(path, fillPaint);
    }
}
