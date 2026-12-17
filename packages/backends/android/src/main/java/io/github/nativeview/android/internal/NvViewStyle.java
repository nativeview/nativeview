package io.github.nativeview.android.internal;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Color;
import android.graphics.ColorSpace;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Build;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;
import android.widget.TextView;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.BoxShadows;
import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.FontVariations;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.ParagraphSlabs;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.SceneSemantics.TextStyle;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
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
        public GradientDrawable background;
        public NvBoxViews.ContinuousBoxDrawable continuousBg;
        public NvBoxShapeDrawable boxShapeBg;
        public NvOutlineDrawable outline;
        public RippleDrawable ripple;
        public GradientDrawable rippleMask;
        public byte[] clipPathBytes;
        public BackgroundFill bgFill;
        public byte[] borderShapeBytes;
        public BoxShadows boxShadows;
        final NvViewFilters.State filters = new NvViewFilters.State();
        public final NvViewA11y.Delegate a11y = new NvViewA11y.Delegate();
        /** Non-editable text selectability last applied to a {@link TextView}. */
        public boolean textSelectable;
        /** True when {@code NvViewA11y} last applied a non-empty {@code Accessibility.LABEL}. */
        public boolean hasA11yLabel;
        /** True when {@code NvSceneRenderer#bindFocus} has installed an {@link View.OnFocusChangeListener}. */
        public boolean focusBound;
        /** {@code nv.interaction.keep_focus_on_press}: focusable by D-pad / keyboard, never by touch. */
        public boolean keepFocusOnPress;
        public boolean boxStyled, hasBoxDrawable, lastClipToOutline, hasRipple, lastContinuous, lastBorderShape;
        public int lastBgArgb, lastBorderArgb, lastBorderPx, lastRadiusBits, lastPaintBorderBits, lastRippleRadiusBits;
        public int lastClipPathRes, lastBgFillRes, lastBorderShapeRes, lastBoxShadowsRes;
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
        final boolean paintView = view instanceof NvBoxViews.BorderStrokeTarget, boxView = view instanceof NvBoxViews.BoxFrameLayout;
        NvBoxViews.applyPointerEvents(view, SceneSemantics.pointerEventsNone(s, t, index));
        if (row < 0) {
            if (boxView) ((NvBoxViews.BoxFrameLayout) view).setClipOverflow(false, 0f, 0f, false);
            if (view instanceof NvBoxViews.ClipShapeTarget) ((NvBoxViews.ClipShapeTarget) view).setClipShape(null, density);
            if (view instanceof NvBoxViews.BorderShapeTarget) ((NvBoxViews.BorderShapeTarget) view).setBorderShape(null, density, 0f);
            st.clipPathBytes = null; st.lastClipPathRes = 0; st.bgFill = null; st.lastBgFillRes = 0;
            st.borderShapeBytes = null; st.lastBorderShapeRes = 0; st.boxShadows = null; st.lastBoxShadowsRes = 0;
            st.lastContinuous = false; st.lastBorderShape = false;
            if (!skipBackgroundAndAlpha) { clearBoxBackground(view, st, paintView, preserveDefaultBackground); if (view.getAlpha() != 1f) view.setAlpha(1f); }
            st.lastRadiusBits = 0;
            clearBoxOutline(view, st);
            if (view.getTranslationZ() != 0f) view.setTranslationZ(0f);
            final int vis = displayNone ? View.GONE : (visHidden ? View.INVISIBLE : View.VISIBLE);
            if (view.getVisibility() != vis) view.setVisibility(vis);
            st.boxStyled = true;
            return;
        }
        final TableReader v = t.visual;
        final int bg = v.color(row, NvTables.Visual.BACKGROUND);
        final int border = v.color(row, NvTables.Visual.BORDER_COLOR);
        final float borderWidth = Math.max(0f, SceneSemantics.finite(v.f32(row, NvTables.Visual.BORDER_WIDTH), 0f));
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
            final ByteBuffer bytes = surface.resource(bgFillRes);
            st.bgFill = bytes != null && BackgroundFill.KIND.equals(surface.resourceKind())
                    ? BackgroundFill.decode(bytes) : null;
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
            final ByteBuffer bytes = surface.resource(boxShadowsRes);
            st.boxShadows = bytes != null && BoxShadows.KIND.equals(surface.resourceKind())
                    ? BoxShadows.decode(bytes) : null;
            st.lastBoxShadowsRes = boxShadowsRes;
        }
        NvViewFilters.apply(view, st.filters, v, row, s, surface, density);
        final BackgroundFill fill = st.bgFill;
        final boolean hasBorderShape = st.borderShapeBytes != null;
        final boolean isWideSolid = fill != null && fill.isWideSolid();
        final boolean hasWideBg = isWideSolid && fill.hasVisibleAlpha();
        final boolean hasGradientBg = fill != null && fill.isGradient() && fill.hasVisibleAlpha();
        final int effBg = (isWideSolid || (fill != null && fill.isGradient())) ? 0
                : (fill != null && fill.isSolid() ? fill.solidRgba : bg);
        final boolean clipsOverflow = v.u32(row, NvTables.Visual.OVERFLOW_X) != NvTables.Values.Overflow.VISIBLE
                || v.u32(row, NvTables.Visual.OVERFLOW_Y) != NvTables.Values.Overflow.VISIBLE;
        final int outline = v.color(row, NvTables.Visual.OUTLINE_COLOR);
        final float outlineWidth = Math.max(0f, SceneSemantics.finite(v.f32(row, NvTables.Visual.OUTLINE_WIDTH), 0f));
        final float outlineOffset = SceneSemantics.finite(v.f32(row, NvTables.Visual.OUTLINE_OFFSET), 0f);
        final boolean stroke = Rgba.a(border) != 0 && borderWidth > 0f;
        if (skipBackgroundAndAlpha) {
            st.lastRadiusBits = Float.floatToRawIntBits(radiusPx);
        } else if (hasBorderShape || hasWideBg || hasGradientBg || Rgba.a(effBg) != 0 || stroke || radius > 0f) {
            final int bgArgb = hasWideBg ? fill.toSrgbArgb() : Rgba.toArgb(effBg);
            final long bgWide = hasWideBg ? packWideColor(fill) : 0L;
            final int borderArgb = Rgba.toArgb(border);
            final int radiusBits = Float.floatToRawIntBits(radiusPx);
            final int strokePx = stroke ? Math.max(1, Math.round(borderWidth * density)) : 0;
            final float paintStrokePx = stroke ? Math.max(1f, borderWidth * density) : 0f;
            final int paintStrokeBits = Float.floatToRawIntBits(paintStrokePx);
            // BoxFrameLayout clips children in dispatchDraw so HWUI ViewOverlay focus rings stay unclipped.
            // Never hardware outline-clip border_shape: concave outlines throw/fail on Android API < 30.
            final boolean clipOutline = !hasBorderShape && !boxView && clipsOverflow && radius > 0f;
            final boolean useContinuous = !hasBorderShape && continuous && radius > 0f;
            if (hasBorderShape) {
                if (st.boxShapeBg == null) st.boxShapeBg = new NvBoxShapeDrawable();
                // A paint view strokes its border itself (above BEFORE_BORDERS paint), so the
                // drawable gets a transparent stroke but the real width: inset shadows still
                // inset by it.
                final int drawBorderArgb = (!paintView && stroke) ? borderArgb : 0;
                st.boxShapeBg.update(st.borderShapeBytes, fill, bgArgb, bgWide, hasWideBg, drawBorderArgb, paintStrokePx, st.boxShadows, density);
                if (view.getBackground() != st.boxShapeBg) view.setBackground(st.boxShapeBg);
                if (paintView) {
                    final int paintColor = stroke ? borderArgb : 0;
                    final NvBoxViews.BorderStrokeTarget bst = (NvBoxViews.BorderStrokeTarget) view;
                    bst.setBoxBorder(paintColor, paintStrokePx, 0f, false);
                    bst.setBoxBorderShape(st.borderShapeBytes, density);
                    st.lastBorderArgb = paintColor;
                    st.lastPaintBorderBits = paintStrokeBits;
                    st.lastBorderPx = 0;
                } else {
                    st.lastBorderArgb = borderArgb;
                    st.lastBorderPx = strokePx;
                }
                st.lastBgArgb = bgArgb; st.lastRadiusBits = radiusBits;
                st.hasBoxDrawable = true; st.lastContinuous = false; st.lastBorderShape = true;
            } else if (useContinuous || hasWideBg || hasGradientBg) {
                if (st.continuousBg == null) st.continuousBg = new NvBoxViews.ContinuousBoxDrawable();
                final int drawBorderArgb = (!paintView && stroke) ? borderArgb : 0;
                final float drawBorderPx = (!paintView && stroke) ? Math.max(1f, borderWidth * density) : 0f;
                st.continuousBg.update(fill, bgArgb, bgWide, hasWideBg, drawBorderArgb, drawBorderPx, radiusPx, useContinuous);
                if (view.getBackground() != st.continuousBg) view.setBackground(st.continuousBg);
                if (paintView) {
                    final int paintColor = stroke ? borderArgb : 0;
                    final NvBoxViews.BorderStrokeTarget bst = (NvBoxViews.BorderStrokeTarget) view;
                    bst.setBoxBorder(paintColor, paintStrokePx, radiusPx, useContinuous);
                    bst.setBoxBorderShape(null, density);
                    st.lastBorderArgb = paintColor;
                    st.lastPaintBorderBits = paintStrokeBits;
                    st.lastBorderPx = 0;
                } else {
                    st.lastBorderArgb = borderArgb;
                    st.lastBorderPx = strokePx;
                }
                st.lastBgArgb = bgArgb; st.lastRadiusBits = radiusBits;
                st.hasBoxDrawable = true; st.lastContinuous = true; st.lastBorderShape = false;
            } else {
                if (st.background == null) { st.background = new GradientDrawable(); st.hasBoxDrawable = false; }
                final GradientDrawable d = st.background;
                final boolean wasStyled = st.hasBoxDrawable && !st.lastContinuous && !st.lastBorderShape && view.getBackground() == d;
                if (!wasStyled || st.lastBgArgb != bgArgb) { d.setColor(bgArgb); st.lastBgArgb = bgArgb; }
                if (!wasStyled || st.lastRadiusBits != radiusBits) d.setCornerRadius(radiusPx);
                if (paintView) {
                    if (!wasStyled || st.lastBorderPx != 0) { d.setStroke(0, 0); st.lastBorderPx = 0; }
                    final int paintColor = stroke ? borderArgb : 0;
                    if (!wasStyled || st.lastBorderArgb != paintColor
                            || st.lastPaintBorderBits != paintStrokeBits || st.lastRadiusBits != radiusBits) {
                        final NvBoxViews.BorderStrokeTarget bst = (NvBoxViews.BorderStrokeTarget) view;
                        bst.setBoxBorder(paintColor, paintStrokePx, radiusPx, false);
                        bst.setBoxBorderShape(null, density);
                        st.lastBorderArgb = paintColor;
                        st.lastPaintBorderBits = paintStrokeBits;
                    }
                } else if (!wasStyled || st.lastBorderPx != strokePx || st.lastBorderArgb != borderArgb) {
                    d.setStroke(strokePx, borderArgb);
                    st.lastBorderPx = strokePx;
                    st.lastBorderArgb = borderArgb;
                }
                st.lastRadiusBits = radiusBits;
                st.hasBoxDrawable = true;
                st.lastContinuous = false;
                st.lastBorderShape = false;
                if (view.getBackground() != d) view.setBackground(d);
            }
            if (!st.boxStyled || st.lastClipToOutline != clipOutline) {
                view.setClipToOutline(clipOutline);
                st.lastClipToOutline = clipOutline;
            }
        } else {
            clearBoxBackground(view, st, paintView, preserveDefaultBackground);
            st.lastRadiusBits = 0;
        }
        applyBoxOutline(view, st, outline, outlineWidth, outlineOffset, radius, density, continuous, st.borderShapeBytes);
        final float clipBorderPx = stroke ? Math.max(1, Math.round(borderWidth * density)) : 0f;
        if (boxView) {
            ((NvBoxViews.BoxFrameLayout) view).setClipOverflow(clipsOverflow, radiusPx, clipBorderPx, continuous);
        }
        if (view instanceof NvBoxViews.BorderShapeTarget) {
            ((NvBoxViews.BorderShapeTarget) view).setBorderShape(st.borderShapeBytes, density, clipBorderPx);
        }
        if (view instanceof NvBoxViews.ClipShapeTarget) {
            ((NvBoxViews.ClipShapeTarget) view).setClipShape(st.clipPathBytes, density);
        }
        if (!skipBackgroundAndAlpha) {
            final float alpha = Math.max(0f, Math.min(1f, SceneSemantics.finite(v.f32(row, NvTables.Visual.OPACITY), 1f)));
            if (view.getAlpha() != alpha) view.setAlpha(alpha);
        }
        final float z = v.i32(row, NvTables.Visual.Z_INDEX) * density;
        if (view.getTranslationZ() != z) view.setTranslationZ(z);
        final int vis = displayNone ? View.GONE : (visHidden ? View.INVISIBLE : View.VISIBLE);
        if (view.getVisibility() != vis) view.setVisibility(vis);
        st.boxStyled = true;
    }

    private static void clearBoxBackground(View view, ViewState st, boolean paintView, boolean preserveDefaultBackground) {
        final Drawable cur = view.getBackground();
        if ((!preserveDefaultBackground && cur != null)
                || (st.background != null && cur == st.background)
                || (st.continuousBg != null && cur == st.continuousBg)
                || (st.boxShapeBg != null && cur == st.boxShapeBg)) {
            view.setBackground(null);
        }
        if (!st.boxStyled || st.lastClipToOutline) { view.setClipToOutline(false); st.lastClipToOutline = false; }
        if (paintView && (!st.boxStyled || st.lastBorderArgb != 0 || st.lastPaintBorderBits != 0 || st.lastContinuous || st.lastBorderShape)) {
            final NvBoxViews.BorderStrokeTarget bst = (NvBoxViews.BorderStrokeTarget) view;
            bst.setBoxBorder(0, 0f, 0f, false);
            bst.setBoxBorderShape(null, 1f);
            st.lastBorderArgb = 0; st.lastPaintBorderBits = 0;
        }
        st.hasBoxDrawable = false;
        st.lastContinuous = false;
        st.lastBorderShape = false;
    }

    private static long packWideColor(BackgroundFill bf) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return 0L;
        final float a = Math.max(0f, Math.min(1f, bf.a));
        final boolean inUnit = bf.r >= 0f && bf.r <= 1f && bf.g >= 0f && bf.g <= 1f && bf.b >= 0f && bf.b <= 1f;
        if (inUnit) {
            switch (bf.colorSpace) {
                case SRGB: return Color.pack(bf.r, bf.g, bf.b, a, ColorSpace.get(ColorSpace.Named.SRGB));
                case DISPLAY_P3: return Color.pack(bf.r, bf.g, bf.b, a, ColorSpace.get(ColorSpace.Named.DISPLAY_P3));
                case REC2020: return Color.pack(bf.r, bf.g, bf.b, a, ColorSpace.get(ColorSpace.Named.BT2020));
                default: break;
            }
        }
        final float[] lin = new float[3];
        bf.toLinearSrgb(lin);
        final ColorSpace cs = ColorSpace.get(ColorSpace.Named.LINEAR_EXTENDED_SRGB);
        final float r = Math.max(cs.getMinValue(0), Math.min(cs.getMaxValue(0), lin[0]));
        final float g = Math.max(cs.getMinValue(1), Math.min(cs.getMaxValue(1), lin[1]));
        final float b = Math.max(cs.getMinValue(2), Math.min(cs.getMaxValue(2), lin[2]));
        return Color.pack(r, g, b, a, cs);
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
            if (n.view instanceof NvTextView) {
                final NvTextView tv = (NvTextView) n.view;
                final int fvRes = tv.lastFontVarRes();
                if (fvRes != 0 && s.isResourceDirty(fvRes)) {
                    applyText(tv, st.resolve(s, t, idx), s.facts().layoutDirectionAt(idx), fontScale, s, surface);
                }
                if (tv.hasDirtyRunFontVar(s)) {
                    syncLeafText(tv, s, t, idx, density, fontScale, surface);
                }
            }
            if (n.ownText instanceof NvTextView) {
                final int fvRes = ((NvTextView) n.ownText).lastFontVarRes();
                if (fvRes != 0 && s.isResourceDirty(fvRes)) {
                    applyText(n.ownText, st.resolve(s, t, idx), s.facts().layoutDirectionAt(idx), fontScale, s, surface);
                }
            }
        }
    }

    private static boolean hasDirtyBoxResource(SceneReader s, ViewState st) {
        return (st.lastBgFillRes != 0 && s.isResourceDirty(st.lastBgFillRes))
                || (st.lastClipPathRes != 0 && s.isResourceDirty(st.lastClipPathRes))
                || (st.lastBorderShapeRes != 0 && s.isResourceDirty(st.lastBorderShapeRes))
                || (st.lastBoxShadowsRes != 0 && s.isResourceDirty(st.lastBoxShadowsRes))
                || (st.filters.lastRes != 0 && s.isResourceDirty(st.filters.lastRes));
    }

    /** Active {@code nv.res.box_shape} bytes of resource {@code res} ({@code clip_path} or {@code border_shape}). */
    private static byte[] boxShapeBytes(FrameHost surface, int res) {
        final ByteBuffer bytes = surface.resource(res);
        return bytes != null && BoxShapeNative.RESOURCE_KIND.equals(surface.resourceKind())
                ? BoxShapeNative.copyActiveBytes(bytes) : null;
    }

    public static void clearBoxOutline(View view, ViewState st) {
        if (st.outline != null) {
            st.outline.detach();
            view.getOverlay().remove(st.outline);
            st.outline = null;
            if (view instanceof NvBoxViews.BoxFrameLayout
                    && st.clipPathBytes == null
                    && view.getBackground() == null && view.getForeground() == null) {
                view.setWillNotDraw(true);
            }
        }
    }

    private static void applyBoxOutline(
            View view, ViewState st, int outlineRgba, float outlineWidthDp, float outlineOffsetDp,
            float radiusDp, float density, boolean continuous, byte[] borderShapeBytes) {
        if (Rgba.a(outlineRgba) == 0 || outlineWidthDp <= 0f) {
            clearBoxOutline(view, st);
            return;
        }
        if (st.outline == null) {
            st.outline = new NvOutlineDrawable(view);
            view.getOverlay().add(st.outline);
            // ViewGroup defaults to WILL_NOT_DRAW, skipping onDrawForeground (ViewOverlay) on transparent boxes.
            if (view instanceof ViewGroup) view.setWillNotDraw(false);
        }
        st.outline.update(
                Rgba.toArgb(outlineRgba), outlineWidthDp * density, outlineOffsetDp * density,
                radiusDp * density, continuous, borderShapeBytes, density);
    }

    public static TextView createTextView(Context context) {
        return new NvTextView(context);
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
        n.keyboardDismissMode = t.scroll.u32(r, NvTables.Scroll.KEYBOARD_DISMISS_MODE);
        final int scrollEvents = t.scroll.events(r, NvTables.Scroll.EVENTS_WORD);
        n.wantsScrollSnap = (scrollEvents & NvTables.Values.ScrollEventSet.SNAP) != 0;
        n.wantsScrollPrepare = (scrollEvents & NvTables.Values.ScrollEventSet.PREPARE) != 0;
        final int reqSeq = t.scroll.u32(r, NvTables.Scroll.REQUESTED_SCROLL_SEQ);
        final boolean seqChanged = reqSeq != n.lastRequestedSeq && reqSeq != 0;
        n.lastRequestedSeq = reqSeq;
        if (!n.scrollPaging || seqChanged) NvBoxViews.cancelScrollSettle(n.view);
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

    public static void syncLeafText(TextView tv, SceneReader s, Tables tables, int i, float density, float fontScale, FrameHost surface) {
        final int pSlot = s.paragraphSlot(i);
        final NvTextView nvTv = tv instanceof NvTextView ? (NvTextView) tv : null;
        if (pSlot >= 0) {
            final ParagraphSlabs ps = s.paragraphs();
            if (nvTv != null) nvTv.setAccessibilityText(ps.isTruncated(pSlot) ? ps.fullText(pSlot) : null);
            applyParagraphLayout(tv, ps.textAlign(pSlot), ps.baseDirection(pSlot));
            final int rOff = ps.runOffset(pSlot), rLen = ps.runCount(pSlot);
            if (rLen > 0) {
                if (nvTv != null) {
                    nvTv.setPlainTextMode(false);
                    nvTv.recordRunFontVarRes(ps, rOff, rLen);
                }
                tv.setText(NvTextView.buildParagraphSpannable(ps, pSlot, rOff, rLen, density, fontScale, surface));
            } else {
                if (nvTv != null) {
                    nvTv.setPlainTextMode(true);
                    nvTv.clearRunFontVarRes();
                }
                final String text = ps.text(pSlot);
                if (!text.contentEquals(tv.getText())) tv.setText(text);
            }
        } else {
            if (nvTv != null) {
                nvTv.setAccessibilityText(null);
                nvTv.setPlainTextMode(true);
                nvTv.clearRunFontVarRes();
            }
            final String raw = s.text(tables.text, s.rowOf(tables.text, i), NvTables.Text.TEXT);
            final String text = SceneSemantics.applyInheritedTextTransform(s, tables, i, raw);
            if (!text.contentEquals(tv.getText())) tv.setText(text);
        }
    }

    /** Keeps a container/scroll node's owned {@link TextView} synced with its {@code nv.text} + {@code nv.typography}. */
    public static void syncOwnText(
            Context context, NvViewPreallocPool prealloc, NvViewNode n, SceneReader s, Tables t,
            int index, TextStyle st, boolean pressable, float fontScale, FrameHost surface) {
        final String text = n.content != null ? SceneSemantics.ownTextOf(s, t, index) : "";
        if (text.isEmpty()) {
            if (n.ownText != null) { detach(n.ownText); n.ownText = null; }
            return;
        }
        if (n.ownText == null) {
            n.ownText = prealloc != null ? prealloc.acquireText(context) : createTextView(context);
            n.ownText.setLayoutParams(new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT, Gravity.TOP | Gravity.START));
        }
        applyText(n.ownText, st.resolve(s, t, index), s.facts().layoutDirectionAt(index), fontScale, s, surface);
        n.ownText.setEnabled(!SceneSemantics.disabled(s, t, index));
        n.ownText.setImportantForAccessibility(
                n.style.hasA11yLabel ? View.IMPORTANT_FOR_ACCESSIBILITY_NO : View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        final boolean sel = !pressable
                && (st.userSelect == NvTables.Values.UserSelect.TEXT || st.userSelect == NvTables.Values.UserSelect.ALL);
        if (n.ownText.isTextSelectable() != sel) {
            n.ownText.setTextIsSelectable(sel);
            if (!sel) {
                n.ownText.setClickable(false);
                n.ownText.setFocusable(false);
                n.ownText.setFocusableInTouchMode(false);
            }
        }
        if (!text.contentEquals(n.ownText.getText())) n.ownText.setText(text);
    }

    public static void applyText(TextView tv, TextStyle st, int layoutDir, float fontScale) {
        applyText(tv, st, layoutDir, fontScale, null, null);
    }

    public static void applyText(
            TextView tv, TextStyle st, int layoutDir, float fontScale, SceneReader s, FrameHost surface) {
        if (tv instanceof NvTextView) {
            ((NvTextView) tv).applyTextStyleIfChanged(st, layoutDir, fontScale, s, surface);
            return;
        }
        final float effScale = Float.isFinite(fontScale) && fontScale > 0f ? fontScale : 1f;
        tv.setTextColor(Rgba.toArgb(st.color));
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, st.fontSize * effScale);  // sanitized by SceneSemantics
        tv.setTypeface(NvTextMeasurer.typeface(st.fontWeight, st.italic, ""));
        tv.setLetterSpacing(st.letterSpacing != 0f && st.fontSize > 0f ? st.letterSpacing / st.fontSize : 0f);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            if (st.fontVariations == 0) {
                tv.setFontVariationSettings(null);
            } else if (surface != null) {
                final ByteBuffer raw = surface.resource(st.fontVariations);
                final FontVariations fv = raw != null && FontVariations.KIND.equals(surface.resourceKind())
                        ? FontVariations.decode(raw) : null;
                tv.setFontVariationSettings(fv != null ? fv.toAndroidSettings() : null);
            }
        }
        applyParagraphLayoutRaw(tv, st.align, layoutDir == NvRuntimeAbi.LAYOUT_DIR_RTL
                ? NvRuntimeAbi.BASE_DIR_RTL : NvRuntimeAbi.BASE_DIR_LTR);
    }

    public static void applyParagraphLayout(TextView tv, int align, int baseDirection) {
        if (tv instanceof NvTextView) ((NvTextView) tv).applyParagraphLayoutIfChanged(align, baseDirection);
        else applyParagraphLayoutRaw(tv, align, baseDirection);
    }

    static void applyParagraphLayoutRaw(TextView tv, int align, int baseDirection) {
        tv.setTextDirection(baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? View.TEXT_DIRECTION_RTL
                : baseDirection == NvRuntimeAbi.BASE_DIR_LTR ? View.TEXT_DIRECTION_LTR : View.TEXT_DIRECTION_FIRST_STRONG);
        final int h, ta;
        switch (align) {
            case NvTables.Values.TextAlign.CENTER: h = Gravity.CENTER_HORIZONTAL; ta = View.TEXT_ALIGNMENT_CENTER; break;
            case NvTables.Values.TextAlign.LEFT: h = Gravity.LEFT; ta = View.TEXT_ALIGNMENT_GRAVITY; break;
            case NvTables.Values.TextAlign.RIGHT: h = Gravity.RIGHT; ta = View.TEXT_ALIGNMENT_GRAVITY; break;
            case NvTables.Values.TextAlign.END:
                h = baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? Gravity.LEFT : Gravity.RIGHT;
                ta = View.TEXT_ALIGNMENT_TEXT_END; break;
            default:
                h = baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? Gravity.RIGHT : Gravity.LEFT;
                ta = View.TEXT_ALIGNMENT_TEXT_START; break;
        }
        tv.setGravity(Gravity.TOP | h);
        tv.setTextAlignment(ta);
    }

    /** Resets cached style/handoff state on any {@link NvTextView} owned by {@code n}. */
    public static void resetTextNode(NvViewNode n, boolean resetStyles) {
        if (n.view instanceof NvTextView) {
            if (resetStyles) ((NvTextView) n.view).resetStyleCache();
            else ((NvTextView) n.view).clearHandedOffLayout();
        }
        if (n.ownText instanceof NvTextView) {
            if (resetStyles) ((NvTextView) n.ownText).resetStyleCache();
            else ((NvTextView) n.ownText).clearHandedOffLayout();
        }
    }

    /** Binds handed-off {@link android.text.StaticLayout}s to {@code n.view} and {@code n.ownText}. */
    public static void bindTextHandoff(NvViewNode n, NvTextMeasurer measurer, int widthPx) {
        if (measurer == null) return;
        if (n.view instanceof NvTextView) ((NvTextView) n.view).bindHandoffFrom(measurer, widthPx);
        if (n.ownText instanceof NvTextView) ((NvTextView) n.ownText).bindHandoffFrom(measurer, widthPx);
    }

    public static void applyTextSelectable(TextView tv, ViewState st, int userSelect) {
        final boolean selectable = userSelect == NvTables.Values.UserSelect.TEXT || userSelect == NvTables.Values.UserSelect.ALL;
        if (st.textSelectable != selectable) { tv.setTextIsSelectable(selectable); st.textSelectable = selectable; }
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
        Context c = context;
        while (c instanceof ContextWrapper) {
            if (c instanceof Activity) return (Activity) c;
            c = ((ContextWrapper) c).getBaseContext();
        }
        return null;
    }
}
