package io.github.nativeview.modules.slider;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.os.Build;
import android.os.Bundle;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewParent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.animation.DecelerateInterpolator;
import android.widget.SeekBar;

import io.github.nativeview.modules.slider.generated.NvSliderPolicy;

/**
 * Thumbless fluid capsule slider {@link View} for {@code SliderStyle::Fluid}: renders a
 * rounded capsule track that smoothly expands on press, stretches with Apple-style rubber-band
 * resistance past bounds (emitting signed {@code STRETCH} events and resetting to {@code 0f} on
 * release/cancel), supports bidirectional {@code neutralValue} fill, evenly spaced tick dots
 * ({@code tickCount >= 2}), vertical &amp; RTL orientations, disabled state, tinting, and TalkBack
 * {@link AccessibilityNodeInfo.RangeInfo} semantics.
 */
final class FluidSliderView extends View {
    interface Listener {
        void onValueChanged(float value);
        void onValueCommitted(float value);
        void onStretchChanged(float stretchDp);
        void onAccessibilityStep(float targetValue);
    }

    private static final long EXPAND_DURATION_MS = 180L;
    private static final long COLLAPSE_DURATION_MS = 220L;

    private final Paint trackPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint tickPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF trackRect = new RectF();
    private final RectF fillRect = new RectF();
    private final Path clipPath = new Path();
    private final float[] spanScratch = new float[2];

    private Listener listener;
    private ValueAnimator expandAnimator;

    private float density = 1f;
    private float value;
    private float min;
    private float max = 100f;
    private float step;
    private boolean vertical;
    private boolean rtl;
    private boolean hasNeutralValue;
    private float neutralValue;
    private int tickCount;
    private boolean snapToTicks;
    private boolean interactive = true;
    private boolean degenerateRange;

    private int fillArgb;
    private int trackArgb;
    private boolean dark;

    private boolean trackingTouch;
    private float activeT;
    private float stretchDp;
    private float lastDispatchedStretchDp;
    private float displayValue;
    private float lastUserValue;
    private boolean hasUserValue;

    FluidSliderView(Context context) {
        super(context);
        trackPaint.setStyle(Paint.Style.FILL);
        fillPaint.setStyle(Paint.Style.FILL);
        tickPaint.setStyle(Paint.Style.FILL);
        setWillNotDraw(false);
        setClickable(true);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
    }

    void setListener(Listener listener) {
        this.listener = listener;
    }

    void update(
            float density,
            float value,
            float min,
            float max,
            float step,
            boolean vertical,
            boolean rtl,
            boolean hasNeutralValue,
            float neutralValue,
            int tickCount,
            boolean snapToTicks,
            boolean interactive,
            boolean degenerateRange,
            int fillArgb,
            int trackArgb,
            boolean dark) {
        this.density = density > 0f && Float.isFinite(density) ? density : 1f;
        this.min = min;
        this.max = max;
        this.step = step;
        this.vertical = vertical;
        this.rtl = rtl;
        this.hasNeutralValue = hasNeutralValue;
        this.neutralValue = neutralValue;
        final boolean wasInteractive = this.interactive;
        this.tickCount = Math.max(0, tickCount);
        this.snapToTicks = snapToTicks;
        this.interactive = interactive;
        this.degenerateRange = degenerateRange;
        this.fillArgb = fillArgb;
        this.trackArgb = trackArgb;
        this.dark = dark;
        this.value = value;
        if ((wasInteractive && !interactive) || (!interactive && (trackingTouch || stretchDp != 0f || activeT != 0f))) {
            cancelExpandAnimator();
            trackingTouch = false;
            activeT = 0f;
            emitStretch(0f);
        }
        if (!trackingTouch) {
            this.displayValue = value;
            this.lastUserValue = value;
            this.hasUserValue = false;
        }
        invalidate();
    }

    void snapToControlledValue() {
        this.displayValue = this.value;
        this.lastUserValue = this.value;
        this.hasUserValue = false;
        invalidate();
    }

    void detach() {
        cancelExpandAnimator();
        trackingTouch = false;
        activeT = 0f;
        emitStretch(0f);
        listener = null;
        stretchDp = 0f;
        lastDispatchedStretchDp = 0f;
    }

    float activeFraction() {
        return activeT;
    }

    float stretchDp() {
        return stretchDp;
    }

    float displayValue() {
        return displayValue;
    }

    boolean isVertical() {
        return vertical;
    }

    boolean isRtl() {
        return rtl;
    }

    int tickCount() {
        return tickCount;
    }

    boolean hasNeutralValue() {
        return hasNeutralValue;
    }

    float neutralValue() {
        return neutralValue;
    }

    private void cancelExpandAnimator() {
        if (expandAnimator != null) {
            expandAnimator.cancel();
            expandAnimator = null;
        }
    }

    private void animateActiveTo(float target, long durationMs) {
        cancelExpandAnimator();
        if (!isAttachedToWindow() || durationMs <= 0L) {
            activeT = target;
            invalidate();
            return;
        }
        final ValueAnimator anim = ValueAnimator.ofFloat(activeT, target);
        anim.setDuration(durationMs);
        anim.setInterpolator(new DecelerateInterpolator());
        anim.addUpdateListener(a -> {
            activeT = (Float) a.getAnimatedValue();
            invalidate();
        });
        expandAnimator = anim;
        anim.start();
    }

    private void emitStretch(float newStretchDp) {
        final float canonical = Math.abs(newStretchDp) < 1e-4f ? 0f : newStretchDp;
        stretchDp = canonical;
        if (canonical != lastDispatchedStretchDp) {
            lastDispatchedStretchDp = canonical;
            if (listener != null) {
                listener.onStretchChanged(canonical);
            }
        }
    }

    private float primarySpanPx() {
        return vertical ? getHeight() : getWidth();
    }

    /**
     * Converts touch coordinates `(x, y)` into logical primary-axis pixel position along
     * `[0, spanPx]` where `0` is `min` and `spanPx` is `max`. Values outside `[0, spanPx]`
     * represent signed overscroll past `min` (`< 0`) or `max` (`> spanPx`).
     */
    private float primaryCoordPx(float x, float y) {
        final float span = primarySpanPx();
        if (vertical) {
            return span - y;
        }
        return rtl ? (span - x) : x;
    }

    private void handlePointer(float x, float y, boolean emitChangeAlways) {
        final float span = primarySpanPx();
        if (span <= 0f) return;
        final float pos = primaryCoordPx(x, y);
        final float overscrollPx;
        if (pos < 0f) {
            overscrollPx = pos;
        } else if (pos > span) {
            overscrollPx = pos - span;
        } else {
            overscrollPx = 0f;
        }
        final float limitDp = SliderModel.defaultFluidStretchLimitDp();
        final float newStretch = SliderModel.rubberBandStretch(overscrollPx / density, limitDp);
        emitStretch(newStretch);

        final float lo = SliderModel.normalizeMin(min, max);
        final float hi = SliderModel.normalizeMax(min, max);
        final float rawFrac = Math.max(0f, Math.min(1f, pos / span));
        final float rawVal = (float) (lo + ((double) hi - (double) lo) * rawFrac);
        final float q = SliderModel.quantizeTicks(rawVal, lo, hi, step, tickCount, snapToTicks);
        final boolean changed = !hasUserValue || Float.compare(q, lastUserValue) != 0;
        displayValue = q;
        lastUserValue = q;
        hasUserValue = true;
        if ((emitChangeAlways || changed) && listener != null) {
            listener.onValueChanged(q);
        }
        invalidate();
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (!interactive || degenerateRange || !isEnabled()) {
            return false;
        }
        final int action = event.getActionMasked();
        switch (action) {
            case MotionEvent.ACTION_DOWN: {
                trackingTouch = true;
                hasUserValue = false;
                final ViewParent parent = getParent();
                if (parent != null) {
                    parent.requestDisallowInterceptTouchEvent(true);
                }
                animateActiveTo(1f, EXPAND_DURATION_MS);
                handlePointer(event.getX(), event.getY(), true);
                return true;
            }
            case MotionEvent.ACTION_MOVE: {
                if (!trackingTouch) return false;
                handlePointer(event.getX(), event.getY(), false);
                return true;
            }
            case MotionEvent.ACTION_UP: {
                if (!trackingTouch) return false;
                trackingTouch = false;
                animateActiveTo(0f, COLLAPSE_DURATION_MS);
                emitStretch(0f);
                final float commitVal = hasUserValue ? lastUserValue : value;
                if (listener != null) {
                    listener.onValueCommitted(commitVal);
                }
                invalidate();
                return true;
            }
            case MotionEvent.ACTION_CANCEL: {
                if (!trackingTouch) return false;
                trackingTouch = false;
                animateActiveTo(0f, COLLAPSE_DURATION_MS);
                emitStretch(0f);
                snapToControlledValue();
                return true;
            }
            default:
                return super.onTouchEvent(event);
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        final float w = getWidth();
        final float h = getHeight();
        if (w <= 0f || h <= 0f) return;

        final float limitDp = SliderModel.defaultFluidStretchLimitDp();
        final float stretchRatio = limitDp > 0f ? (stretchDp / limitDp) : 0f;
        final float thickDp = SliderModel.fluidTrackThickness(
                SliderModel.defaultFluidRestThicknessDp(),
                SliderModel.defaultFluidExpandedThicknessDp(),
                activeT,
                stretchRatio);
        final float maxCrossPx = vertical ? w : h;
        final float thickPx = Math.min(maxCrossPx, thickDp * density);
        if (thickPx <= 0f) return;
        final float radius = thickPx * 0.5f;
        final float stretchPx = stretchDp * density;

        if (vertical) {
            final float cx = w * 0.5f;
            final float left = cx - radius;
            final float right = cx + radius;
            float top = 0f;
            float bottom = h;
            if (stretchPx > 0f) {
                top -= stretchPx;
            } else if (stretchPx < 0f) {
                bottom -= stretchPx;
            }
            trackRect.set(left, top, right, bottom);
        } else {
            final float cy = h * 0.5f;
            final float top = cy - radius;
            final float bottom = cy + radius;
            float left = 0f;
            float right = w;
            if (rtl) {
                if (stretchPx > 0f) {
                    left -= stretchPx;
                } else if (stretchPx < 0f) {
                    right -= stretchPx;
                }
            } else {
                if (stretchPx > 0f) {
                    right += stretchPx;
                } else if (stretchPx < 0f) {
                    left += stretchPx;
                }
            }
            trackRect.set(left, top, right, bottom);
        }

        // Draw inactive capsule track.
        trackPaint.setColor(trackArgb);
        canvas.drawRoundRect(trackRect, radius, radius, trackPaint);

        // Compute active fill span (unidirectional or bidirectional from neutralValue).
        final float frac = SliderModel.fraction(displayValue, min, max);
        final Float neutralFrac = SliderModel.neutralFraction(hasNeutralValue, neutralValue, min, max);
        SliderModel.fillSpan(frac, neutralFrac, spanScratch);
        final float spanStart = spanScratch[0];
        final float spanEnd = spanScratch[1];

        // Clip to the capsule silhouette so the active fill inherits rounded outer caps cleanly.
        clipPath.reset();
        clipPath.addRoundRect(trackRect, radius, radius, Path.Direction.CW);
        canvas.save();
        canvas.clipPath(clipPath);
        try {
            if (spanEnd > spanStart) {
                if (vertical) {
                    final float trackLen = trackRect.height();
                    final float fTop = trackRect.bottom - trackLen * spanEnd;
                    final float fBot = trackRect.bottom - trackLen * spanStart;
                    fillRect.set(trackRect.left, fTop, trackRect.right, fBot);
                } else {
                    final float trackLen = trackRect.width();
                    final float fLeft;
                    final float fRight;
                    if (rtl) {
                        fLeft = trackRect.right - trackLen * spanEnd;
                        fRight = trackRect.right - trackLen * spanStart;
                    } else {
                        fLeft = trackRect.left + trackLen * spanStart;
                        fRight = trackRect.left + trackLen * spanEnd;
                    }
                    fillRect.set(fLeft, trackRect.top, fRight, trackRect.bottom);
                }
                fillPaint.setColor(fillArgb);
                canvas.drawRect(fillRect, fillPaint);
            }

            // Draw evenly spaced tick dots when tickCount >= 2 (capped to SLIDER_MAX_RENDERED_TICKS).
            final int renderedTicks = Math.min(tickCount, NvSliderPolicy.SLIDER_MAX_RENDERED_TICKS);
            if (renderedTicks >= 2) {
                final float tickR = Math.min(radius * 0.6f, SliderModel.defaultTickDiameterDp() * density * 0.5f);
                if (tickR >= 0.5f) {
                    final float inset = Math.max(radius, tickR + density);
                    final int onFillColor = Color.argb(180, 255, 255, 255);
                    final boolean useLightTrackTicks = useLightTicksForTrack(trackArgb, dark);
                    final int onTrackColor = useLightTrackTicks
                            ? Color.argb(140, 255, 255, 255)
                            : Color.argb(120, 71, 85, 105);
                    if (vertical) {
                        final float cx = trackRect.centerX();
                        final float usable = Math.max(0f, trackRect.height() - inset * 2f);
                        for (int i = 0; i < renderedTicks; i++) {
                            final float tf = SliderModel.tickFraction(i, renderedTicks);
                            final float cy = trackRect.bottom - inset - usable * tf;
                            final boolean insideFill = tf >= spanStart && tf <= spanEnd && spanEnd > spanStart;
                            tickPaint.setColor(insideFill ? onFillColor : onTrackColor);
                            canvas.drawCircle(cx, cy, tickR, tickPaint);
                        }
                    } else {
                        final float cy = trackRect.centerY();
                        final float usable = Math.max(0f, trackRect.width() - inset * 2f);
                        for (int i = 0; i < renderedTicks; i++) {
                            final float tf = SliderModel.tickFraction(i, renderedTicks);
                            final float cx = rtl
                                    ? (trackRect.right - inset - usable * tf)
                                    : (trackRect.left + inset + usable * tf);
                            final boolean insideFill = tf >= spanStart && tf <= spanEnd && spanEnd > spanStart;
                            tickPaint.setColor(insideFill ? onFillColor : onTrackColor);
                            canvas.drawCircle(cx, cy, tickR, tickPaint);
                        }
                    }
                }
            }
        } finally {
            canvas.restore();
        }
    }

    @Override
    public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        info.setClassName(SeekBar.class.getName());
        final float lo = SliderModel.normalizeMin(min, max);
        final float hi = SliderModel.normalizeMax(min, max);
        final float current = degenerateRange
                ? lo
                : SliderModel.quantizeTicks(displayValue, lo, hi, step, tickCount, snapToTicks);
        info.setRangeInfo(buildRangeInfo(lo, hi, current));
        info.setEnabled(interactive && !degenerateRange);
        if (interactive && !degenerateRange) {
            if (current < hi) {
                info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
            }
            if (current > lo) {
                info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
            }
            if (Build.VERSION.SDK_INT >= 24) {
                info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS);
            }
        }
    }

    @Override
    public boolean performAccessibilityAction(int action, Bundle arguments) {
        if (!interactive || degenerateRange || !isEnabled()) {
            return super.performAccessibilityAction(action, arguments);
        }
        final float lo = SliderModel.normalizeMin(min, max);
        final float hi = SliderModel.normalizeMax(min, max);
        final float span = hi - lo;
        if (span <= 0f) return super.performAccessibilityAction(action, arguments);

        final float delta;
        if (snapToTicks && tickCount >= 2) {
            delta = span / (tickCount - 1);
        } else if (Float.isFinite(step) && step > 0f) {
            delta = step;
        } else {
            delta = span / 10f;
        }

        final float target;
        if (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) {
            target = SliderModel.quantizeTicks(displayValue + delta, lo, hi, step, tickCount, snapToTicks);
        } else if (action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) {
            target = SliderModel.quantizeTicks(displayValue - delta, lo, hi, step, tickCount, snapToTicks);
        } else if (Build.VERSION.SDK_INT >= 24
                && action == AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.getId()
                && arguments != null
                && arguments.containsKey(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE)) {
            final float argVal = arguments.getFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE);
            target = SliderModel.quantizeTicks(argVal, lo, hi, step, tickCount, snapToTicks);
        } else {
            return super.performAccessibilityAction(action, arguments);
        }

        if (listener != null) {
            listener.onAccessibilityStep(target);
        }
        return true;
    }

    @SuppressWarnings("deprecation")
    private static AccessibilityNodeInfo.RangeInfo buildRangeInfo(float min, float max, float current) {
        if (Build.VERSION.SDK_INT >= 30) {
            return new AccessibilityNodeInfo.RangeInfo(
                    AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_FLOAT, min, max, current);
        }
        return AccessibilityNodeInfo.RangeInfo.obtain(
                AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_FLOAT, min, max, current);
    }

    private static boolean useLightTicksForTrack(int argb, boolean dark) {
        final int alpha = Color.alpha(argb);
        if (alpha < 128) {
            return dark;
        }
        final float luma = 0.299f * Color.red(argb) + 0.587f * Color.green(argb) + 0.114f * Color.blue(argb);
        return luma < 140f;
    }

    int trackArgb() {
        return trackArgb;
    }

    @Override
    protected void onDetachedFromWindow() {
        cancelExpandAnimator();
        trackingTouch = false;
        activeT = 0f;
        emitStretch(0f);
        super.onDetachedFromWindow();
    }
}
