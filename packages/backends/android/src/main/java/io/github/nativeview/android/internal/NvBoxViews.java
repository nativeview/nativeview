package io.github.nativeview.android.internal;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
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
    private static final int RIPPLE_ON_LIGHT = 0x20000000, RIPPLE_ON_DARK = 0x33FFFFFF;
    private static WeakReference<Resources.Theme> cachedRippleTheme;
    private static boolean cachedRippleIsDark;
    private static ColorStateList cachedRippleColor;
    private static final Set<View> POINTER_NONE_FALLBACK = Collections.newSetFromMap(new WeakHashMap<>());

    public interface PointerEventsTarget { void setPointerEventsNone(boolean none); boolean isPointerEventsNone(); }
    /** {@code shapeBytes}: active {@code Visual::clip_path} {@code nv.res.box_shape} bytes, or {@code null}. */
    public interface ClipShapeTarget { void setClipShape(byte[] shapeBytes, float density); }
    /** {@code box}: the view's box, {@code null} without one; {@code clips}: children end at its padding box. */
    public interface BoxClipTarget { void setBoxClip(NvBoxPainter box, boolean clips); }
    public interface MaskImageTarget {
        void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask);
        default void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask, float density) { setMaskImage(mask); }
    }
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
        boolean isUserScrollActive();
        /** Shows offset {@code (x, y)} px. A fling goes on from there. */
        void moveTo(int x, int y);
        void stopFling();
    }

    /** The scroller itself, and the one in it if a container scrolls along both axes. */
    private static ScrollSettleTarget scroller(View view, boolean isInner) {
        final View at = !isInner ? view
                : view instanceof ViewGroup && ((ViewGroup) view).getChildCount() > 0 ? ((ViewGroup) view).getChildAt(0) : null;
        return at instanceof ScrollSettleTarget ? (ScrollSettleTarget) at : null;
    }

    public static boolean isUserScrollActive(View view) {
        final ScrollSettleTarget outer = scroller(view, false), inner = scroller(view, true);
        return (outer != null && outer.isUserScrollActive()) || (inner != null && inner.isUserScrollActive());
    }

    /** Ends what people did, because the app asked for another place: a fling goes no further, and nothing snaps after it. */
    public static void endUserScroll(View view) {
        end(scroller(view, false));
        end(scroller(view, true));
    }

    private static void end(ScrollSettleTarget scroller) {
        if (scroller == null) return;
        scroller.cancelUserScrollSettle();
        scroller.stopFling();
    }

    /** Shows offset {@code (x, y)} px of {@code view}. */
    public static void moveTo(View view, int x, int y) {
        final ScrollSettleTarget scroller = scroller(view, false);
        if (scroller != null) scroller.moveTo(x, y); else view.scrollTo(x, y);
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

    public static final int CHILD_TRANSFORM_NONE = 0;
    public static final int CHILD_TRANSFORM_INVERTED = 1;
    public static final int CHILD_TRANSFORM_SINGULAR = -1;

    /**
     * Resolves the inverse of {@code child}'s effective transform ({@code getMatrix()} composed
     * with API 29+ {@code getAnimationMatrix()}, including sheared {@code S * R} and 3D projective
     * matrices). Allocates nothing.
     */
    public static int resolveChildTransformInverse(
            View child, Matrix tmpMatrix, Matrix outInverse, float[] outForwardValues) {
        final Matrix anim = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q ? child.getAnimationMatrix() : null;
        final boolean hasAnim = anim != null && !anim.isIdentity();
        final Matrix mat = child.getMatrix();
        final boolean hasMat = mat != null && !mat.isIdentity();
        if (!hasAnim && !hasMat) return CHILD_TRANSFORM_NONE;
        if (hasMat) tmpMatrix.set(mat);
        else tmpMatrix.reset();
        if (hasAnim) tmpMatrix.postConcat(anim);
        if (!tmpMatrix.invert(outInverse)) return CHILD_TRANSFORM_SINGULAR;
        tmpMatrix.getValues(outForwardValues);
        return CHILD_TRANSFORM_INVERTED;
    }

    /**
     * Maps {@code (x, y)} in {@code parent}'s coordinates into {@code child}'s local coordinates
     * using {@link NvTransformMatrix#unprojectPoint} for sheared/rotated/scaled/3D transforms.
     * Returns {@code false} when {@code child}'s transform is singular or behind the eye.
     */
    public static boolean mapPointToChild(
            ViewGroup parent,
            View child,
            float x,
            float y,
            Matrix tmpMatrix,
            Matrix outInverse,
            float[] outForwardValues,
            float[] outXY) {
        final int tfState = resolveChildTransformInverse(child, tmpMatrix, outInverse, outForwardValues);
        if (tfState == CHILD_TRANSFORM_SINGULAR) return false;
        if (tfState == CHILD_TRANSFORM_INVERTED) {
            return NvTransformMatrix.unprojectPoint(
                    outForwardValues, outInverse,
                    x + parent.getScrollX() - child.getLeft(),
                    y + parent.getScrollY() - child.getTop(),
                    outXY);
        }
        outXY[0] = x + parent.getScrollX() - child.getLeft() - child.getTranslationX();
        outXY[1] = y + parent.getScrollY() - child.getTop() - child.getTranslationY();
        return true;
    }

    private static final Matrix GROUP_TMP_MATRIX = new Matrix();
    private static final Matrix GROUP_INV_MATRIX = new Matrix();
    private static final float[] GROUP_FWD_VALUES = new float[9];
    private static final float[] GROUP_TOUCH_PT = new float[2];
    private static final java.util.WeakHashMap<ViewGroup, java.lang.ref.WeakReference<View>> POINTER_NONE_TARGETS =
            new java.util.WeakHashMap<>();

    public static void clearPointerNoneTarget(ViewGroup g) {
        if (g != null && !POINTER_NONE_TARGETS.isEmpty()) POINTER_NONE_TARGETS.remove(g);
    }

    private static boolean dispatchPointerNoneToChild(ViewGroup g, View c, MotionEvent ev) {
        final int tfState = resolveChildTransformInverse(c, GROUP_TMP_MATRIX, GROUP_INV_MATRIX, GROUP_FWD_VALUES);
        if (tfState == CHILD_TRANSFORM_SINGULAR) return false;
        if (tfState == CHILD_TRANSFORM_INVERTED) {
            final MotionEvent transformed = MotionEvent.obtain(ev);
            transformed.offsetLocation(g.getScrollX() - c.getLeft(), g.getScrollY() - c.getTop());
            transformed.transform(GROUP_INV_MATRIX);
            try { return c.dispatchTouchEvent(transformed); } finally { transformed.recycle(); }
        }
        final float ox = g.getScrollX() - c.getLeft() - c.getTranslationX();
        final float oy = g.getScrollY() - c.getTop() - c.getTranslationY();
        ev.offsetLocation(ox, oy);
        try { return c.dispatchTouchEvent(ev); } finally { ev.offsetLocation(-ox, -oy); }
    }

    public static boolean dispatchPointerNoneGroup(ViewGroup g, MotionEvent ev) {
        if (g.getVisibility() == View.GONE) { clearPointerNoneTarget(g); return false; }
        final int action = ev.getActionMasked();
        if (action != MotionEvent.ACTION_DOWN) {
            final java.lang.ref.WeakReference<View> ref = POINTER_NONE_TARGETS.get(g);
            final View target = ref != null ? ref.get() : null;
            if (target == null || target.getParent() != g) { POINTER_NONE_TARGETS.remove(g); return false; }
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) POINTER_NONE_TARGETS.remove(g);
            return dispatchPointerNoneToChild(g, target, ev);
        }
        POINTER_NONE_TARGETS.remove(g);
        final float x = ev.getX(), y = ev.getY();
        for (int i = g.getChildCount() - 1; i >= 0; i--) {
            final View c = g.getChildAt(i);
            if (c.getVisibility() == View.GONE) continue;
            if (c.getVisibility() != View.VISIBLE && !(c instanceof BoxFrameLayout)) continue;
            if (c instanceof BoxFrameLayout && ((BoxFrameLayout) c).isBackfaceCulled()) continue;
            if (!(c instanceof BoxFrameLayout) && isFallbackPointerEventsNone(c)) continue;
            final boolean unclipped = c instanceof BoxFrameLayout && !((BoxFrameLayout) c).clipsOverflow();
            if (!mapPointToChild(g, c, x, y, GROUP_TMP_MATRIX, GROUP_INV_MATRIX, GROUP_FWD_VALUES, GROUP_TOUCH_PT)) continue;
            final float cx = GROUP_TOUCH_PT[0], cy = GROUP_TOUCH_PT[1];
            if ((cx < 0f || cy < 0f || cx >= c.getWidth() || cy >= c.getHeight()) && !unclipped) continue;
            if (dispatchPointerNoneToChild(g, c, ev)) {
                POINTER_NONE_TARGETS.put(g, new java.lang.ref.WeakReference<>(c));
                return true;
            }
        }
        return false;
    }

    private static ColorStateList resolvePressRippleColor(Context context) {
        final Resources.Theme theme = context.getTheme();
        final boolean isDark = NvWindowAppearance.isDark(context.getResources().getConfiguration());
        if (theme != null && cachedRippleTheme != null && cachedRippleTheme.get() == theme && cachedRippleIsDark == isDark) {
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
        if (list == null) list = ColorStateList.valueOf(isDark ? RIPPLE_ON_DARK : RIPPLE_ON_LIGHT);
        if (theme != null) { cachedRippleTheme = new WeakReference<>(theme); cachedRippleIsDark = isDark; cachedRippleColor = list; }
        return list;
    }

    private static void ensurePressRipple(View view, NvViewStyle.ViewState st) {
        final ColorStateList color = resolvePressRippleColor(view.getContext());
        if (st.ripple == null) {
            st.rippleMask = new GradientDrawable();
            st.rippleMask.setShape(GradientDrawable.RECTANGLE);
            st.rippleMask.setColor(Color.WHITE);
            st.ripple = new NvPressRipple(view, color, st.rippleMask, !st.hasOwnFocusMark);
            st.lastRippleRadiusBits = Integer.MIN_VALUE;
        } else if (st.rippleColor != color) {
            st.ripple.setColor(color);
        }
        st.rippleColor = color;
        if (!st.hasRipple || view.getForeground() != st.ripple) {
            view.setForeground(st.ripple);
            if (view instanceof BoxFrameLayout) view.setWillNotDraw(false);
            st.hasRipple = true;
        }
    }

    /** The system has other colors now. That changes the ripple of every box, also of one that the frame does not mention. */
    public static void recolorPressRipples(Iterable<NvViewNode> nodes) {
        for (final NvViewNode n : nodes) if (n.style.hasRipple) ensurePressRipple(n.view, n.style);
    }

    /** Attaches or updates a reused foreground {@link NvPressRipple} clipped to uniform {@code radiusPx} (RN #58945). */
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
        private io.github.nativeview.host.generated.NvMaskImageView maskImage;
        private float maskDensity = 1f;
        final NvViewBackdrop.State backdrop = new NvViewBackdrop.State();
        private final NvBoxContour paddingBox = new NvBoxContour();
        private final Matrix childMatrix = new Matrix();
        private final Matrix childInverse = new Matrix();
        private final float[] childMatrixValues = new float[9];
        private final float[] touchPoint = new float[2];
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

        public boolean clipsOverflow() {
            return clipOverflow || clipHelper.isActive() || NvMaskPainter.clipsToBox(maskImage);
        }

        @Override public void setPointerEventsNone(boolean none) {
            pointerEventsNone = none;
            if (!none) clearPointerNoneTarget(this);
        }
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
                if (!NvMaskPainter.containsPoint(maskImage, x, y, getWidth(), getHeight(), maskDensity)) return false;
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
                return dispatchToChild(target, ev);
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
            final boolean hidden = NvTapFocus.touched(this, ev);
            return NvTapFocus.handled(this, hidden, super.onTouchEvent(ev));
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
            final boolean unclipped = child instanceof BoxFrameLayout && !((BoxFrameLayout) child).clipsOverflow();
            final int tfState = resolveChildInverse(child);
            if (tfState == CHILD_TRANSFORM_SINGULAR) return false;
            if (tfState == CHILD_TRANSFORM_INVERTED) {
                if (!NvTransformMatrix.unprojectPoint(
                        childMatrixValues, childInverse,
                        x + getScrollX() - child.getLeft(),
                        y + getScrollY() - child.getTop(),
                        touchPoint)) {
                    return false;
                }
                final float cx = touchPoint[0];
                final float cy = touchPoint[1];
                final boolean inChild = cx >= 0f && cy >= 0f && cx < child.getWidth() && cy < child.getHeight();
                if (!inChild && !unclipped) return false;
                if (dispatchToChildTransformed(child, ev, childInverse)) {
                    touchTarget = child;
                    return true;
                }
                return false;
            }
            final float ox = getScrollX() - child.getLeft() - child.getTranslationX();
            final float oy = getScrollY() - child.getTop() - child.getTranslationY();
            final float cx = x + ox;
            final float cy = y + oy;
            final boolean inChild = cx >= 0f && cy >= 0f && cx < child.getWidth() && cy < child.getHeight();
            if (!inChild && !unclipped) return false;
            if (dispatchToChildOffset(child, ev, ox, oy)) {
                touchTarget = child;
                return true;
            }
            return false;
        }

        private int resolveChildInverse(View child) {
            return resolveChildTransformInverse(child, childMatrix, childInverse, childMatrixValues);
        }

        private boolean dispatchToChild(View child, MotionEvent ev) {
            final int tfState = resolveChildInverse(child);
            if (tfState == CHILD_TRANSFORM_SINGULAR) return false;
            if (tfState == CHILD_TRANSFORM_INVERTED) {
                return dispatchToChildTransformed(child, ev, childInverse);
            }
            return dispatchToChildOffset(child, ev,
                    getScrollX() - child.getLeft() - child.getTranslationX(),
                    getScrollY() - child.getTop() - child.getTranslationY());
        }

        private boolean dispatchToChildTransformed(View child, MotionEvent ev, Matrix inverse) {
            final MotionEvent transformed = MotionEvent.obtain(ev);
            transformed.offsetLocation(getScrollX() - child.getLeft(), getScrollY() - child.getTop());
            transformed.transform(inverse);
            try { return child.dispatchTouchEvent(transformed); } finally { transformed.recycle(); }
        }

        private static boolean dispatchToChildOffset(View child, MotionEvent ev, float ox, float oy) {
            ev.offsetLocation(ox, oy);
            try { return child.dispatchTouchEvent(ev); } finally { ev.offsetLocation(-ox, -oy); }
        }

        @Override
        public void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask) {
            setMaskImage(mask, 1f);
        }

        @Override
        public void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask, float density) {
            maskImage = mask;
            maskDensity = Float.isFinite(density) && density > 0f ? density : 1f;
            maskHelper.set(this, mask, maskDensity);
        }

        @Override
        public void draw(Canvas c) {
            NvViewBackdrop.draw(this, backdrop, c);
            maskHelper.draw(this, c, 0f, 0f, drawClipped);
        }

        @Override
        protected void onDetachedFromWindow() {
            touchTarget = null;
            clearPointerNoneTarget(this);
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
