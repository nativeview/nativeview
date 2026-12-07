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
import android.util.TypedValue;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ScrollView;

import java.lang.ref.WeakReference;
import java.util.Collections;
import java.util.Set;
import java.util.WeakHashMap;
import java.util.function.Consumer;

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

    static class BoxFrameLayout extends FrameLayout implements PointerEventsTarget {
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private Path clipPath;
        private RectF clipRect;
        private boolean clipOverflow;
        private boolean pointerEventsNone;
        private float clipRadiusPx;
        private float clipBorderPx;
        private boolean clipPathValid;
        private float cachedSx, cachedSy, cachedW, cachedH, cachedRadius, cachedBorder;
        private View touchTarget;
        private boolean touchSelf;
        private OnTouchListener selfTouchListener;

        BoxFrameLayout(Context context) {
            super(context);
            setClipChildren(false);
        }

        void setClipOverflow(boolean clip) { setClipOverflow(clip, 0f, 0f); }

        void setClipOverflow(boolean clip, float radiusPx, float borderPx) {
            final float r = clip && radiusPx > 0f ? radiusPx : 0f;
            final float b = clip && borderPx > 0f ? borderPx : 0f;
            if (clipOverflow != clip || clipRadiusPx != r || clipBorderPx != b) {
                clipOverflow = clip;
                clipRadiusPx = r;
                clipBorderPx = b;
                clipPathValid = false;
                invalidate();
            }
        }

        boolean clipsOverflow() { return clipOverflow; }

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
                clipRect.set(left, top, right, bottom);
                clipPath.rewind();
                clipPath.addRoundRect(clipRect, innerR, innerR, Path.Direction.CW);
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
}
