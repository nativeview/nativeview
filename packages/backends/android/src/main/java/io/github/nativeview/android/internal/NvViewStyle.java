package io.github.nativeview.android.internal;

import android.animation.StateListAnimator;
import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Outline;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewOutlineProvider;
import android.view.ViewParent;
import android.widget.FrameLayout;
import android.widget.TextView;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.ScrollSnap;
import io.github.nativeview.host.SceneSemantics.TextStyle;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvBoxShadowsView;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.Map;

/**
 * Applies the published standard tables of one node to its Android {@link View}. Per-view
 * styling objects (background drawable, accessibility delegate) live in {@link ViewState} and are
 * reused across frames, so restyling a node allocates nothing in steady state.
 */
public final class NvViewStyle {
    private NvViewStyle() {}

    /** Reusable per-view styling state. */
    public static final class ViewState {
        /** The view's background once it has a styled box. */
        NvBoxDrawable box;
        NvBoxOutline boxOutline;
        NvOutlinePainter outlinePainter;
        public NvOutlineDrawable outline;
        public RippleDrawable ripple;
        public GradientDrawable rippleMask;
        public byte[] clipPathBytes;
        public BackgroundFill bgFill;
        public byte[] borderShapeBytes;
        public NvBoxShadowsView boxShadows;
        public BoxBorders boxBorders;
        public final BoxBorders.Resolved resolvedBorders = new BoxBorders.Resolved();
        final NvViewFilters.State filters = new NvViewFilters.State();
        final NvViewBlendMask.State blendMask = new NvViewBlendMask.State();
        public final NvViewA11y.Delegate a11y = new NvViewA11y.Delegate();
        /** Non-editable text selectability last applied to a {@link TextView}. */
        public boolean textSelectable;
        /** True when {@code NvViewA11y} last applied a non-empty {@code Accessibility.LABEL}. */
        public boolean hasA11yLabel;
        /** True when {@code NvSceneRenderer#bindFocus} has installed an {@link View.OnFocusChangeListener}. */
        public boolean focusBound;
        /** {@code nv.interaction.keep_focus_on_press}: focusable by D-pad / keyboard, never by touch. */
        public boolean keepFocusOnPress;
        public boolean boxStyled, lastClipToOutline, hasRipple;
        float zIndexPx;
        /** What the view had before {@code z_index} took its elevation. */
        float ownElevation;
        StateListAnimator ownElevationAnimator;
        public int lastRadiusBits, lastRippleRadiusBits;
        public int lastClipPathRes, lastBgFillRes, lastBorderShapeRes, lastBoxShadowsRes, lastBoxBordersRes;
    }

    /**
     * Background, border, radius, opacity, z order, and visibility from `nv.visual` / `nv.overlay`.
     * When {@code preserveDefaultBackground} is {@code true} (native view components), never clears
     * a view's platform-default background unless NV previously attached {@link ViewState#background}.
     */
    public static void applyBox(View view, ViewState st, Tables t, SceneReader s, int index, float density, boolean preserveDefaultBackground) {
        applyBox(view, st, t, s, index, density, preserveDefaultBackground, false, null);
    }

    public static void applyBox(
            View view, ViewState st, Tables t, SceneReader s, int index, float density,
            boolean preserveDefaultBackground, boolean skipBackgroundAndAlpha) {
        applyBox(view, st, t, s, index, density, preserveDefaultBackground, skipBackgroundAndAlpha, null);
    }

    public static void applyBox(
            View view, ViewState st, Tables t, SceneReader s, int index, float density,
            boolean preserveDefaultBackground, boolean skipBackgroundAndAlpha, FrameHost surface) {
        final boolean displayNone = SceneSemantics.displayNone(s, index);
        final boolean visHidden = !displayNone && SceneSemantics.effectiveVisibilityHidden(s, t, index);
        final int row = s.rowOf(t.visual, index);
        final boolean paintView = view instanceof NvBoxViews.BoxBorderTarget, boxView = view instanceof NvBoxViews.BoxFrameLayout;
        NvBoxViews.applyPointerEvents(view, SceneSemantics.pointerEventsNone(s, t, index));
        if (row < 0) {
            if (view instanceof NvBoxViews.ClipShapeTarget) ((NvBoxViews.ClipShapeTarget) view).setClipShape(null, density);
            if (view instanceof NvBoxViews.BoxClipTarget) ((NvBoxViews.BoxClipTarget) view).setBoxClip(null, false);
            st.clipPathBytes = null; st.lastClipPathRes = 0; st.bgFill = null; st.lastBgFillRes = 0;
            st.borderShapeBytes = null; st.lastBorderShapeRes = 0; st.boxShadows = null; st.lastBoxShadowsRes = 0;
            st.boxBorders = null; st.lastBoxBordersRes = 0;
            NvViewFilters.apply(view, st.filters, t.visual, row, s, surface, density, 0f);
            NvViewBlendMask.apply(view, st.blendMask, st.filters, t.visual, row, s, surface);
            if (!skipBackgroundAndAlpha) { clearBoxBackground(view, st, preserveDefaultBackground); if (view.getAlpha() != 1f) view.setAlpha(1f); }
            st.lastRadiusBits = 0;
            clearBoxOutline(view, st);
            applyZIndex(view, st, 0f);
            final int vis = displayNone ? View.GONE : (visHidden ? View.INVISIBLE : View.VISIBLE);
            if (view.getVisibility() != vis) view.setVisibility(vis);
            st.boxStyled = true;
            return;
        }
        final TableReader v = t.visual;
        final int bg = v.color(row, NvTables.Visual.BACKGROUND);
        final int border = v.color(row, NvTables.Visual.BORDER_COLOR);
        final float borderWidth = Math.max(0f, SceneSemantics.finite(v.f32(row, NvTables.Visual.BORDER_WIDTH), 0f));
        final int borderStyle = v.u32(row, NvTables.Visual.BORDER_STYLE);
        final float radius = Math.max(0f, SceneSemantics.finite(v.f32(row, NvTables.Visual.BORDER_RADIUS), 0f));
        final float radiusPx = radius * density;
        final boolean continuous = v.u32(row, NvTables.Visual.CORNER_CURVE) == NvTables.Values.CornerCurve.CONTINUOUS;
        final int clipRes = v.u32(row, NvTables.Visual.CLIP_PATH);
        if (clipRes == 0) {
            st.clipPathBytes = null; st.lastClipPathRes = 0;
        } else if (surface != null && (clipRes != st.lastClipPathRes || s.isResourceDirty(clipRes))) {
            st.clipPathBytes = boxShapeBytes(surface, clipRes);
            st.lastClipPathRes = clipRes;
        }
        final int bgFillRes = v.u32(row, NvTables.Visual.BACKGROUND_FILL);
        if (bgFillRes == 0) {
            st.bgFill = null; st.lastBgFillRes = 0;
        } else if (surface != null && (bgFillRes != st.lastBgFillRes || s.isResourceDirty(bgFillRes))) {
            st.bgFill = surface.resource(bgFillRes, BackgroundFill.KIND, BackgroundFill::decode);
            st.lastBgFillRes = bgFillRes;
        }
        final int borderShapeRes = v.u32(row, NvTables.Visual.BORDER_SHAPE);
        if (borderShapeRes == 0) {
            st.borderShapeBytes = null; st.lastBorderShapeRes = 0;
        } else if (surface != null && (borderShapeRes != st.lastBorderShapeRes || s.isResourceDirty(borderShapeRes))) {
            st.borderShapeBytes = boxShapeBytes(surface, borderShapeRes);
            st.lastBorderShapeRes = borderShapeRes;
        }
        final int boxShadowsRes = v.u32(row, NvTables.Visual.BOX_SHADOWS);
        if (boxShadowsRes == 0) {
            st.boxShadows = null; st.lastBoxShadowsRes = 0;
        } else if (surface != null && (boxShadowsRes != st.lastBoxShadowsRes || s.isResourceDirty(boxShadowsRes))) {
            st.boxShadows = surface.resource(boxShadowsRes, NvBoxShadowsView.KIND, NvBoxShadowsView::decode);
            st.lastBoxShadowsRes = boxShadowsRes;
        }
        final int boxBordersRes = v.u32(row, NvTables.Visual.BOX_BORDERS);
        if (boxBordersRes == 0) {
            st.boxBorders = null; st.lastBoxBordersRes = 0;
        } else if (surface != null && (boxBordersRes != st.lastBoxBordersRes || s.isResourceDirty(boxBordersRes))) {
            st.boxBorders = surface.resource(boxBordersRes, BoxBorders.KIND, BoxBorders::decode);
            st.lastBoxBordersRes = boxBordersRes;
        }
        final boolean isRtl = s.facts().layoutDirectionAt(index) == NvRuntimeAbi.LAYOUT_DIR_RTL;
        BoxBorders.resolve(borderWidth, border, borderStyle, st.boxBorders, isRtl, st.resolvedBorders);
        NvViewFilters.apply(view, st.filters, v, row, s, surface, density, radiusPx);
        NvViewBlendMask.apply(view, st.blendMask, st.filters, v, row, s, surface);
        final boolean clipsOverflow = v.u32(row, NvTables.Visual.OVERFLOW_X) != NvTables.Values.Overflow.VISIBLE
                || v.u32(row, NvTables.Visual.OVERFLOW_Y) != NvTables.Values.Overflow.VISIBLE;
        final int outline = v.color(row, NvTables.Visual.OUTLINE_COLOR);
        final float outlineWidth = Math.max(0f, SceneSemantics.finite(v.f32(row, NvTables.Visual.OUTLINE_WIDTH), 0f));
        final float outlineOffset = SceneSemantics.finite(v.f32(row, NvTables.Visual.OUTLINE_OFFSET), 0f);
        final int outlineStyle = v.u32(row, NvTables.Visual.OUTLINE_STYLE);
        final BoxBorders.Resolved rb = st.resolvedBorders;
        st.boxOutline = NvBoxOutline.of(st.borderShapeBytes, radius, continuous, density, st.boxOutline);
        if (st.box == null && (Rgba.a(bg) != 0 || st.bgFill != null || st.borderShapeBytes != null
                || rb.hasVisibleBorder() || radius > 0f || clipsOverflow)) {
            st.box = new NvBoxDrawable(!paintView);
        }
        final NvBoxPainter box = st.box == null ? null : st.box.painter();
        if (box != null && box.update(st.boxOutline, st.bgFill, bg, rb, st.boxShadows)) {
            st.box.invalidateSelf(); // Rebuilds the view's outline, too.
            view.invalidate();
        }
        st.lastRadiusBits = Float.floatToRawIntBits(radiusPx);
        if (!skipBackgroundAndAlpha) {
            if (box != null && (box.isVisible() || box.outline().isCurved())) {
                if (view.getBackground() != st.box) view.setBackground(st.box);
                if (paintView) ((NvBoxViews.BoxBorderTarget) view).setBox(box);
                // BoxFrameLayout clips its children itself, so that focus rings in its overlay stay whole.
                final boolean clipOutline = st.borderShapeBytes == null && !boxView && clipsOverflow && radius > 0f;
                if (!st.boxStyled || st.lastClipToOutline != clipOutline) {
                    view.setClipToOutline(clipOutline);
                    st.lastClipToOutline = clipOutline;
                }
            } else {
                clearBoxBackground(view, st, preserveDefaultBackground);
                st.lastRadiusBits = 0;
            }
        }
        applyBoxOutline(view, st, outline, outlineWidth, outlineOffset, outlineStyle);
        if (view instanceof NvBoxViews.BoxClipTarget) ((NvBoxViews.BoxClipTarget) view).setBoxClip(box, clipsOverflow);
        if (view instanceof NvBoxViews.ClipShapeTarget) {
            ((NvBoxViews.ClipShapeTarget) view).setClipShape(st.clipPathBytes, density);
        }
        if (!skipBackgroundAndAlpha) {
            final float alpha = Math.max(0f, Math.min(1f, SceneSemantics.finite(v.f32(row, NvTables.Visual.OPACITY), 1f)));
            if (view.getAlpha() != alpha) view.setAlpha(alpha);
        }
        applyZIndex(view, st, v.i32(row, NvTables.Visual.Z_INDEX) * density);
        final int vis = displayNone ? View.GONE : (visHidden ? View.INVISIBLE : View.VISIBLE);
        if (view.getVisibility() != vis) view.setVisibility(vis);
        st.boxStyled = true;
    }

    /** The outline of a widget's own background without its shadow: CSS stacking casts none. */
    private static final ViewOutlineProvider SHADOWLESS = new ViewOutlineProvider() {
        @Override
        public void getOutline(View view, Outline outline) {
            BACKGROUND.getOutline(view, outline);
            outline.setAlpha(0f);
        }
    };

    /**
     * Orders siblings by elevation. A widget's own elevation, its animation, and its shadow pause
     * while the node has a {@code z_index} and return with its removal.
     */
    private static void applyZIndex(View view, ViewState st, float z) {
        if (st.zIndexPx == z) return;
        if (st.zIndexPx == 0f) {
            st.ownElevation = view.getElevation();
            st.ownElevationAnimator = view.getStateListAnimator();
            view.setStateListAnimator(null);
            view.setTranslationZ(0f);
            if (view.getOutlineProvider() == ViewOutlineProvider.BACKGROUND) view.setOutlineProvider(SHADOWLESS);
        }
        st.zIndexPx = z;
        if (z != 0f) {
            view.setElevation(z);
            return;
        }
        view.setElevation(st.ownElevation);
        view.setStateListAnimator(st.ownElevationAnimator);
        st.ownElevationAnimator = null;
        if (view.getOutlineProvider() == SHADOWLESS) view.setOutlineProvider(ViewOutlineProvider.BACKGROUND);
    }

    private static void clearBoxBackground(View view, ViewState st, boolean preserveDefaultBackground) {
        final Drawable cur = view.getBackground();
        if (cur != null && (!preserveDefaultBackground || cur == st.box)) view.setBackground(null);
        if (!st.boxStyled || st.lastClipToOutline) { view.setClipToOutline(false); st.lastClipToOutline = false; }
        if (view instanceof NvBoxViews.BoxBorderTarget) ((NvBoxViews.BoxBorderTarget) view).setBox(null);
    }

    /** Re-applies core views (and root) whose bound resource id appears in {@code s.dirtyResources}. */
    public static void syncDirtyCoreResources(
            SceneReader s, FrameHost surface, View root, ViewState rootStyle,
            Map<Integer, NvViewNode> nodes, Tables t, TextStyle st, float density, float fontScale) {
        if (s.dirtyResourceCount() == 0 || surface == null) return;
        if (hasDirtyBoxResource(s, rootStyle)) {
            applyBox(root, rootStyle, t, s, SceneSemantics.ROOT_INDEX, density, false, false, surface);
        }
        for (NvViewNode n : nodes.values()) {
            final int idx = s.resolve(n.id);
            if (idx <= SceneSemantics.ROOT_INDEX || s.isInline(idx)) continue;
            if (hasDirtyBoxResource(s, n.style)) {
                final boolean isNative = n.component instanceof NvAndroidNativeViewComponent;
                final boolean skipBgAlpha = isNative
                        && ((NvAndroidNativeViewComponent) n.component).ownsVisualStyle(n.componentSubtag);
                applyBox(n.view, n.style, t, s, idx, density, isNative, skipBgAlpha, surface);
            }
            NvViewText.syncDirtyText(n, s, t, st, idx, density, fontScale, surface);
        }
    }

    private static boolean hasDirtyBoxResource(SceneReader s, ViewState st) {
        return (st.lastBgFillRes != 0 && s.isResourceDirty(st.lastBgFillRes))
                || (st.lastClipPathRes != 0 && s.isResourceDirty(st.lastClipPathRes))
                || (st.lastBorderShapeRes != 0 && s.isResourceDirty(st.lastBorderShapeRes))
                || (st.lastBoxShadowsRes != 0 && s.isResourceDirty(st.lastBoxShadowsRes))
                || (st.lastBoxBordersRes != 0 && s.isResourceDirty(st.lastBoxBordersRes))
                || NvViewFilters.isDirty(s, st.filters)
                || NvViewBlendMask.isDirty(s, st.blendMask);
    }

    /** Active {@code nv.res.box_shape} bytes of resource {@code res} ({@code clip_path} or {@code border_shape}). */
    private static byte[] boxShapeBytes(FrameHost surface, int res) {
        return surface.resource(res, BoxShapeNative.RESOURCE_KIND, BoxShapeNative::copyActiveBytes);
    }

    public static void clearBoxOutline(View view, ViewState st) {
        if (st.outline != null) {
            st.outline.detach();
            view.getOverlay().remove(st.outline);
            st.outline = null;
            NvBoxViews.skipDrawWhenBare(view, st);
        }
    }

    private static void applyBoxOutline(
            View view, ViewState st, int outlineRgba, float widthDp, float offsetDp, int style) {
        final BoxBorders.Resolved rb = st.resolvedBorders;
        final boolean outlined = style != NvTables.Values.BorderStyle.NONE && Rgba.a(outlineRgba) != 0 && widthDp > 0f;
        if (!outlined && !rb.hasVisibleRing()) {
            clearBoxOutline(view, st);
            return;
        }
        if (st.outline == null) {
            st.outlinePainter = new NvOutlinePainter();
            st.outline = new NvOutlineDrawable(view, st.outlinePainter);
            view.getOverlay().add(st.outline);
            if (view instanceof ViewGroup) view.setWillNotDraw(false);
        }
        final boolean changed = st.outlinePainter.update(st.boxOutline, outlineRgba, widthDp, offsetDp, style, rb);
        st.outline.syncBounds();
        if (changed) st.outline.invalidateSelf();
    }

    public static boolean scrollPositionDiffers(NvViewNode n, float x, float y, float density) {
        final int tx = px(x, density), ty = px(y, density);
        final int cx = n.axes == NvTables.Values.ScrollAxes.BOTH
                ? ((ViewGroup) n.view).getChildAt(0).getScrollX() : n.view.getScrollX();
        return cx != tx || n.view.getScrollY() != ty;
    }

    public static void applyScrollOverscroll(NvViewNode n, SceneReader s, Tables t, int index, int axes, float density) {
        final int r = s.rowOf(t.scroll, index);
        n.scrollPaging = t.scroll.bool(r, NvTables.Scroll.PAGING);
        n.scrollSnapAxis = t.scroll.u32(r, NvTables.Scroll.SCROLL_SNAP_AXIS);
        n.scrollSnap = ScrollSnap.capture(s, t, index);
        n.keyboardDismissMode = t.scroll.u32(r, NvTables.Scroll.KEYBOARD_DISMISS_MODE);
        final int scrollEvents = t.scroll.events(r, NvTables.Scroll.EVENTS_WORD);
        n.wantsScrollSnap = (scrollEvents & NvTables.Values.ScrollEventSet.SNAP) != 0;
        n.wantsScrollPrepare = (scrollEvents & NvTables.Values.ScrollEventSet.PREPARE) != 0;
        final int reqSeq = t.scroll.u32(r, NvTables.Scroll.REQUESTED_SCROLL_SEQ);
        final boolean seqChanged = reqSeq != n.lastRequestedSeq && reqSeq != 0;
        n.lastRequestedSeq = reqSeq;
        if (!n.hasScrollSnap() || seqChanged) NvBoxViews.cancelScrollSettle(n.view);
        final int mX = t.scroll.u32(r, NvTables.Scroll.OVERSCROLL_BEHAVIOR_X) == NvTables.Values.OverscrollBehavior.NONE
                ? View.OVER_SCROLL_NEVER : View.OVER_SCROLL_IF_CONTENT_SCROLLS;
        final int mY = t.scroll.u32(r, NvTables.Scroll.OVERSCROLL_BEHAVIOR_Y) == NvTables.Values.OverscrollBehavior.NONE
                ? View.OVER_SCROLL_NEVER : View.OVER_SCROLL_IF_CONTENT_SCROLLS;
        final int fadePx = Math.max(0, px(SceneSemantics.finite(t.scroll.f32(r, NvTables.Scroll.FADING_EDGE_LENGTH), 0f), density));
        if (axes == NvTables.Values.ScrollAxes.HORIZONTAL) {
            n.view.setOverScrollMode(mX);
            n.view.setHorizontalFadingEdgeEnabled(fadePx > 0);
            n.view.setFadingEdgeLength(fadePx);
        } else if (axes == NvTables.Values.ScrollAxes.VERTICAL) {
            n.view.setOverScrollMode(mY);
            n.view.setVerticalFadingEdgeEnabled(fadePx > 0);
            n.view.setFadingEdgeLength(fadePx);
        } else if (axes == NvTables.Values.ScrollAxes.BOTH) {
            n.view.setOverScrollMode(mY);
            n.view.setVerticalFadingEdgeEnabled(fadePx > 0);
            n.view.setFadingEdgeLength(fadePx);
            final View inner = ((ViewGroup) n.view).getChildAt(0);
            inner.setOverScrollMode(mX);
            inner.setHorizontalFadingEdgeEnabled(fadePx > 0);
            inner.setFadingEdgeLength(fadePx);
        }
    }

    /**
     * Focusability of {@code view}: a {@link ViewState#keepFocusOnPress} view keeps D-pad / keyboard
     * focus but drops touch-mode focus, so tapping it (a toolbar button) never takes focus or the IME
     * from an editing {@code EditText}.
     */
    public static void applyFocusable(View view, ViewState st, boolean focusable) {
        if (focusable) {
            if (!view.isFocusable()) view.setFocusable(true);
            if (view.isFocusableInTouchMode() == st.keepFocusOnPress) view.setFocusableInTouchMode(!st.keepFocusOnPress);
        } else if (!st.textSelectable) {
            if (view.isFocusable()) view.setFocusable(false);
            if (view.isFocusableInTouchMode()) view.setFocusableInTouchMode(false);
        }
    }

    /** True when {@code view} or any ancestor below {@code stopAt} (nullable) has {@code !isEnabled()}. */
    public static boolean isSubtreeDisabled(View view, View stopAt) {
        for (View v = view; v != null && v != stopAt; ) {
            if (!v.isEnabled()) return true;
            final ViewParent p = v.getParent();
            v = p instanceof View ? (View) p : null;
        }
        return false;
    }

    /** True when {@code view} is {@code VISIBLE} and no ancestor up to {@code stopAt} is {@code GONE}. */
    public static boolean isSubtreeVisible(View view, View stopAt) {
        if (view == null || view.getVisibility() != View.VISIBLE) return false;
        for (View v = view; v != null; v = v.getParent() instanceof View ? (View) v.getParent() : null) {
            if (v.getVisibility() == View.GONE) return false;
            if (v == stopAt) return true;
        }
        return true;
    }

    public static int px(float dp, float density) { return Float.isFinite(dp) ? Math.round(dp * density) : 0; }

    public static void detach(View v) {
        final ViewParent p = v.getParent();
        if (p instanceof ViewGroup) ((ViewGroup) p).removeView(v);
    }

    /** Marks {@code view} and its descendants for re-measure after mid-layout {@code setLayoutParams}. */
    public static void forceLayoutSubtree(View view) {
        view.forceLayout();
        if (view instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) view;
            for (int i = 0; i < vg.getChildCount(); i++) forceLayoutSubtree(vg.getChildAt(i));
        }
    }

    /** Unwraps {@link ContextWrapper} chains to find the hosting {@link Activity}, or {@code null}. */
    public static Activity findActivity(Context context) {
        return io.github.nativeview.android.NvControlViews.findActivity(context);
    }
}
