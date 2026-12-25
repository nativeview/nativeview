package io.github.nativeview.android.internal;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Color;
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
import java.util.function.IntConsumer;
import java.util.function.IntUnaryOperator;
import java.util.function.Predicate;

/**
 * Viewport-clipping container and scroll views used by {@link NvSceneRenderer}. Clipping inside
 * {@link View#dispatchDraw} leaves {@link View#getOverlay()} ({@link NvOutlineDrawable}
 * focus rings) unclipped and avoids per-frame {@code getClipBounds} allocations.
 */
public final class NvBoxViews {
    private static final int FALLBACK_RIPPLE_COLOR = 0x20000000;
    private static WeakReference<Resources.Theme> cachedRippleTheme;
    private static ColorStateList cachedRippleColor;
    private static final Set<View> POINTER_NONE_FALLBACK = Collections.newSetFromMap(new WeakHashMap<>());

    public interface PointerEventsTarget { void setPointerEventsNone(boolean none); boolean isPointerEventsNone(); }
    /** {@code shapeBytes}: active {@code Visual::clip_path} {@code nv.res.box_shape} bytes, or {@code null}. */
    public interface ClipShapeTarget { void setClipShape(byte[] shapeBytes, float density); }
    /** {@code box}: the view's box, {@code null} without one; {@code clips}: children end at its padding box. */
    public interface BoxClipTarget { void setBoxClip(NvBoxPainter box, boolean clips); }
    public interface MaskImageTarget { void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask); }
    /** A view that paints its box's borders itself, above its component's paint. */
    public interface BoxBorderTarget { void setBox(NvBoxPainter box); }

    /** Callbacks for user touch scroll drag gestures (used for keyboard dismiss modes). */
    public interface DragCallbacks {
        void onDragBegin();
        void onDragMove(float dyPx);
        void onDragEnd();
    }

    public interface ScrollSettleTarget {
        void setOnUserScrollSettled(Runnable onSettled);
        void setOnFling(IntConsumer onFling);
        default void setFlingSnapTarget(IntUnaryOperator target) {}
        default void setOnNativeScrollIntercepted(Runnable listener) {}
        default void setDragCallbacks(DragCallbacks callbacks) {}
        void cancelUserScrollSettle();
        void notifyUserScrollChanged();
        default boolean isUserScrollActive() { return false; }
    }

    public static boolean isUserScrollActive(View view) {
        if (view instanceof ScrollSettleTarget && ((ScrollSettleTarget) view).isUserScrollActive()) return true;
        if (view instanceof ViewGroup && ((ViewGroup) view).getChildCount() > 0) {
            final View child = ((ViewGroup) view).getChildAt(0);
            if (child instanceof ScrollSettleTarget && ((ScrollSettleTarget) child).isUserScrollActive()) return true;
        }
        return false;
    }

    public static void cancelScrollSettle(View view) {
        if (view instanceof ScrollSettleTarget) ((ScrollSettleTarget) view).cancelUserScrollSettle();
        if (view instanceof ViewGroup && ((ViewGroup) view).getChildCount() > 0) {
            final View child = ((ViewGroup) view).getChildAt(0);
            if (child instanceof ScrollSettleTarget) ((ScrollSettleTarget) child).cancelUserScrollSettle();
        }
    }

    /** {@code Visual::clip_path} ({@code nv.res.box_shape}) paint clip and hit-test of one view. */
    public static final class ClipShapeHelper {
        private final NvBoxContour contour = new NvBoxContour();
        private NvBoxOutline shape;

        public boolean isActive() { return shape != null; }

        public void set(View view, byte[] bytes, float density) {
            final NvBoxOutline next = bytes == null ? null : NvBoxOutline.of(bytes, 0f, false, density, shape);
            if (next == shape) return;
            shape = next;
            if (next != null) view.setWillNotDraw(false);
            view.invalidate();
        }

        public boolean containsTouch(View view, MotionEvent ev) {
            return shape == null || ev.getActionMasked() != MotionEvent.ACTION_DOWN
                    || shape.contains(ev.getX(), ev.getY(), view.getWidth(), view.getHeight());
        }

        public void draw(View view, Canvas c, float ox, float oy, Consumer<Canvas> drawSuper) {
            if (shape == null) { drawSuper.accept(c); return; }
            if (!contour.resolve(shape, 0f, 0f, view.getWidth(), view.getHeight(), 0f)) return;  // clips everything
            drawClipped(contour, c, ox, oy, drawSuper);
        }
    }

    private NvBoxViews() {}

    public static void applyPointerEvents(View view, boolean none) {
        if (view instanceof PointerEventsTarget) { ((PointerEventsTarget) view).setPointerEventsNone(none); return; }
        if (none) POINTER_NONE_FALLBACK.add(view);
        else if (!POINTER_NONE_FALLBACK.isEmpty()) POINTER_NONE_FALLBACK.remove(view);
    }

    static boolean isFallbackPointerEventsNone(View view) {
        return !POINTER_NONE_FALLBACK.isEmpty() && POINTER_NONE_FALLBACK.contains(view);
    }

    public static boolean dispatchPointerNoneGroup(ViewGroup g, MotionEvent ev) {
        if (g.getVisibility() == View.GONE || ev.getActionMasked() != MotionEvent.ACTION_DOWN) return false;
        final float x = ev.getX(), y = ev.getY();
        for (int i = g.getChildCount() - 1; i >= 0; i--) {
            final View c = g.getChildAt(i);
            if (c.getVisibility() == View.GONE) continue;
            if (c.getVisibility() != View.VISIBLE && !(c instanceof BoxFrameLayout)) continue;
            if (c instanceof BoxFrameLayout && ((BoxFrameLayout) c).isBackfaceCulled()) continue;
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

    /**
     * A tap focuses and presses. Android spends the tap that focuses a touch-focusable view on the
     * focus and drops its click, so the view takes focus just before it handles the release.
     */
    public static void focusOnTap(View v, MotionEvent ev) {
        if (ev.getActionMasked() != MotionEvent.ACTION_UP || !v.isClickable() || !v.isEnabled()) return;
        if (!v.isFocusableInTouchMode() || v.isFocused()) return;
        final float x = ev.getX(), y = ev.getY();
        if (x >= 0f && y >= 0f && x < v.getWidth() && y < v.getHeight()) v.requestFocus();
    }

    /** Attaches or updates a reused foreground {@link RippleDrawable} clipped to uniform {@code radiusPx} (RN #58945). */
    public static void syncPressRipple(View view, NvViewStyle.ViewState st, float radiusPx) {
        final float r = Float.isFinite(radiusPx) && radiusPx > 0f ? radiusPx : 0f;
        final int rBits = Float.floatToRawIntBits(r);
        ensurePressRipple(view, st);
        if (st.lastRippleRadiusBits != rBits) { st.rippleMask.setCornerRadius(r); st.lastRippleRadiusBits = rBits; }
    }

    public static void clearPressRipple(View view, NvViewStyle.ViewState st) {
        if (st.hasRipple && st.ripple != null && view.getForeground() == st.ripple) view.setForeground(null);
        st.hasRipple = false;
        skipDrawWhenBare(view, st);
    }

    /** Skips {@link View#draw} of a box that has nothing of its own to draw. */
    static void skipDrawWhenBare(View view, NvViewStyle.ViewState st) {
        if (view instanceof BoxFrameLayout && st.outline == null
                && st.clipPathBytes == null && st.blendMask.mask == null
                && ((BoxFrameLayout) view).backdrop.applied == null
                && view.getBackground() == null && view.getForeground() == null) {
            view.setWillNotDraw(true);
        }
    }

    /** Clips to {@code contour} moved by {@code (ox, oy)}: it stays resolved while its view scrolls. */
    private static void drawClipped(NvBoxContour contour, Canvas c, float ox, float oy, Consumer<Canvas> drawSuper) {
        final int s = c.save();
        c.translate(ox, oy);
        contour.clip(c);
        c.translate(-ox, -oy);
        try { drawSuper.accept(c); } finally { c.restoreToCount(s); }
    }

    /** Draws children clipped to the padding box of {@code box}, or to the viewport without one. */
    static void drawBoxClipped(View v, Canvas c, NvBoxPainter box, NvBoxContour contour, Consumer<Canvas> drawSuper) {
        final float x = v.getScrollX(), y = v.getScrollY(), w = v.getWidth(), h = v.getHeight();
        if (box != null) {
            // Without a padding box, borders cover the box and children draw nothing.
            if (box.resolvePaddingBox(contour, 0f, 0f, w, h)) drawClipped(contour, c, x, y, drawSuper);
            return;
        }
        final int s = c.save();
        c.clipRect(x, y, x + w, y + h);
        try { drawSuper.accept(c); } finally { c.restoreToCount(s); }
    }

    public static class BoxFrameLayout extends FrameLayout implements PointerEventsTarget, ClipShapeTarget, BoxClipTarget, MaskImageTarget {
        private final Consumer<Canvas> superDraw = super::draw;
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final ClipShapeHelper clipHelper = new ClipShapeHelper();
        private final Consumer<Canvas> drawClipped = c -> clipHelper.draw(this, c, 0f, 0f, superDraw);
        private final NvViewBlendMask.MaskHelper maskHelper = new NvViewBlendMask.MaskHelper();
        final NvViewBackdrop.State backdrop = new NvViewBackdrop.State();
        private final NvBoxContour paddingBox = new NvBoxContour();
        private NvBoxPainter box;
        private boolean clipOverflow;
        private boolean pointerEventsNone;
        private boolean backfaceCulled;
        private View touchTarget;
        private boolean touchSelf;
        private OnTouchListener selfTouchListener;

        @SuppressWarnings("this-escape")
        public BoxFrameLayout(Context context) {
            super(context);
            setClipChildren(false);
        }

        @Override
        public void setBoxClip(NvBoxPainter box, boolean clips) {
            if (this.box == box && clipOverflow == clips) return;
            this.box = box;
            clipOverflow = clips;
            invalidate();
        }

        @Override
        public void setClipShape(byte[] shapeBytes, float density) { clipHelper.set(this, shapeBytes, density); }

        public boolean clipsOverflow() { return clipOverflow || clipHelper.isActive(); }

        @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        public void setBackfaceCulled(boolean culled) { backfaceCulled = culled; }
        public boolean isBackfaceCulled() { return backfaceCulled; }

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
                if (getVisibility() == View.GONE || backfaceCulled) return false;
                final float x = ev.getX();
                final float y = ev.getY();
                final boolean inBounds = x >= 0f && y >= 0f && x < getWidth() && y < getHeight();
                final boolean inSelf = inBounds && (box == null || box.outline().contains(x, y, getWidth(), getHeight()));
                if (clipOverflow && !inSelf) return false;
                if (!clipHelper.containsTouch(this, ev)) return false;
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

        @Override
        public boolean onTouchEvent(MotionEvent ev) {
            focusOnTap(this, ev);
            return super.onTouchEvent(ev);
        }

        /**
         * This box never intercepts, and its own dispatch never resets the flag {@code ViewGroup}
         * would remember: remembering it swallows the same request of the next gesture before a
         * scroll view above hears it.
         */
        @Override
        public void requestDisallowInterceptTouchEvent(boolean disallow) {
            if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(disallow);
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
            if (child instanceof BoxFrameLayout && ((BoxFrameLayout) child).isBackfaceCulled()) return false;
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
        public void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask) { maskHelper.set(this, mask); }

        @Override
        public void draw(Canvas c) {
            NvViewBackdrop.draw(this, backdrop, c);
            maskHelper.draw(this, c, 0f, 0f, drawClipped);
        }

        @Override
        protected void onDetachedFromWindow() {
            NvViewBackdrop.detach(backdrop);
            super.onDetachedFromWindow();
        }

        @Override
        protected void dispatchDraw(Canvas c) {
            if (!clipOverflow) {
                super.dispatchDraw(c);
                return;
            }
            drawBoxClipped(this, c, box, paddingBox, superDispatch);
        }
    }

    public static BoxFrameLayout newBoxView(Context context) { return new BoxFrameLayout(context); }

    /**
     * Builds the outer scroll container for {@code axes} and attaches {@code content}, returning
     * {@code [outer, acrossScroller, downScroller]} (scrollers are {@code null} for {@code NONE}).
     */
    public static ViewGroup[] buildScrollViews(
            Context context, NvViewPreallocPool prealloc, int axes, FrameLayout content) {
        final ViewGroup.LayoutParams wrap = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        if (axes == io.github.nativeview.host.generated.NvTables.Values.ScrollAxes.BOTH) {
            final ScrollView outer = prealloc.acquireScroll(context);
            final HorizontalScrollView inner = newHorizontalScrollView(context);
            inner.addView(content, wrap);
            outer.addView(inner, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return new ViewGroup[] { outer, inner, outer };
        }
        if (axes == io.github.nativeview.host.generated.NvTables.Values.ScrollAxes.HORIZONTAL
                || axes == io.github.nativeview.host.generated.NvTables.Values.ScrollAxes.VERTICAL) {
            final ViewGroup outer = axes == io.github.nativeview.host.generated.NvTables.Values.ScrollAxes.HORIZONTAL
                    ? newHorizontalScrollView(context) : prealloc.acquireScroll(context);
            outer.addView(content, wrap);
            return new ViewGroup[] { outer, outer, outer };
        }
        final BoxFrameLayout clipBox = prealloc.acquireBox(context);
        clipBox.setBoxClip(null, true);
        clipBox.addView(content, wrap);
        return new ViewGroup[] { clipBox, null, null };
    }

    static ScrollView newScrollView(Context context) { return new NvBoxScrollViews.NvScrollView(context); }
    static HorizontalScrollView newHorizontalScrollView(Context context) { return new NvBoxScrollViews.NvHorizontalScrollView(context); }
}
