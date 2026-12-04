package dev.nve.android;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Color;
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
import android.widget.ImageView;
import android.widget.RadioButton;
import android.widget.Switch;
import android.widget.TextView;

import dev.nve.host.ParagraphSlabs;
import dev.nve.host.Rgba;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.SceneSemantics.Tables;
import dev.nve.host.SceneSemantics.TextStyle;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveRuntimeAbi;
import dev.nve.host.generated.NveTables;

import java.lang.reflect.Method;

/**
 * Applies the published standard tables of one node to its Android {@link View}. Per-view
 * styling objects (background drawable, accessibility delegate) live in {@link ViewState} and are
 * reused across frames, so restyling a node allocates nothing in steady state.
 */
final class NveViewStyle {
    private NveViewStyle() {}

    /** Reusable per-view styling state. */
    static final class ViewState {
        GradientDrawable background;
        final A11y a11y = new A11y();
        /** Non-editable text selectability last applied to a {@link TextView}. */
        boolean textSelectable;
        /** True when {@link #applyAccessibility} last applied a non-empty {@code Accessibility.LABEL}. */
        boolean hasA11yLabel;
    }

    /** Background, border, radius, opacity, z order, and visibility from `nve.visual` / `nve.overlay`. */
    static void applyBox(View view, ViewState st, Tables t, SceneReader s, int index, float density) {
        applyBox(view, st, t, s, index, density, false);
    }

    /**
     * Background, border, radius, opacity, z order, and visibility from `nve.visual` / `nve.overlay`.
     * When {@code preserveDefaultBackground} is {@code true} (native view components), never clears
     * a view's platform-default background unless NVE previously attached {@link ViewState#background}.
     */
    static void applyBox(
            View view, ViewState st, Tables t, SceneReader s, int index, float density,
            boolean preserveDefaultBackground) {
        final boolean displayNone = SceneSemantics.displayNone(s, index);
        final int row = s.rowOf(t.visual, index);
        final boolean paintView = view instanceof NveAndroidPaintView;
        if (row < 0) {
            if (!preserveDefaultBackground || (st.background != null && view.getBackground() == st.background)) {
                view.setBackground(null);
            }
            view.setClipToOutline(false);
            if (paintView) ((NveAndroidPaintView) view).setBoxBorder(0, 0f, 0f);
            view.setAlpha(1f);
            view.setTranslationZ(0f);
            view.setVisibility(displayNone ? View.GONE : View.VISIBLE);
            return;
        }
        final TableReader v = t.visual;
        final int bg = v.color(row, NveTables.Visual.BACKGROUND);
        final int border = v.color(row, NveTables.Visual.BORDER_COLOR);
        final float borderWidth = Math.max(0f, SceneSemantics.finite(v.f32(row, NveTables.Visual.BORDER_WIDTH), 0f));
        final float radius = Math.max(0f, SceneSemantics.finite(v.f32(row, NveTables.Visual.BORDER_RADIUS), 0f));
        final boolean stroke = Rgba.a(border) != 0 && borderWidth > 0f;
        if (Rgba.a(bg) != 0 || stroke || radius > 0f) {
            if (st.background == null) st.background = new GradientDrawable();
            final GradientDrawable d = st.background;
            d.setColor(Rgba.toArgb(bg));
            d.setCornerRadius(radius * density);
            if (paintView) {
                d.setStroke(0, 0);
                ((NveAndroidPaintView) view).setBoxBorder(stroke ? Rgba.toArgb(border) : 0, stroke ? Math.max(1f, borderWidth * density) : 0f, radius * density);
            } else {
                d.setStroke(stroke ? Math.max(1, Math.round(borderWidth * density)) : 0, Rgba.toArgb(border));
            }
            if (view.getBackground() != d) view.setBackground(d);
            view.setClipToOutline(radius > 0f);
        } else {
            if (!preserveDefaultBackground || (st.background != null && view.getBackground() == st.background)) {
                view.setBackground(null);
            }
            view.setClipToOutline(false);
            if (paintView) ((NveAndroidPaintView) view).setBoxBorder(0, 0f, 0f);
        }
        view.setAlpha(Math.max(0f, Math.min(1f, SceneSemantics.finite(v.f32(row, NveTables.Visual.OPACITY), 1f))));
        view.setTranslationZ(v.i32(row, NveTables.Visual.Z_INDEX) * density);
        // GONE for display:none / closed Overlay; INVISIBLE keeps space for visibility:hidden.
        view.setVisibility(displayNone
                ? View.GONE
                : (v.u32(row, NveTables.Visual.VISIBILITY) == NveTables.Values.Visibility.HIDDEN
                        ? View.INVISIBLE
                        : View.VISIBLE));
    }

    static void applyText(TextView tv, TextStyle st) {
        tv.setTextColor(Rgba.toArgb(st.color));
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, st.fontSize);  // sanitized by SceneSemantics
        tv.setTypeface(NveTextMeasurer.typeface(st.fontWeight, st.italic));
        applyParagraphLayout(tv, st.align, NveRuntimeAbi.BASE_DIR_AUTO);
    }

    static void applyParagraphLayout(TextView tv, int align, int baseDirection) {
        if (baseDirection == NveRuntimeAbi.BASE_DIR_RTL) {
            tv.setTextDirection(View.TEXT_DIRECTION_RTL);
        } else if (baseDirection == NveRuntimeAbi.BASE_DIR_LTR) {
            tv.setTextDirection(View.TEXT_DIRECTION_LTR);
        } else {
            tv.setTextDirection(View.TEXT_DIRECTION_FIRST_STRONG);
        }
        final int h;
        final int ta;
        switch (align) {
            case NveTables.Values.TextAlign.CENTER:
                h = Gravity.CENTER_HORIZONTAL;
                ta = View.TEXT_ALIGNMENT_CENTER;
                break;
            case NveTables.Values.TextAlign.LEFT:
                h = Gravity.LEFT;
                ta = View.TEXT_ALIGNMENT_GRAVITY;
                break;
            case NveTables.Values.TextAlign.RIGHT:
                h = Gravity.RIGHT;
                ta = View.TEXT_ALIGNMENT_GRAVITY;
                break;
            case NveTables.Values.TextAlign.END:
                h = baseDirection == NveRuntimeAbi.BASE_DIR_RTL ? Gravity.LEFT : Gravity.RIGHT;
                ta = View.TEXT_ALIGNMENT_TEXT_END;
                break;
            default:
                h = baseDirection == NveRuntimeAbi.BASE_DIR_RTL ? Gravity.RIGHT : Gravity.LEFT;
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
            final boolean hidden = (ps.runFlags(idx) & NveRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0;
            final int fg = hidden ? Color.TRANSPARENT : Rgba.toArgb(ps.runColor(idx));
            sb.setSpan(new ForegroundColorSpan(fg), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int bg = ps.runBackground(idx);
            if (!hidden && (bg >>> 24) != 0) {
                sb.setSpan(new BackgroundColorSpan(Rgba.toArgb(bg)), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            final float rawSize = ps.runFontSize(idx);
            final float sizePx = (Float.isFinite(rawSize) && rawSize > 0f ? rawSize : SceneSemantics.DEFAULT_FONT_SIZE) * density;
            final int weight = ps.runFontWeight(idx);
            final boolean italic = ps.runFontStyle(idx) != NveTables.Values.FontStyle.NORMAL;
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
                    tp.setTypeface(NveTextMeasurer.typeface(weight, italic, family));
                    if (ls != 0f && sizePx > 0f) tp.setLetterSpacing((ls * density) / sizePx);
                }
            }, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int deco = ps.runTextDecoration(idx);
            if ((deco & NveTables.Values.TextDecoration.UNDERLINE) != 0) {
                sb.setSpan(new UnderlineSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            if ((deco & NveTables.Values.TextDecoration.LINE_THROUGH) != 0) {
                sb.setSpan(new StrikethroughSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
        }
        return sb;
    }

    /** Applies non-editable native selection handles strictly for {@code UserSelect.TEXT | ALL}. */
    static void applyTextSelectable(TextView tv, ViewState st, int userSelect) {
        final boolean selectable = userSelect == NveTables.Values.UserSelect.TEXT
                || userSelect == NveTables.Values.UserSelect.ALL;
        if (st.textSelectable != selectable) {
            tv.setTextIsSelectable(selectable);
            st.textSelectable = selectable;
        }
    }

    /** TalkBack node info of one view, refreshed in place each frame. */
    static final class A11y extends View.AccessibilityDelegate {
        int role = -1;
        int checked = -1;
        boolean disabled;
        String hint = "";
        String valueText = "";

        @Override
        public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(host, info);
            final String cls = className(role);
            if (cls != null) info.setClassName(cls);
            info.setEnabled(!disabled);
            if (checked >= 0) { info.setCheckable(true); setChecked(info, checked); }
            if (Build.VERSION.SDK_INT >= 28 && role == NveTables.Values.AriaRole.HEADING) info.setHeading(true);
            if (Build.VERSION.SDK_INT >= 26 && !hint.isEmpty()) info.setHintText(hint);
            if (Build.VERSION.SDK_INT >= 30 && !valueText.isEmpty()) info.setStateDescription(valueText);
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
            int s = checked == NveTables.Values.AriaTriState.TRUE ? 1 : checked == NveTables.Values.AriaTriState.MIXED ? 2 : 0;
            try { A11Y_SET_CHECKED_INT.invoke(info, s); return; } catch (ReflectiveOperationException ignored) {}
        }
        info.setChecked(checked == NveTables.Values.AriaTriState.TRUE);
    }

    /** Label, hint, role, heading, hidden, checked / selected, disabled, and test id for TalkBack. */
    static void applyAccessibility(View view, ViewState st, Tables t, SceneReader s, int index, boolean interactive) {
        applyAccessibility(view, st, t, s, index, interactive, false);
    }

    /**
     * Label, hint, role, heading, hidden, checked / selected, disabled, and test id for TalkBack.
     * When {@code preserveDefaultLabel} is {@code true} (native view components), never clears a
     * view's own content description unless NVE previously applied an {@code Accessibility.LABEL}.
     */
    static void applyAccessibility(
            View view, ViewState st, Tables t, SceneReader s, int index, boolean interactive,
            boolean preserveDefaultLabel) {
        final int row = s.rowOf(t.accessibility, index);
        final int idRow = s.rowOf(t.debugId, index);
        view.setTag(idRow < 0 ? null : s.text(t.debugId, idRow, NveTables.DebugId.TEST_ID));
        final boolean disabled = SceneSemantics.disabled(s, t, index);
        view.setEnabled(!disabled);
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
        final String label = s.text(a, row, NveTables.Accessibility.LABEL);
        final A11y d = st.a11y;
        d.hint = s.text(a, row, NveTables.Accessibility.HINT);
        d.valueText = s.text(a, row, NveTables.Accessibility.VALUE_TEXT);
        d.role = a.u32Or(row, NveTables.Accessibility.ROLE, -1);
        d.checked = a.u32Or(row, NveTables.Accessibility.CHECKED, -1);
        d.disabled = disabled;
        if (!label.isEmpty()) {
            view.setContentDescription(label);
            st.hasA11yLabel = true;
        } else if (!preserveDefaultLabel || st.hasA11yLabel) {
            view.setContentDescription(null);
            st.hasA11yLabel = false;
        }
        view.setImportantForAccessibility(a.bool(row, NveTables.Accessibility.HIDDEN)
                ? View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS : View.IMPORTANT_FOR_ACCESSIBILITY_YES);
        view.setSelected(a.u32Or(row, NveTables.Accessibility.SELECTED, -1) == NveTables.Values.AriaTriState.TRUE);
        view.setAccessibilityDelegate(d);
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
            case NveTables.Values.AriaRole.BUTTON:
            case NveTables.Values.AriaRole.LINK: return Button.class.getName();
            case NveTables.Values.AriaRole.CHECKBOX: return CheckBox.class.getName();
            case NveTables.Values.AriaRole.SWITCH: return Switch.class.getName();
            case NveTables.Values.AriaRole.RADIO: return RadioButton.class.getName();
            case NveTables.Values.AriaRole.IMAGE: return ImageView.class.getName();
            default: return null;
        }
    }
}
