package io.github.nativeview.android;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.TextPaint;
import android.text.style.BackgroundColorSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.MetricAffectingSpan;
import android.text.style.StrikethroughSpan;
import android.text.style.UnderlineSpan;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ImageView;
import android.widget.RadioButton;
import android.widget.ScrollView;
import android.widget.Switch;
import android.widget.TextView;

import io.github.nativeview.host.ParagraphSlabs;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.SceneSemantics.TextStyle;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.lang.reflect.Method;
import java.util.function.Consumer;

/**
 * Applies the published standard tables of one node to its Android {@link View}. Per-view
 * styling objects (background drawable, accessibility delegate) live in {@link ViewState} and are
 * reused across frames, so restyling a node allocates nothing in steady state.
 */
final class NvViewStyle {
    private NvViewStyle() {}

    /** Reusable per-view styling state. */
    static final class ViewState {
        GradientDrawable background;
        OutlineDrawable outline;
        final A11y a11y = new A11y();
        /** Non-editable text selectability last applied to a {@link TextView}. */
        boolean textSelectable;
        /** True when {@link #applyAccessibility} last applied a non-empty {@code Accessibility.LABEL}. */
        boolean hasA11yLabel;
        /** True when {@link NvSceneRenderer#bindFocus} has installed an {@link View.OnFocusChangeListener}. */
        boolean focusBound;
        boolean boxStyled, hasBoxDrawable, lastClipToOutline;
        int lastBgArgb, lastBorderArgb, lastBorderPx, lastRadiusBits, lastPaintBorderBits;
    }

    /**
     * Background, border, radius, opacity, z order, and visibility from `nv.visual` / `nv.overlay`.
     * When {@code preserveDefaultBackground} is {@code true} (native view components), never clears
     * a view's platform-default background unless NV previously attached {@link ViewState#background}.
     */
    static void applyBox(
            View view, ViewState st, Tables t, SceneReader s, int index, float density,
            boolean preserveDefaultBackground) {
        final boolean displayNone = SceneSemantics.displayNone(s, index);
        final int row = s.rowOf(t.visual, index);
        final boolean paintView = view instanceof NvAndroidPaintView;
        if (row < 0) {
            if (view instanceof BoxFrameLayout) ((BoxFrameLayout) view).setClipOverflow(false);
            clearBoxBackground(view, st, paintView, preserveDefaultBackground);
            clearBoxOutline(view, st);
            if (view.getAlpha() != 1f) view.setAlpha(1f);
            if (view.getTranslationZ() != 0f) view.setTranslationZ(0f);
            final int vis = displayNone ? View.GONE : View.VISIBLE;
            if (view.getVisibility() != vis) view.setVisibility(vis);
            st.boxStyled = true;
            return;
        }
        final TableReader v = t.visual;
        final int bg = v.color(row, NvTables.Visual.BACKGROUND);
        final int border = v.color(row, NvTables.Visual.BORDER_COLOR);
        final float borderWidth = Math.max(0f, SceneSemantics.finite(v.f32(row, NvTables.Visual.BORDER_WIDTH), 0f));
        final float radius = Math.max(0f, SceneSemantics.finite(v.f32(row, NvTables.Visual.BORDER_RADIUS), 0f));
        final int outline = v.color(row, NvTables.Visual.OUTLINE_COLOR);
        final float outlineWidth = Math.max(0f, SceneSemantics.finite(v.f32(row, NvTables.Visual.OUTLINE_WIDTH), 0f));
        final float outlineOffset = SceneSemantics.finite(v.f32(row, NvTables.Visual.OUTLINE_OFFSET), 0f);
        final boolean stroke = Rgba.a(border) != 0 && borderWidth > 0f;
        if (Rgba.a(bg) != 0 || stroke || radius > 0f) {
            final int bgArgb = Rgba.toArgb(bg);
            final int borderArgb = Rgba.toArgb(border);
            final float radiusPx = radius * density;
            final int radiusBits = Float.floatToRawIntBits(radiusPx);
            final int strokePx = stroke ? Math.max(1, Math.round(borderWidth * density)) : 0;
            final float paintStrokePx = stroke ? Math.max(1f, borderWidth * density) : 0f;
            final int paintStrokeBits = Float.floatToRawIntBits(paintStrokePx);
            final boolean clipOutline = radius > 0f;
            if (st.background == null) { st.background = new GradientDrawable(); st.hasBoxDrawable = false; }
            final GradientDrawable d = st.background;
            final boolean wasStyled = st.hasBoxDrawable && view.getBackground() == d;
            if (!wasStyled || st.lastBgArgb != bgArgb) { d.setColor(bgArgb); st.lastBgArgb = bgArgb; }
            if (!wasStyled || st.lastRadiusBits != radiusBits) d.setCornerRadius(radiusPx);
            if (paintView) {
                if (!wasStyled || st.lastBorderPx != 0) { d.setStroke(0, 0); st.lastBorderPx = 0; }
                final int paintColor = stroke ? borderArgb : 0;
                if (!wasStyled || st.lastBorderArgb != paintColor
                        || st.lastPaintBorderBits != paintStrokeBits || st.lastRadiusBits != radiusBits) {
                    ((NvAndroidPaintView) view).setBoxBorder(paintColor, paintStrokePx, radiusPx);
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
            if (view.getBackground() != d) view.setBackground(d);
            if (!st.boxStyled || st.lastClipToOutline != clipOutline) {
                view.setClipToOutline(clipOutline);
                st.lastClipToOutline = clipOutline;
            }
        } else {
            clearBoxBackground(view, st, paintView, preserveDefaultBackground);
        }
        applyBoxOutline(view, st, outline, outlineWidth, outlineOffset, radius, density);
        if (view instanceof BoxFrameLayout) {
            final boolean clipsOverflow = v.u32(row, NvTables.Visual.OVERFLOW_X) != NvTables.Values.Overflow.VISIBLE
                    || v.u32(row, NvTables.Visual.OVERFLOW_Y) != NvTables.Values.Overflow.VISIBLE;
            ((BoxFrameLayout) view).setClipOverflow(clipsOverflow);
        }
        final float alpha = Math.max(0f, Math.min(1f, SceneSemantics.finite(v.f32(row, NvTables.Visual.OPACITY), 1f)));
        if (view.getAlpha() != alpha) view.setAlpha(alpha);
        final float z = v.i32(row, NvTables.Visual.Z_INDEX) * density;
        if (view.getTranslationZ() != z) view.setTranslationZ(z);
        // GONE for display:none / closed Overlay; INVISIBLE keeps space for visibility:hidden.
        final int vis = displayNone
                ? View.GONE
                : (v.u32(row, NvTables.Visual.VISIBILITY) == NvTables.Values.Visibility.HIDDEN
                        ? View.INVISIBLE
                        : View.VISIBLE);
        if (view.getVisibility() != vis) view.setVisibility(vis);
        st.boxStyled = true;
    }

    private static void clearBoxBackground(View view, ViewState st, boolean paintView, boolean preserveDefaultBackground) {
        if ((!preserveDefaultBackground && view.getBackground() != null)
                || (st.background != null && view.getBackground() == st.background)) {
            view.setBackground(null);
        }
        if (!st.boxStyled || st.lastClipToOutline) {
            view.setClipToOutline(false);
            st.lastClipToOutline = false;
        }
        if (paintView && (!st.boxStyled || st.lastBorderArgb != 0 || st.lastPaintBorderBits != 0)) {
            ((NvAndroidPaintView) view).setBoxBorder(0, 0f, 0f);
            st.lastBorderArgb = 0;
            st.lastPaintBorderBits = 0;
        }
        st.hasBoxDrawable = false;
    }

    static void clearBoxOutline(View view, ViewState st) {
        if (st.outline != null) {
            st.outline.detach();
            view.getOverlay().remove(st.outline);
            st.outline = null;
            if (view instanceof BoxFrameLayout && view.getBackground() == null) view.setWillNotDraw(true);
        }
    }

    private static void applyBoxOutline(
            View view, ViewState st, int outlineRgba, float outlineWidthDp, float outlineOffsetDp,
            float radiusDp, float density) {
        if (Rgba.a(outlineRgba) == 0 || outlineWidthDp <= 0f) {
            clearBoxOutline(view, st);
            return;
        }
        if (st.outline == null) {
            st.outline = new OutlineDrawable(view);
            view.getOverlay().add(st.outline);
            // ViewGroup defaults to WILL_NOT_DRAW, skipping onDrawForeground (ViewOverlay) on transparent boxes.
            if (view instanceof ViewGroup) view.setWillNotDraw(false);
        }
        st.outline.update(Rgba.toArgb(outlineRgba), outlineWidthDp * density, outlineOffsetDp * density, radiusDp * density);
    }

    /** Layout-neutral focus/emphasis outline painted via {@link View#getOverlay()} above children and outside bounds. */
    static final class OutlineDrawable extends Drawable implements View.OnLayoutChangeListener {
        private final View host;
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF rect = new RectF();
        private final SceneSemantics.OutlineShape shape = new SceneSemantics.OutlineShape();
        private float widthPx, offsetPx, radiusPx;
        private int colorArgb;
        private boolean initialized;

        OutlineDrawable(View host) {
            this.host = host;
            paint.setStyle(Paint.Style.STROKE);
            host.addOnLayoutChangeListener(this);
        }

        void detach() {
            host.removeOnLayoutChangeListener(this);
        }

        void update(int argb, float wPx, float offPx, float rPx) {
            if (initialized && colorArgb == argb
                    && Float.floatToRawIntBits(widthPx) == Float.floatToRawIntBits(wPx)
                    && Float.floatToRawIntBits(offsetPx) == Float.floatToRawIntBits(offPx)
                    && Float.floatToRawIntBits(radiusPx) == Float.floatToRawIntBits(rPx)) {
                syncBounds(host.getWidth(), host.getHeight());
                return;
            }
            initialized = true;
            colorArgb = argb;
            paint.setColor(argb);
            paint.setStrokeWidth(wPx);
            widthPx = wPx; offsetPx = offPx; radiusPx = rPx;
            syncBounds(host.getWidth(), host.getHeight());
            invalidateSelf();
        }

        void syncBounds(int w, int h) {
            final float extent = offsetPx + widthPx;
            final int pad = Float.isFinite(extent) && extent > 0f
                    ? Math.min(16384, (int) Math.ceil(extent))
                    : 0;
            final int bw = w > 0 ? w : 0;
            final int bh = h > 0 ? h : 0;
            final Rect b = getBounds();
            final int left = -pad;
            final int top = -pad;
            final int right = bw + pad;
            final int bottom = bh + pad;
            if (b.left != left || b.top != top || b.right != right || b.bottom != bottom) {
                setBounds(left, top, right, bottom);
            }
        }

        @Override
        public void onLayoutChange(
                View v, int left, int top, int right, int bottom,
                int oldLeft, int oldTop, int oldRight, int oldBottom) {
            syncBounds(right - left, bottom - top);
        }

        @Override public void draw(Canvas canvas) {
            final float w = host.getWidth(), h = host.getHeight();
            if (!SceneSemantics.computeOutline(0f, 0f, w, h, radiusPx, widthPx, offsetPx, shape)) return;
            rect.set(shape.x, shape.y, shape.x + shape.width, shape.y + shape.height);
            if (shape.radius > 0f) canvas.drawRoundRect(rect, shape.radius, shape.radius, paint);
            else canvas.drawRect(rect, paint);
        }

        @Override public void setAlpha(int alpha) { paint.setAlpha(alpha); }
        @Override public void setColorFilter(ColorFilter cf) { paint.setColorFilter(cf); }
        @SuppressWarnings("deprecation")
        @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
        @Override protected void onBoundsChange(Rect bounds) { super.onBoundsChange(bounds); }
    }

    static TextView createTextView(Context context) {
        final TextView tv = new TextView(context);
        tv.setIncludeFontPadding(false);
        tv.setPadding(0, 0, 0, 0);
        return tv;
    }

    static void applyScrollOverscroll(NvViewNode n, SceneReader s, Tables t, int index, int axes) {
        final int r = s.rowOf(t.scroll, index);
        final int mX = t.scroll.u32(r, NvTables.Scroll.OVERSCROLL_BEHAVIOR_X) == NvTables.Values.OverscrollBehavior.NONE
                ? View.OVER_SCROLL_NEVER : View.OVER_SCROLL_IF_CONTENT_SCROLLS;
        final int mY = t.scroll.u32(r, NvTables.Scroll.OVERSCROLL_BEHAVIOR_Y) == NvTables.Values.OverscrollBehavior.NONE
                ? View.OVER_SCROLL_NEVER : View.OVER_SCROLL_IF_CONTENT_SCROLLS;
        if (axes == NvTables.Values.ScrollAxes.HORIZONTAL) n.view.setOverScrollMode(mX);
        else if (axes == NvTables.Values.ScrollAxes.VERTICAL) n.view.setOverScrollMode(mY);
        else if (axes == NvTables.Values.ScrollAxes.BOTH) {
            n.view.setOverScrollMode(mY);
            ((ViewGroup) n.view).getChildAt(0).setOverScrollMode(mX);
        }
    }

    static void syncLeafText(TextView tv, SceneReader s, Tables tables, int i, float density) {
        final int pSlot = s.paragraphSlot(i);
        if (pSlot >= 0) {
            final ParagraphSlabs ps = s.paragraphs();
            applyParagraphLayout(tv, ps.textAlign(pSlot), ps.baseDirection(pSlot));
            final int rOff = ps.runOffset(pSlot), rLen = ps.runCount(pSlot);
            if (rLen > 0) tv.setText(buildParagraphSpannable(ps, pSlot, rOff, rLen, density));
            else { final String text = ps.text(pSlot); if (!text.contentEquals(tv.getText())) tv.setText(text); }
        } else {
            final String text = s.text(tables.text, s.rowOf(tables.text, i), NvTables.Text.TEXT);
            if (!text.contentEquals(tv.getText())) tv.setText(text);
        }
    }

    /** Keeps a container/scroll node's owned {@link TextView} synced with its {@code nv.text} + {@code nv.typography}. */
    static void syncOwnText(
            Context context, NvViewNode n, SceneReader s, Tables t, int index, TextStyle st, boolean pressable) {
        final String text = n.content != null ? SceneSemantics.ownTextOf(s, t, index) : "";
        if (text.isEmpty()) {
            if (n.ownText != null) { detach(n.ownText); n.ownText = null; }
            return;
        }
        if (n.ownText == null) {
            n.ownText = createTextView(context);
            n.ownText.setLayoutParams(new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT, Gravity.TOP | Gravity.START));
        }
        applyText(n.ownText, st.resolve(s, t, index), s.facts().layoutDirectionAt(index));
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

    static void applyText(TextView tv, TextStyle st, int layoutDir) {
        tv.setTextColor(Rgba.toArgb(st.color));
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, st.fontSize);  // sanitized by SceneSemantics
        tv.setTypeface(NvTextMeasurer.typeface(st.fontWeight, st.italic));
        tv.setLetterSpacing(st.letterSpacing != 0f && st.fontSize > 0f ? st.letterSpacing / st.fontSize : 0f);
        applyParagraphLayout(tv, st.align, layoutDir == NvRuntimeAbi.LAYOUT_DIR_RTL
                ? NvRuntimeAbi.BASE_DIR_RTL : NvRuntimeAbi.BASE_DIR_LTR);
    }

    static void applyParagraphLayout(TextView tv, int align, int baseDirection) {
        if (baseDirection == NvRuntimeAbi.BASE_DIR_RTL) {
            tv.setTextDirection(View.TEXT_DIRECTION_RTL);
        } else if (baseDirection == NvRuntimeAbi.BASE_DIR_LTR) {
            tv.setTextDirection(View.TEXT_DIRECTION_LTR);
        } else {
            tv.setTextDirection(View.TEXT_DIRECTION_FIRST_STRONG);
        }
        final int h;
        final int ta;
        switch (align) {
            case NvTables.Values.TextAlign.CENTER:
                h = Gravity.CENTER_HORIZONTAL;
                ta = View.TEXT_ALIGNMENT_CENTER;
                break;
            case NvTables.Values.TextAlign.LEFT:
                h = Gravity.LEFT;
                ta = View.TEXT_ALIGNMENT_GRAVITY;
                break;
            case NvTables.Values.TextAlign.RIGHT:
                h = Gravity.RIGHT;
                ta = View.TEXT_ALIGNMENT_GRAVITY;
                break;
            case NvTables.Values.TextAlign.END:
                h = baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? Gravity.LEFT : Gravity.RIGHT;
                ta = View.TEXT_ALIGNMENT_TEXT_END;
                break;
            default:
                h = baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? Gravity.RIGHT : Gravity.LEFT;
                ta = View.TEXT_ALIGNMENT_TEXT_START;
                break;
        }
        tv.setGravity(Gravity.TOP | h);
        tv.setTextAlignment(ta);
    }

    /** Multi-run paragraph {@link SpannableStringBuilder} with per-run colors, backgrounds, fonts, and decorations. */
    static SpannableStringBuilder buildParagraphSpannable(
            ParagraphSlabs ps, int pSlot, int rOff, int rLen, float density) {
        final SpannableStringBuilder sb = new SpannableStringBuilder();
        for (int k = 0; k < rLen; k++) {
            final int idx = rOff + k;
            final String piece = ps.runText(pSlot, idx);
            if (piece.isEmpty()) continue;
            final int start = sb.length();
            sb.append(piece);
            final int end = sb.length();
            final boolean hidden = (ps.runFlags(idx) & NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0;
            final int fg = hidden ? Color.TRANSPARENT : Rgba.toArgb(ps.runColor(idx));
            sb.setSpan(new ForegroundColorSpan(fg), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int bg = ps.runBackground(idx);
            if (!hidden && (bg >>> 24) != 0) {
                sb.setSpan(new BackgroundColorSpan(Rgba.toArgb(bg)), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            final float rawSize = ps.runFontSize(idx);
            final float sizePx = (Float.isFinite(rawSize) && rawSize > 0f ? rawSize : SceneSemantics.DEFAULT_FONT_SIZE) * density;
            final int weight = ps.runFontWeight(idx);
            final boolean italic = ps.runFontStyle(idx) != NvTables.Values.FontStyle.NORMAL;
            final String family = ps.runFontFamily(idx);
            final float ls = SceneSemantics.finite(ps.runLetterSpacing(idx), 0f);
            sb.setSpan(new MetricAffectingSpan() {
                @Override
                public void updateDrawState(TextPaint tp) {
                    apply(tp);
                }

                @Override
                public void updateMeasureState(TextPaint tp) {
                    apply(tp);
                }

                private void apply(TextPaint tp) {
                    tp.setTextSize(sizePx);
                    tp.setTypeface(NvTextMeasurer.typeface(weight, italic, family));
                    if (ls != 0f && sizePx > 0f) tp.setLetterSpacing((ls * density) / sizePx);
                }
            }, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int deco = ps.runTextDecoration(idx);
            if ((deco & NvTables.Values.TextDecoration.UNDERLINE) != 0) {
                sb.setSpan(new UnderlineSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            if ((deco & NvTables.Values.TextDecoration.LINE_THROUGH) != 0) {
                sb.setSpan(new StrikethroughSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
        }
        return sb;
    }

    /** Applies non-editable native selection handles strictly for {@code UserSelect.TEXT | ALL}. */
    static void applyTextSelectable(TextView tv, ViewState st, int userSelect) {
        final boolean selectable = userSelect == NvTables.Values.UserSelect.TEXT
                || userSelect == NvTables.Values.UserSelect.ALL;
        if (st.textSelectable != selectable) {
            tv.setTextIsSelectable(selectable);
            st.textSelectable = selectable;
        }
    }

    /** Syncs native focusability flags, preserving {@link ViewState#textSelectable} on text views. */
    static void applyFocusable(View view, ViewState st, boolean focusable) {
        if (focusable) {
            if (!view.isFocusable()) view.setFocusable(true);
            if (!view.isFocusableInTouchMode()) view.setFocusableInTouchMode(true);
        } else if (!st.textSelectable) {
            if (view.isFocusable()) view.setFocusable(false);
            if (view.isFocusableInTouchMode()) view.setFocusableInTouchMode(false);
        }
    }

    /** TalkBack node info of one view, refreshed in place each frame. */
    static final class A11y extends View.AccessibilityDelegate {
        int role = -1;
        int checked = -1;
        int current = -1;
        String hint = "";
        String valueText = "";

        @Override
        public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(host, info);
            final String cls = className(role);
            if (cls != null) info.setClassName(cls);
            info.setEnabled(!isSubtreeDisabled(host, null));
            if (checked >= 0) { info.setCheckable(true); setChecked(info, checked); }
            if (Build.VERSION.SDK_INT >= 28 && role == NvTables.Values.AriaRole.HEADING) info.setHeading(true);
            if (Build.VERSION.SDK_INT >= 26 && !hint.isEmpty()) info.setHintText(hint);
            if (Build.VERSION.SDK_INT >= 30) {
                final String sd = SceneSemantics.stateDescription(valueText, current);
                if (!sd.isEmpty()) info.setStateDescription(sd);
            }
        }
    }

    // API 36 AccessibilityNodeInfo.setChecked(int) (FALSE=0, TRUE=1, PARTIAL=2); reflective for compileSdk 35.
    private static final Method A11Y_SET_CHECKED_INT = findSetCheckedInt();
    private static Method findSetCheckedInt() {
        if (Build.VERSION.SDK_INT < 36) return null;
        try { return AccessibilityNodeInfo.class.getMethod("setChecked", int.class); }
        catch (NoSuchMethodException ignored) { return null; }
    }
    @SuppressWarnings("deprecation")
    private static void setChecked(AccessibilityNodeInfo info, int checked) {
        if (A11Y_SET_CHECKED_INT != null) {
            int s = checked == NvTables.Values.AriaTriState.TRUE ? 1 : checked == NvTables.Values.AriaTriState.MIXED ? 2 : 0;
            try { A11Y_SET_CHECKED_INT.invoke(info, s); return; } catch (ReflectiveOperationException ignored) {}
        }
        info.setChecked(checked == NvTables.Values.AriaTriState.TRUE);
    }

    /**
     * Label, hint, role, heading, hidden, checked / selected, disabled, and test id for TalkBack.
     * When {@code preserveDefaultLabel} is {@code true} (native view components), never clears a
     * view's own content description unless NV previously applied an {@code Accessibility.LABEL}.
     */
    static void applyAccessibility(
            View view, ViewState st, Tables t, SceneReader s, int index, boolean interactive,
            boolean preserveDefaultLabel) {
        final int row = s.rowOf(t.accessibility, index);
        final int idRow = s.rowOf(t.debugId, index);
        view.setTag(idRow < 0 ? null : s.text(t.debugId, idRow, NvTables.DebugId.TEST_ID));
        view.setEnabled(!SceneSemantics.ownDisabled(s, t, index));
        if (row < 0) {
            if (!preserveDefaultLabel || st.hasA11yLabel) {
                view.setContentDescription(null);
                st.hasA11yLabel = false;
            }
            view.setAccessibilityDelegate(null);
            view.setSelected(false);
            view.setImportantForAccessibility(interactive ? View.IMPORTANT_FOR_ACCESSIBILITY_YES : View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
            return;
        }
        final TableReader a = t.accessibility;
        final String label = s.text(a, row, NvTables.Accessibility.LABEL);
        final A11y d = st.a11y;
        d.hint = s.text(a, row, NvTables.Accessibility.HINT);
        d.valueText = s.text(a, row, NvTables.Accessibility.VALUE_TEXT);
        d.role = a.u32Or(row, NvTables.Accessibility.ROLE, -1);
        d.checked = a.u32Or(row, NvTables.Accessibility.CHECKED, -1);
        d.current = a.u32Or(row, NvTables.Accessibility.CURRENT, -1);
        if (!label.isEmpty()) {
            view.setContentDescription(label);
            st.hasA11yLabel = true;
        } else if (!preserveDefaultLabel || st.hasA11yLabel) {
            view.setContentDescription(null);
            st.hasA11yLabel = false;
        }
        view.setImportantForAccessibility(a.bool(row, NvTables.Accessibility.HIDDEN)
                ? View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS : View.IMPORTANT_FOR_ACCESSIBILITY_YES);
        view.setSelected(a.u32Or(row, NvTables.Accessibility.SELECTED, -1) == NvTables.Values.AriaTriState.TRUE
                || d.current >= 0);
        view.setAccessibilityDelegate(d);
    }

    /** True when {@code view} or any ancestor below {@code stopAt} (nullable) has {@code !isEnabled()}. */
    static boolean isSubtreeDisabled(View view, View stopAt) {
        for (View v = view; v != null && v != stopAt; ) {
            if (!v.isEnabled()) return true;
            final ViewParent p = v.getParent();
            v = p instanceof View ? (View) p : null;
        }
        return false;
    }

    static int px(float dp, float density) { return Float.isFinite(dp) ? Math.round(dp * density) : 0; }

    static void detach(View v) {
        final ViewParent p = v.getParent();
        if (p instanceof ViewGroup) ((ViewGroup) p).removeView(v);
    }

    /** Unwraps {@link ContextWrapper} chains to find the hosting {@link Activity}, or {@code null}. */
    static Activity findActivity(Context context) {
        Context c = context;
        while (c instanceof ContextWrapper) {
            if (c instanceof Activity) return (Activity) c;
            c = ((ContextWrapper) c).getBaseContext();
        }
        return null;
    }

    private static String className(int role) {
        switch (role) {
            case NvTables.Values.AriaRole.BUTTON:
            case NvTables.Values.AriaRole.LINK: return Button.class.getName();
            case NvTables.Values.AriaRole.CHECKBOX: return CheckBox.class.getName();
            case NvTables.Values.AriaRole.SWITCH: return Switch.class.getName();
            case NvTables.Values.AriaRole.RADIO: return RadioButton.class.getName();
            case NvTables.Values.AriaRole.IMAGE: return ImageView.class.getName();
            default: return null;
        }
    }

    private static void drawViewportClipped(View v, Canvas c, Consumer<Canvas> drawSuper) {
        final int s = c.save();
        c.clipRect(v.getScrollX(), v.getScrollY(), v.getScrollX() + v.getWidth(), v.getScrollY() + v.getHeight());
        try { drawSuper.accept(c); } finally { c.restoreToCount(s); }
    }

    /**
     * Container {@link FrameLayout} that clips child drawing to its viewport box in
     * {@link #dispatchDraw} when {@code overflow != VISIBLE}, leaving {@link View#getOverlay()}
     * ({@link OutlineDrawable} focus rings) unclipped and avoiding per-frame {@code getClipBounds}
     * allocations.
     */
    static final class BoxFrameLayout extends FrameLayout {
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private boolean clipOverflow;

        BoxFrameLayout(Context context) {
            super(context);
            setClipChildren(false);
        }

        void setClipOverflow(boolean clip) {
            if (clipOverflow != clip) {
                clipOverflow = clip;
                invalidate();
            }
        }

        boolean clipsOverflow() { return clipOverflow; }

        @Override
        protected void dispatchDraw(Canvas c) {
            if (clipOverflow) drawViewportClipped(this, c, superDispatch);
            else super.dispatchDraw(c);
        }
    }

    static BoxFrameLayout newBoxView(Context context) { return new BoxFrameLayout(context); }

    /** ScrollView that clips child drawing to its viewport box even under a {@code setClipChildren(false)} parent, without clipping {@link View#getOverlay()}. */
    static ScrollView newScrollView(Context context) {
        return new ScrollView(context) {
            private final Consumer<Canvas> superDispatch = super::dispatchDraw;
            @Override protected void dispatchDraw(Canvas c) { drawViewportClipped(this, c, superDispatch); }
        };
    }

    static HorizontalScrollView newHorizontalScrollView(Context context) {
        return new HorizontalScrollView(context) {
            private final Consumer<Canvas> superDispatch = super::dispatchDraw;
            @Override protected void dispatchDraw(Canvas c) { drawViewportClipped(this, c, superDispatch); }
        };
    }
}
