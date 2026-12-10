package io.github.nativeview.android.internal;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Build;
import android.util.TypedValue;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ScrollView;

import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.ClipGeometry;

import java.lang.ref.WeakReference;
import java.util.Collections;
import java.util.Set;
import java.util.WeakHashMap;
import java.util.function.Consumer;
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
    public interface ClipShapeTarget { void setClipShape(ClipGeometry.ClipShape shape); }
    /** {@code insetPx}: border width that insets the inner (padding-box) child clip. */
    public interface BorderShapeTarget { void setBorderShape(byte[] shapeBytes, float density, float insetPx); }
    public interface BorderStrokeTarget {
        void setBoxBorder(int borderArgb, float borderWidthPx, float borderRadiusPx, boolean continuous);
        default void setBoxBorderShape(byte[] shapeBytes, float density) {}
    }

    public interface ScrollSettleTarget {
        void setOnUserScrollSettled(Runnable onSettled);
        void cancelUserScrollSettle();
        void notifyUserScrollChanged();
    }

    public static void cancelScrollSettle(View view) {
        if (view instanceof ScrollSettleTarget) ((ScrollSettleTarget) view).cancelUserScrollSettle();
        if (view instanceof ViewGroup && ((ViewGroup) view).getChildCount() > 0) {
            final View child = ((ViewGroup) view).getChildAt(0);
            if (child instanceof ScrollSettleTarget) ((ScrollSettleTarget) child).cancelUserScrollSettle();
        }
    }

    public static final class ClipShapeHelper {
        private ClipGeometry.ClipShape shape;
        private Path path;
        private RectF scratch;
        private boolean valid;
        private float lastOx, lastOy, lastW, lastH;

        public boolean isActive() { return shape != null; }

        public void set(View view, ClipGeometry.ClipShape next) {
            final ClipGeometry.ClipShape clean = next != null && next.isActive() ? next : null;
            if ((shape == null && clean == null) || (shape != null && shape.equals(clean))) return;
            shape = clean;
            valid = false;
            if (clean != null) view.setWillNotDraw(false);
            view.invalidate();
        }

        public boolean containsTouch(View view, MotionEvent ev) {
            if (shape == null || ev.getActionMasked() != MotionEvent.ACTION_DOWN) return true;
            return shape.containsPoint(ev.getX(), ev.getY(), view.getWidth(), view.getHeight(),
                    view.getResources().getDisplayMetrics().density);
        }

        public void draw(View view, Canvas c, float ox, float oy, Consumer<Canvas> drawSuper) {
            if (shape == null) { drawSuper.accept(c); return; }
            final float w = view.getWidth(), h = view.getHeight();
            if (!valid || path == null || lastOx != ox || lastOy != oy || lastW != w || lastH != h) {
                if (path == null) path = new Path();
                if (scratch == null) scratch = new RectF();
                buildClipShapePath(path, scratch, shape, ox, oy, w, h, view.getResources().getDisplayMetrics().density);
                lastOx = ox; lastOy = oy; lastW = w; lastH = h; valid = true;
            }
            final int s = c.save();
            c.clipPath(path);
            try { drawSuper.accept(c); } finally { c.restoreToCount(s); }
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
    public static void syncPressRipple(View view, NvViewStyle.ViewState st, float radiusPx) {
        final float r = Float.isFinite(radiusPx) && radiusPx > 0f ? radiusPx : 0f;
        final int rBits = Float.floatToRawIntBits(r);
        ensurePressRipple(view, st);
        if (st.lastRippleRadiusBits != rBits) { st.rippleMask.setCornerRadius(r); st.lastRippleRadiusBits = rBits; }
    }

    public static void clearPressRipple(View view, NvViewStyle.ViewState st) {
        if (st.hasRipple && st.ripple != null && view.getForeground() == st.ripple) view.setForeground(null);
        st.hasRipple = false;
        if (view instanceof BoxFrameLayout && st.outline == null
                && (st.clipShape == null || !st.clipShape.isActive())
                && view.getBackground() == null && view.getForeground() == null) {
            view.setWillNotDraw(true);
        }
    }

    private static void drawViewportClipped(View v, Canvas c, Consumer<Canvas> drawSuper) {
        final int s = c.save();
        c.clipRect(v.getScrollX(), v.getScrollY(), v.getScrollX() + v.getWidth(), v.getScrollY() + v.getHeight());
        try { drawSuper.accept(c); } finally { c.restoreToCount(s); }
    }

    public static void buildRRectPath(Path out, RectF scratch, float x, float y, float w, float h, float r, boolean continuous) {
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
        out.setFillType(s.kind == ClipGeometry.ClipShape.KIND_POLYGON ? Path.FillType.EVEN_ODD : Path.FillType.WINDING);
        switch (s.kind) {
            case ClipGeometry.ClipShape.KIND_INSET: {
                final ClipGeometry.ClipShape.InsetRect ir = s.resolveInsetRect(w, h, density);
                if (ir == null) return;
                scratch.set(ox + ir.x, oy + ir.y, ox + ir.x + ir.w, oy + ir.y + ir.h);
                if (ir.radius > 0f) out.addRoundRect(scratch, ir.radius, ir.radius, Path.Direction.CW);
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

    public static class BoxFrameLayout extends FrameLayout implements PointerEventsTarget, ClipShapeTarget, BorderShapeTarget {
        private final Consumer<Canvas> superDraw = super::draw;
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final ClipShapeHelper clipHelper = new ClipShapeHelper();
        private Path clipPath;
        private RectF clipRect;
        private boolean clipOverflow;
        private boolean continuousCorners;
        private boolean pointerEventsNone;
        private final NvBorderShapeClip shapeClip = new NvBorderShapeClip();
        private float clipRadiusPx;
        private float clipBorderPx;
        private boolean clipPathValid;
        private float cachedSx, cachedSy, cachedW, cachedH, cachedRadius, cachedBorder;
        private View touchTarget;
        private boolean touchSelf;
        private OnTouchListener selfTouchListener;

        @SuppressWarnings("this-escape")
        public BoxFrameLayout(Context context) {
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

        @Override
        public void setClipShape(ClipGeometry.ClipShape shape) { clipHelper.set(this, shape); }

        /** The child clip insets by {@link #setClipOverflow}'s border, so {@code insetPx} is unused here. */
        @Override
        public void setBorderShape(byte[] shapeBytes, float density, float insetPx) {
            if (shapeClip.set(shapeBytes, density)) invalidate();
        }

        public byte[] borderShapeBytes() { return shapeClip.bytes(); }

        public boolean clipsOverflow() { return clipOverflow || clipHelper.isActive(); }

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
                final boolean inBounds = x >= 0f && y >= 0f && x < getWidth() && y < getHeight();
                final byte[] shape = shapeClip.bytes();
                final boolean inSelf = inBounds && (shape == null || BoxShapeNative.containsPointScaled(
                        shape, x, y, getWidth(), getHeight(), shapeClip.density()));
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
        public void draw(Canvas c) { clipHelper.draw(this, c, 0f, 0f, superDraw); }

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
            if (shapeClip.bytes() != null) {
                shapeClip.dispatchDraw(this, c, clipBorderPx, superDispatch);
                return;
            }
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

    public static BoxFrameLayout newBoxView(Context context) { return new BoxFrameLayout(context); }

    /** Scroller touch: clip-path and border_shape gate the down, then pointer-events routing. */
    private static boolean dispatchScrollerTouch(ViewGroup v, ClipShapeHelper clip, NvBorderShapeClip shape,
            boolean pointerEventsNone, MotionEvent ev, Predicate<MotionEvent> superTouch) {
        if (!clip.containsTouch(v, ev)) return false;
        if (shape.bytes() != null && ev.getActionMasked() == MotionEvent.ACTION_DOWN
                && !BoxShapeNative.containsPointScaled(shape.bytes(), ev.getX(), ev.getY(), v.getWidth(), v.getHeight(), shape.density())) {
            return false;
        }
        return pointerEventsNone ? dispatchPointerNoneGroup(v, ev) : superTouch.test(ev);
    }

    /** Scrolled children clip to the border_shape inner path, else to the viewport rect. */
    private static void drawScrollerClipped(View v, Canvas c, NvBorderShapeClip shape, float insetPx, Consumer<Canvas> drawSuper) {
        if (shape.bytes() != null) shape.dispatchDraw(v, c, insetPx, drawSuper);
        else drawViewportClipped(v, c, drawSuper);
    }

    private static final class NvScrollView extends ScrollView implements PointerEventsTarget, ClipShapeTarget, BorderShapeTarget, ScrollSettleTarget {
        private final Consumer<Canvas> superDraw = super::draw;
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final Predicate<MotionEvent> superTouch = super::dispatchTouchEvent;
        private final ClipShapeHelper clipHelper = new ClipShapeHelper();
        private final NvScrollSettleHelper settle = new NvScrollSettleHelper(this);
        private boolean pointerEventsNone;
        private final NvBorderShapeClip shapeClip = new NvBorderShapeClip();
        private float shapeInsetPx;
        NvScrollView(Context c) { super(c); }
        @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        @Override public void setClipShape(ClipGeometry.ClipShape shape) { clipHelper.set(this, shape); }
        @Override public void setBorderShape(byte[] shapeBytes, float density, float insetPx) {
            if (shapeClip.set(shapeBytes, density) | shapeInsetPx != insetPx) invalidate();
            shapeInsetPx = insetPx;
        }
        @Override public void setOnUserScrollSettled(Runnable onSettled) { settle.setListener(onSettled); }
        @Override public void cancelUserScrollSettle() { settle.cancel(); }
        @Override public void notifyUserScrollChanged() { settle.onUserScrollChanged(); }
        @Override protected void onDetachedFromWindow() { settle.cancel(); super.onDetachedFromWindow(); }
        @Override public boolean onTouchEvent(MotionEvent ev) { settle.onTouchEvent(ev); return super.onTouchEvent(ev); }
        @Override public boolean dispatchTouchEvent(MotionEvent ev) {
            return dispatchScrollerTouch(this, clipHelper, shapeClip, pointerEventsNone, ev, superTouch);
        }
        @Override public void draw(Canvas c) { clipHelper.draw(this, c, getScrollX(), getScrollY(), superDraw); }
        @Override protected void dispatchDraw(Canvas c) { drawScrollerClipped(this, c, shapeClip, shapeInsetPx, superDispatch); }
    }

    private static final class NvHorizontalScrollView extends HorizontalScrollView implements PointerEventsTarget, ClipShapeTarget, BorderShapeTarget, ScrollSettleTarget {
        private final Consumer<Canvas> superDraw = super::draw;
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final Predicate<MotionEvent> superTouch = super::dispatchTouchEvent;
        private final ClipShapeHelper clipHelper = new ClipShapeHelper();
        private final NvScrollSettleHelper settle = new NvScrollSettleHelper(this);
        private boolean pointerEventsNone;
        private final NvBorderShapeClip shapeClip = new NvBorderShapeClip();
        private float shapeInsetPx;
        NvHorizontalScrollView(Context c) { super(c); }
        @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        @Override public void setClipShape(ClipGeometry.ClipShape shape) { clipHelper.set(this, shape); }
        @Override public void setBorderShape(byte[] shapeBytes, float density, float insetPx) {
            if (shapeClip.set(shapeBytes, density) | shapeInsetPx != insetPx) invalidate();
            shapeInsetPx = insetPx;
        }
        @Override public void setOnUserScrollSettled(Runnable onSettled) { settle.setListener(onSettled); }
        @Override public void cancelUserScrollSettle() { settle.cancel(); }
        @Override public void notifyUserScrollChanged() { settle.onUserScrollChanged(); }
        @Override protected void onDetachedFromWindow() { settle.cancel(); super.onDetachedFromWindow(); }
        @Override public boolean onTouchEvent(MotionEvent ev) { settle.onTouchEvent(ev); return super.onTouchEvent(ev); }
        @Override public boolean dispatchTouchEvent(MotionEvent ev) {
            return dispatchScrollerTouch(this, clipHelper, shapeClip, pointerEventsNone, ev, superTouch);
        }
        @Override public void draw(Canvas c) { clipHelper.draw(this, c, getScrollX(), getScrollY(), superDraw); }
        @Override protected void dispatchDraw(Canvas c) { drawScrollerClipped(this, c, shapeClip, shapeInsetPx, superDispatch); }
    }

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
        clipBox.setClipOverflow(true);
        clipBox.addView(content, wrap);
        return new ViewGroup[] { clipBox, null, null };
    }

    static ScrollView newScrollView(Context context) { return new NvScrollView(context); }
    static HorizontalScrollView newHorizontalScrollView(Context context) { return new NvHorizontalScrollView(context); }

    /** Fill + stroke drawable for G2 continuous corners and wide-gamut {@code WideSolid} backgrounds. */
    public static final class ContinuousBoxDrawable extends Drawable {
        private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path fillPath = new Path(), strokePath = new Path();
        private final RectF scratch = new RectF();
        private int bgArgb, borderArgb;
        private long bgWideColor;
        private boolean hasWideFill, continuous;
        private float borderPx, radiusPx, builtW = -1f, builtH = -1f;

        ContinuousBoxDrawable() { fillPaint.setStyle(Paint.Style.FILL); strokePaint.setStyle(Paint.Style.STROKE); }

        public boolean hasWideColor() { return hasWideFill; }
        public long getFillColorLong() { return bgWideColor; }
        public int getFillColorArgb() { return bgArgb; }

        void update(int bg, long wideColor, boolean wide, int border, float bw, float r, boolean cont) {
            if (bgArgb == bg && hasWideFill == wide && (!wide || bgWideColor == wideColor)
                    && borderArgb == border && borderPx == bw && radiusPx == r && continuous == cont) return;
            bgArgb = bg; bgWideColor = wideColor; hasWideFill = wide;
            borderArgb = border; borderPx = bw; radiusPx = r; continuous = cont;
            if (wide && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) fillPaint.setColor(wideColor);
            else fillPaint.setColor(bg);
            strokePaint.setColor(border); strokePaint.setStrokeWidth(bw);
            builtW = -1f; invalidateSelf();
        }

        private void ensurePaths(Rect b, float w, float h) {
            if (builtW == w && builtH == h) return;
            buildRRectPath(fillPath, scratch, b.left, b.top, w, h, radiusPx, continuous);
            if (borderPx > 0f && (borderArgb >>> 24) != 0) {
                final float ins = borderPx * 0.5f;
                buildRRectPath(strokePath, scratch, b.left + ins, b.top + ins,
                        Math.max(0f, w - borderPx), Math.max(0f, h - borderPx), Math.max(0f, radiusPx - ins), continuous);
            }
            builtW = w; builtH = h;
        }

        @Override public void getOutline(Outline outline) {
            final Rect b = getBounds();
            final float w = b.width(), h = b.height();
            if (!(w > 0f) || !(h > 0f)) { outline.setEmpty(); return; }
            if (continuous && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                ensurePaths(b, w, h);
                outline.setPath(fillPath);
            } else {
                final float r = Math.min(Math.max(0f, radiusPx), Math.min(w, h) * 0.5f);
                outline.setRoundRect(b, r);
            }
        }

        @Override public void draw(Canvas canvas) {
            final Rect b = getBounds();
            final float w = b.width(), h = b.height();
            if (!(w > 0f) || !(h > 0f)) return;
            ensurePaths(b, w, h);
            if (hasWideFill || (bgArgb >>> 24) != 0) canvas.drawPath(fillPath, fillPaint);
            if (borderPx > 0f && (borderArgb >>> 24) != 0) canvas.drawPath(strokePath, strokePaint);
        }
        @Override public void setAlpha(int alpha) { fillPaint.setAlpha(alpha); strokePaint.setAlpha(alpha); }
        @Override public void setColorFilter(ColorFilter cf) { fillPaint.setColorFilter(cf); strokePaint.setColorFilter(cf); }
        @SuppressWarnings("deprecation")
        @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
    }
}
