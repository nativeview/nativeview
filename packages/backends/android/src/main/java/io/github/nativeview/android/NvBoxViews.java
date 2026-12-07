package io.github.nativeview.android;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Looper;
import android.os.MessageQueue;
import android.util.TypedValue;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ScrollView;
import android.widget.TextView;

import io.github.nativeview.host.ClipGeometry;
import io.github.nativeview.host.IdlePreallocPlanner;
import io.github.nativeview.host.IdlePreallocPlanner.Kind;
import io.github.nativeview.host.IdlePreallocPlanner.PreallocBudget;
import io.github.nativeview.host.IdlePreallocPlanner.ViewPool;

import java.lang.ref.WeakReference;
import java.util.Collections;
import java.util.Set;
import java.util.WeakHashMap;
import java.util.function.Consumer;
import java.util.function.LongSupplier;

/**
 * Viewport-clipping container and scroll views used by {@link NvSceneRenderer}. Clipping inside
 * {@link View#dispatchDraw} leaves {@link View#getOverlay()} ({@link NvViewStyle.OutlineDrawable}
 * focus rings) unclipped and avoids per-frame {@code getClipBounds} allocations.
 */
final class NvBoxViews {
    private static final int FALLBACK_RIPPLE_COLOR = 0x20000000;
    private static WeakReference<Resources.Theme> cachedRippleTheme;
    private static ColorStateList cachedRippleColor;
    private static final Set<View> POINTER_NONE_FALLBACK = Collections.newSetFromMap(new WeakHashMap<>());

    interface PointerEventsTarget {
        void setPointerEventsNone(boolean none);
        boolean isPointerEventsNone();
    }

    private NvBoxViews() {}

    static void applyPointerEvents(View view, boolean none) {
        if (view instanceof PointerEventsTarget) { ((PointerEventsTarget) view).setPointerEventsNone(none); return; }
        if (none) POINTER_NONE_FALLBACK.add(view);
        else if (!POINTER_NONE_FALLBACK.isEmpty()) POINTER_NONE_FALLBACK.remove(view);
    }

    static boolean isFallbackPointerEventsNone(View view) {
        return !POINTER_NONE_FALLBACK.isEmpty() && POINTER_NONE_FALLBACK.contains(view);
    }

    static boolean dispatchPointerNoneGroup(ViewGroup g, MotionEvent ev) {
        if (g.getVisibility() == View.GONE || ev.getActionMasked() != MotionEvent.ACTION_DOWN) return false;
        final float x = ev.getX(), y = ev.getY();
        for (int i = g.getChildCount() - 1; i >= 0; i--) {
            final View c = g.getChildAt(i);
            if (c.getVisibility() == View.GONE) continue;
            if (c.getVisibility() != View.VISIBLE && !(c instanceof BoxFrameLayout)) continue;
            final float ox = g.getScrollX() - c.getLeft() - c.getTranslationX();
            final float oy = g.getScrollY() - c.getTop() - c.getTranslationY();
            final float cx = x + ox, cy = y + oy;
            if (cx < 0f || cy < 0f || cx >= c.getWidth() || cy >= c.getHeight()) continue;
            if (!(c instanceof BoxFrameLayout) && isFallbackPointerEventsNone(c)) continue;
            ev.offsetLocation(ox, oy);
            try { if (c.dispatchTouchEvent(ev)) return true; } finally { ev.offsetLocation(-ox, -oy); }
        }
        return false;
    }

    private static ColorStateList resolvePressRippleColor(Context context) {
        final Resources.Theme theme = context != null ? context.getTheme() : null;
        if (theme != null && cachedRippleTheme != null && cachedRippleTheme.get() == theme && cachedRippleColor != null) {
            return cachedRippleColor;
        }
        ColorStateList list = null;
        if (theme != null) {
            final TypedValue tv = new TypedValue();
            if (theme.resolveAttribute(android.R.attr.colorControlHighlight, tv, true)) {
                if (tv.type >= TypedValue.TYPE_FIRST_COLOR_INT && tv.type <= TypedValue.TYPE_LAST_COLOR_INT && (tv.data >>> 24) != 0) {
                    list = ColorStateList.valueOf(tv.data);
                } else if (tv.resourceId != 0) {
                    try { list = context.getColorStateList(tv.resourceId); } catch (RuntimeException ignored) {}
                }
            }
        }
        if (list == null) list = ColorStateList.valueOf(FALLBACK_RIPPLE_COLOR);
        if (theme != null) { cachedRippleTheme = new WeakReference<>(theme); cachedRippleColor = list; }
        return list;
    }

    private static void ensurePressRipple(View view, NvViewStyle.ViewState st) {
        if (st.ripple == null) {
            st.rippleMask = new GradientDrawable();
            st.rippleMask.setShape(GradientDrawable.RECTANGLE);
            st.rippleMask.setColor(Color.WHITE);
            st.ripple = new RippleDrawable(resolvePressRippleColor(view.getContext()), null, st.rippleMask);
            st.lastRippleRadiusBits = Integer.MIN_VALUE;
        }
        if (!st.hasRipple || view.getForeground() != st.ripple) {
            view.setForeground(st.ripple);
            if (view instanceof BoxFrameLayout) view.setWillNotDraw(false);
            st.hasRipple = true;
        }
    }

    /** Attaches or updates a reused foreground {@link RippleDrawable} clipped to uniform {@code radiusPx} (RN #58945). */
    static void syncPressRipple(View view, NvViewStyle.ViewState st, float radiusPx) {
        final float r = Float.isFinite(radiusPx) && radiusPx > 0f ? radiusPx : 0f;
        final int rBits = Float.floatToRawIntBits(r);
        ensurePressRipple(view, st);
        if (st.lastRippleRadiusBits != rBits) { st.rippleMask.setCornerRadius(r); st.lastRippleRadiusBits = rBits; }
    }

    static void clearPressRipple(View view, NvViewStyle.ViewState st) {
        if (st.hasRipple && st.ripple != null && view.getForeground() == st.ripple) view.setForeground(null);
        st.hasRipple = false;
        if (view instanceof BoxFrameLayout && st.outline == null && view.getBackground() == null && view.getForeground() == null) {
            view.setWillNotDraw(true);
        }
    }

    private static void drawViewportClipped(View v, Canvas c, Consumer<Canvas> drawSuper) {
        final int s = c.save();
        c.clipRect(v.getScrollX(), v.getScrollY(), v.getScrollX() + v.getWidth(), v.getScrollY() + v.getHeight());
        try { drawSuper.accept(c); } finally { c.restoreToCount(s); }
    }

    static void buildRRectPath(Path out, RectF scratch, float x, float y, float w, float h, float r, boolean continuous) {
        out.rewind();
        if (continuous && r > 0f) {
            ClipGeometry.emitContinuousRRect(x, y, w, h, r, new ClipGeometry.PathSink() {
                @Override public void moveTo(float px, float py) { out.moveTo(px, py); }
                @Override public void lineTo(float px, float py) { out.lineTo(px, py); }
                @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float px, float py) { out.cubicTo(c1x, c1y, c2x, c2y, px, py); }
                @Override public void close() { out.close(); }
            });
        } else if (r > 0f) {
            scratch.set(x, y, x + w, y + h);
            out.addRoundRect(scratch, r, r, Path.Direction.CW);
        } else {
            scratch.set(x, y, x + w, y + h);
            out.addRect(scratch, Path.Direction.CW);
        }
    }

    static void buildClipShapePath(Path out, RectF scratch, ClipGeometry.ClipShape s, float ox, float oy, float w, float h, float density) {
        out.rewind();
        if (s == null || !s.isActive() || !(w > 0f) || !(h > 0f)) return;
        switch (s.kind) {
            case ClipGeometry.ClipShape.KIND_INSET: {
                final float l = ox + s.d * density, t = oy + s.a * density, r = ox + w - s.b * density, b = oy + h - s.c * density;
                if (!(r > l) || !(b > t)) return;
                scratch.set(l, t, r, b);
                final float cr = Math.min(Math.max(0f, s.radius * density), Math.min(r - l, b - t) * 0.5f);
                if (cr > 0f) out.addRoundRect(scratch, cr, cr, Path.Direction.CW);
                else out.addRect(scratch, Path.Direction.CW);
                break;
            }
            case ClipGeometry.ClipShape.KIND_CIRCLE: {
                final float rad = ClipGeometry.ClipShape.resolveCircleRadiusPx(s.c, w, h);
                if (rad > 0f) out.addCircle(ox + s.a * w, oy + s.b * h, rad, Path.Direction.CW);
                break;
            }
            case ClipGeometry.ClipShape.KIND_ELLIPSE: {
                final float rx = Math.max(0f, s.c * w), ry = Math.max(0f, s.d * h);
                if (rx > 0f && ry > 0f) {
                    final float cx = ox + s.a * w, cy = oy + s.b * h;
                    scratch.set(cx - rx, cy - ry, cx + rx, cy + ry);
                    out.addOval(scratch, Path.Direction.CW);
                }
                break;
            }
            case ClipGeometry.ClipShape.KIND_POLYGON: {
                final float[] pts = s.points;
                if (pts != null && pts.length >= 6) {
                    out.moveTo(ox + pts[0] * w, oy + pts[1] * h);
                    for (int i = 2; i < pts.length; i += 2) out.lineTo(ox + pts[i] * w, oy + pts[i + 1] * h);
                    out.close();
                }
                break;
            }
            default: break;
        }
    }

    static class BoxFrameLayout extends FrameLayout implements PointerEventsTarget {
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private Path clipPath;
        private Path shapeClipPath;
        private RectF clipRect;
        private boolean clipOverflow;
        private boolean continuousCorners;
        private ClipGeometry.ClipShape clipShape;
        private boolean pointerEventsNone;
        private float clipRadiusPx;
        private float clipBorderPx;
        private boolean clipPathValid;
        private boolean shapeClipValid;
        private float cachedSx, cachedSy, cachedW, cachedH, cachedRadius, cachedBorder;
        private float shapeW, shapeH;
        private View touchTarget;
        private boolean touchSelf;
        private OnTouchListener selfTouchListener;

        BoxFrameLayout(Context context) {
            super(context);
            setClipChildren(false);
        }

        void setClipOverflow(boolean clip) { setClipOverflow(clip, 0f, 0f, false); }

        void setClipOverflow(boolean clip, float radiusPx, float borderPx) { setClipOverflow(clip, radiusPx, borderPx, false); }

        void setClipOverflow(boolean clip, float radiusPx, float borderPx, boolean continuous) {
            final float r = clip && radiusPx > 0f ? radiusPx : 0f;
            final float b = clip && borderPx > 0f ? borderPx : 0f;
            if (clipOverflow != clip || clipRadiusPx != r || clipBorderPx != b || continuousCorners != continuous) {
                clipOverflow = clip;
                clipRadiusPx = r;
                clipBorderPx = b;
                continuousCorners = continuous;
                clipPathValid = false;
                invalidate();
            }
        }

        void setClipShape(ClipGeometry.ClipShape shape) {
            final ClipGeometry.ClipShape next = shape != null && shape.isActive() ? shape : null;
            if ((clipShape == null && next == null) || (clipShape != null && clipShape.equals(next))) return;
            clipShape = next;
            shapeClipValid = false;
            if (next != null) setWillNotDraw(false);
            invalidate();
        }

        boolean clipsOverflow() { return clipOverflow || clipShape != null; }

        @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }

        @Override
        public void setOnTouchListener(OnTouchListener l) {
            selfTouchListener = l;
            super.setOnTouchListener(l);
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent ev) {
            if (!onFilterTouchEventForSecurity(ev)) return false;
            final int action = ev.getActionMasked();
            if (action == MotionEvent.ACTION_DOWN) {
                touchTarget = null;
                touchSelf = false;
                if (getVisibility() == View.GONE) return false;
                final float x = ev.getX();
                final float y = ev.getY();
                final boolean inSelf = x >= 0f && y >= 0f && x < getWidth() && y < getHeight();
                if (clipOverflow && !inSelf) return false;
                if (dispatchDownToChildren(ev, x, y)) return true;
                if (!inSelf || pointerEventsNone || getVisibility() != View.VISIBLE) return false;
                final boolean handled = dispatchToSelf(ev);
                touchSelf = handled;
                return handled;
            }
            if (touchTarget != null) {
                final View target = touchTarget;
                if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                    touchTarget = null;
                }
                if (target.getParent() != this) {
                    touchTarget = null;
                    return false;
                }
                return dispatchToChild(target, ev,
                        getScrollX() - target.getLeft() - target.getTranslationX(),
                        getScrollY() - target.getTop() - target.getTranslationY());
            }
            if (touchSelf) {
                if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                    touchSelf = false;
                }
                return dispatchToSelf(ev);
            }
            return false;
        }

        private boolean dispatchToSelf(MotionEvent ev) {
            return (selfTouchListener != null && isEnabled() && selfTouchListener.onTouch(this, ev))
                    || onTouchEvent(ev);
        }

        private boolean dispatchDownToChildren(MotionEvent ev, float x, float y) {
            final int count = getChildCount();
            if (count == 0) return false;
            boolean customZ = false;
            for (int i = 0; i < count; i++) {
                if (getChildAt(i).getZ() != 0f) { customZ = true; break; }
            }
            if (!customZ) {
                for (int i = count - 1; i >= 0; i--) {
                    if (tryDispatchDownToChild(getChildAt(i), ev, x, y)) return true;
                }
                return false;
            }
            float ceilingZ = Float.POSITIVE_INFINITY;
            int ceilingIdx = count;
            for (int step = 0; step < count; step++) {
                float bestZ = Float.NEGATIVE_INFINITY;
                int bestIdx = -1;
                for (int i = count - 1; i >= 0; i--) {
                    final float z = getChildAt(i).getZ();
                    if (z > ceilingZ || (z == ceilingZ && i >= ceilingIdx)) continue;
                    if (z > bestZ) { bestZ = z; bestIdx = i; }
                }
                if (bestIdx < 0) break;
                ceilingZ = bestZ;
                ceilingIdx = bestIdx;
                if (tryDispatchDownToChild(getChildAt(bestIdx), ev, x, y)) return true;
            }
            return false;
        }

        private boolean tryDispatchDownToChild(View child, MotionEvent ev, float x, float y) {
            final int vis = child.getVisibility();
            if (vis == View.GONE || (vis != View.VISIBLE && !(child instanceof BoxFrameLayout))) return false;
            if (!(child instanceof BoxFrameLayout) && isFallbackPointerEventsNone(child)) return false;
            final float ox = getScrollX() - child.getLeft() - child.getTranslationX();
            final float oy = getScrollY() - child.getTop() - child.getTranslationY();
            final float cx = x + ox;
            final float cy = y + oy;
            final boolean inChild = cx >= 0f && cy >= 0f && cx < child.getWidth() && cy < child.getHeight();
            final boolean unclipped = child instanceof BoxFrameLayout && !((BoxFrameLayout) child).clipsOverflow();
            if (!inChild && !unclipped) return false;
            if (dispatchToChild(child, ev, ox, oy)) {
                touchTarget = child;
                return true;
            }
            return false;
        }

        private static boolean dispatchToChild(View child, MotionEvent ev, float ox, float oy) {
            ev.offsetLocation(ox, oy);
            try { return child.dispatchTouchEvent(ev); } finally { ev.offsetLocation(-ox, -oy); }
        }

        @Override
        public void draw(Canvas c) {
            if (clipShape == null) {
                super.draw(c);
                return;
            }
            final float w = getWidth(), h = getHeight();
            if (!shapeClipValid || shapeClipPath == null || shapeW != w || shapeH != h) {
                if (shapeClipPath == null) shapeClipPath = new Path();
                if (clipRect == null) clipRect = new RectF();
                buildClipShapePath(shapeClipPath, clipRect, clipShape, 0f, 0f, w, h, getResources().getDisplayMetrics().density);
                shapeW = w; shapeH = h; shapeClipValid = true;
            }
            final int s = c.save();
            c.clipPath(shapeClipPath);
            try { super.draw(c); } finally { c.restoreToCount(s); }
        }

        @Override
        protected void dispatchDraw(Canvas c) {
            if (!clipOverflow) {
                super.dispatchDraw(c);
                return;
            }
            final float sx = getScrollX();
            final float sy = getScrollY();
            final float w = getWidth();
            final float h = getHeight();
            final float inset = Math.min(clipBorderPx, Math.min(w, h) * 0.5f);
            final float left = sx + inset;
            final float top = sy + inset;
            final float right = sx + w - inset;
            final float bottom = sy + h - inset;
            final float innerR = Math.max(0f, Math.min(clipRadiusPx - inset, Math.min(right - left, bottom - top) * 0.5f));
            if (innerR <= 0f) {
                final int s = c.save();
                c.clipRect(left, top, right, bottom);
                try { super.dispatchDraw(c); } finally { c.restoreToCount(s); }
                return;
            }
            if (!clipPathValid || clipPath == null
                    || cachedSx != sx || cachedSy != sy || cachedW != w || cachedH != h
                    || cachedRadius != clipRadiusPx || cachedBorder != clipBorderPx) {
                if (clipPath == null) {
                    clipPath = new Path();
                    clipRect = new RectF();
                }
                buildRRectPath(clipPath, clipRect, left, top, right - left, bottom - top, innerR, continuousCorners);
                cachedSx = sx; cachedSy = sy; cachedW = w; cachedH = h;
                cachedRadius = clipRadiusPx; cachedBorder = clipBorderPx;
                clipPathValid = true;
            }
            final int s = c.save();
            c.clipPath(clipPath);
            try { super.dispatchDraw(c); } finally { c.restoreToCount(s); }
        }
    }

    static BoxFrameLayout newBoxView(Context context) { return new BoxFrameLayout(context); }

    private static final class NvScrollView extends ScrollView implements PointerEventsTarget {
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private boolean pointerEventsNone;
        NvScrollView(Context c) { super(c); }
        @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        @Override public boolean dispatchTouchEvent(MotionEvent ev) {
            return pointerEventsNone ? dispatchPointerNoneGroup(this, ev) : super.dispatchTouchEvent(ev);
        }
        @Override protected void dispatchDraw(Canvas c) { drawViewportClipped(this, c, superDispatch); }
    }

    private static final class NvHorizontalScrollView extends HorizontalScrollView implements PointerEventsTarget {
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private boolean pointerEventsNone;
        NvHorizontalScrollView(Context c) { super(c); }
        @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        @Override public boolean dispatchTouchEvent(MotionEvent ev) {
            return pointerEventsNone ? dispatchPointerNoneGroup(this, ev) : super.dispatchTouchEvent(ev);
        }
        @Override protected void dispatchDraw(Canvas c) { drawViewportClipped(this, c, superDispatch); }
    }

    static ScrollView newScrollView(Context context) { return new NvScrollView(context); }
    static HorizontalScrollView newHorizontalScrollView(Context context) { return new NvHorizontalScrollView(context); }

    /**
     * Thin Android glue over {@link IdlePreallocPlanner.ViewPool} preallocating pristine
     * {@link BoxFrameLayout}, {@link NvTextView}, and {@link ScrollView} instances during
     * {@link MessageQueue.IdleHandler} inter-frame slack, draining on detach/trim/destroy.
     */
    static final class PreallocPool {
        private Context context;
        private final ViewPool<View> pool;
        private final LongSupplier clockNs;
        private long frameBudgetNs = NvAndroidFrameScheduler.DEFAULT_FRAME_BUDGET_NANOS;
        private long lastFrameStartNs;
        private boolean idleRegistered;
        private boolean closed;
        private int poolHits;
        private int poolMisses;
        private final MessageQueue.IdleHandler idleHandler = this::onIdle;

        PreallocPool(Context context) { this(context, PreallocBudget.defaults(), System::nanoTime); }

        PreallocPool(Context context, PreallocBudget budget, LongSupplier clockNs) {
            this.context = context;
            this.pool = new ViewPool<>(budget);
            this.clockNs = clockNs != null ? clockNs : System::nanoTime;
        }

        void setFrameBudgetNs(long budgetNs) { if (budgetNs > 0L) frameBudgetNs = budgetNs; }
        void onFrameStart() { lastFrameStartNs = clockNs.getAsLong(); }

        void scheduleIfNeeded() {
            if (closed || context == null || idleRegistered || !pool.needsPrealloc()) return;
            final MessageQueue queue = mainQueue();
            if (queue == null) return;
            idleRegistered = true;
            queue.addIdleHandler(idleHandler);
        }

        int runIdleSlice() {
            if (closed || context == null) return 0;
            final long now = clockNs.getAsLong();
            final long origin = (lastFrameStartNs > 0L && now >= lastFrameStartNs
                    && (now - lastFrameStartNs) < frameBudgetNs) ? lastFrameStartNs : now;
            return pool.runIdleSlice(frameBudgetNs, clockNs, this::createPristine, origin);
        }

        BoxFrameLayout acquireBox() {
            final View hit = pool.acquire(Kind.CONTAINER);
            if (hit instanceof BoxFrameLayout) { poolHits++; return (BoxFrameLayout) hit; }
            poolMisses++;
            return newBoxView(context);
        }

        TextView acquireText() {
            final View hit = pool.acquire(Kind.TEXT);
            if (hit instanceof TextView) { poolHits++; return (TextView) hit; }
            poolMisses++;
            return NvViewStyle.createTextView(context);
        }

        ScrollView acquireScroll() {
            final View hit = pool.acquire(Kind.SCROLL);
            if (hit instanceof ScrollView) { poolHits++; return (ScrollView) hit; }
            poolMisses++;
            return newScrollView(context);
        }

        int drain() { removeIdleHandler(); return pool.drain(); }
        int onMemoryPressure() { removeIdleHandler(); return pool.onTrimMemory(); }
        void onDetach() { removeIdleHandler(); pool.drain(); }

        void resumeAfterMemoryPressure() {
            if (closed || context == null) return;
            pool.resume();
            scheduleIfNeeded();
        }

        void destroy() {
            closed = true;
            removeIdleHandler();
            pool.onTrimMemory();
            context = null;
        }

        int totalPooled() { return pool.totalSize(); }
        int pooledCount(Kind kind) { return pool.size(kind); }
        int poolHits() { return poolHits; }
        int poolMisses() { return poolMisses; }
        void resetStats() { poolHits = 0; poolMisses = 0; }
        boolean isIdleRegistered() { return idleRegistered; }
        boolean hasContext() { return context != null; }
        IdlePreallocPlanner planner() { return pool.planner(); }

        private boolean onIdle() {
            idleRegistered = false;
            if (closed || context == null || !pool.needsPrealloc()) return false;
            runIdleSlice();
            if (!closed && context != null && pool.needsPrealloc()) {
                idleRegistered = true;
                return true;
            }
            return false;
        }

        private View createPristine(Kind kind) {
            if (context == null) return null;
            switch (kind) {
                case CONTAINER: return newBoxView(context);
                case TEXT: return NvViewStyle.createTextView(context);
                case SCROLL: return newScrollView(context);
                default: return null;
            }
        }

        private void removeIdleHandler() {
            if (!idleRegistered) return;
            idleRegistered = false;
            final MessageQueue queue = mainQueue();
            if (queue != null) queue.removeIdleHandler(idleHandler);
        }

        private static MessageQueue mainQueue() {
            final Looper main = Looper.getMainLooper();
            return main != null ? main.getQueue() : null;
        }
    }
}
