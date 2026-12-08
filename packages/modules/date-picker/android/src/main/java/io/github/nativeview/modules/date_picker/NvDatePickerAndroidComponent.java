package io.github.nativeview.modules.date_picker;

import android.app.Activity;
import android.app.DatePickerDialog;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.res.Configuration;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.Button;
import android.widget.FrameLayout;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.date_picker.generated.NvDatePickerPolicy;
import io.github.nativeview.modules.date_picker.generated.NvDatePickerTables;

import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.date_picker}: mounts
 * a real {@link android.widget.Button} (subtag {@code 0}) styled with single-source
 * {@link NvDatePickerPolicy} / {@code Visual} chrome that opens a real
 * {@link android.app.DatePickerDialog} (zero AndroidX!) with synced UTC {@code [min, max]} bounds,
 * clean detach dismissal, and {@code DatePickerEvent.CHANGE} dispatch carrying packed
 * {@code YYYYMMDD} in {@code payload[0]}; or a child-hosting {@link FrameLayout} (subtag {@code 1})
 * when visual children exist.
 */
public final class NvDatePickerAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_BUTTON = 0;
    static final int SUBTAG_CONTAINER = 1;

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private int reconcileDepth;

    @Override
    public Key64 tableKey() {
        return NvDatePickerTables.DatePicker.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return DatePickerModel.hasVisualChildren(scene, nodeIndex, layout)
                ? SUBTAG_CONTAINER
                : SUBTAG_BUTTON;
    }

    @Override
    public ViewGroup childContainer(View view) {
        return view instanceof FrameLayout ? (FrameLayout) view : null;
    }

    @Override
    public boolean watchesChildren() {
        return true;
    }

    @Override
    public boolean watchesTypography() {
        return true;
    }

    @Override
    public boolean ownsVisualStyle() {
        return true;
    }

    @Override
    public boolean ownsVisualStyle(int subtag) {
        return subtag == SUBTAG_BUTTON;
    }

    @Override public boolean ownsClickListener(int subtag) { return subtag == SUBTAG_BUTTON; }
    @Override public boolean hasLeafMeasurer() { return true; }
    @Override public boolean measureLeaf(Context ctx, float d, float fs, NativeRuntime.TextMeasurer tm, LeafMeasure.Input in, float[] outWh) {
        return DatePickerModel.measureLeaf(in, outWh);
    }

    @Override
    public void onReconcileStart() {
        reconcileDepth++;
    }

    @Override
    public void onReconcileEnd() {
        if (reconcileDepth > 0) reconcileDepth--;
    }

    @Override
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final float d = sanitizeDensity(density);
        final View view;
        final Button button;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            button = null;
        } else {
            button = new Button(context);
            button.setAllCaps(false);
            button.setIncludeFontPadding(false);
            button.setStateListAnimator(null);
            button.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
            button.setTextAlignment(View.TEXT_ALIGNMENT_VIEW_START);
            button.setMaxLines(1);
            button.setEllipsize(TextUtils.TruncateAt.END);
            button.setMinWidth(0);
            button.setMinimumWidth(0);
            button.setMinHeight(0);
            button.setMinimumHeight(0);
            view = button;
        }

        final NodeState state = new NodeState(context, view, button, subtag, host, d);
        states.put(nodeId, state);

        view.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || state.host == null) return;
            if (hasFocus && v.isEnabled() && !state.effectiveDisabled && !isSubtreeDisabled(v)) {
                state.host.send(r -> r.focus(nodeId, nowUs()));
            } else if (!hasFocus) {
                state.host.send(r -> r.blur(nodeId, nowUs()));
            }
        });

        if (button != null) {
            button.setOnClickListener(v -> {
                if (reconcileDepth != 0 || state.effectiveDisabled || isSubtreeDisabled(v)) return;
                openDialog(state, nodeId);
            });
            state.attachListener = new View.OnAttachStateChangeListener() {
                @Override
                public void onViewAttachedToWindow(View v) {}

                @Override
                public void onViewDetachedFromWindow(View v) {
                    state.dismissDialog();
                }
            };
            button.addOnAttachStateChangeListener(state.attachListener);
            state.layoutListener = (v, left, top, right, bottom, ol, ot, or, ob) -> {
                final int wPx = right - left;
                final int hPx = bottom - top;
                if (wPx == (or - ol) && hPx == (ob - ot)) return;
                if (wPx > 0 && hPx > 0 && state.density > 0f) {
                    state.widthDp = wPx / state.density;
                    state.heightDp = hPx / state.density;
                    applyGeometryClamp(state);
                }
            };
            button.addOnLayoutChangeListener(state.layoutListener);
        }

        applyRow(state, nodeId, scene, table, host, d);
        return view;
    }

    @Override
    public void sync(
            View view,
            int nodeId,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean full) {
        final NodeState state = states.get(nodeId);
        if (state == null || state.view != view) return;
        applyRow(state, nodeId, scene, table, host, sanitizeDensity(density));
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState state = states.remove(nodeId);
        if (state != null) {
            state.detach();
        } else if (view != null) {
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }

    @Override
    public void clear() {
        for (NodeState state : states.values()) {
            state.detach();
        }
        states.clear();
    }

    private void openDialog(NodeState st, int nodeId) {
        if (st.button == null || !st.button.isAttachedToWindow()) return;
        final Activity activity = findActivity(st.context);
        if (activity == null || activity.isFinishing() || activity.isDestroyed()) return;
        st.dismissDialog();
        final int initial = DatePickerModel.initialLocalDialogDate(st.value, st.min, st.max);
        final int[] ymd = DatePickerModel.unpackDate(initial);
        final int initY = ymd != null ? ymd[0] : 2026;
        final int initM = ymd != null ? (ymd[1] - 1) : 0;
        final int initD = ymd != null ? ymd[2] : 1;

        final DatePickerDialog dialog = new DatePickerDialog(
                activity,
                (pickerView, year, monthOfYear, dayOfMonth) -> {
                    if (st.effectiveDisabled
                            || st.host == null
                            || (st.button != null && isSubtreeDisabled(st.button))) {
                        return;
                    }
                    final int raw = DatePickerModel.packDate(year, monthOfYear + 1, dayOfMonth);
                    final int clamped = DatePickerModel.clampDate(raw, st.min, st.max);
                    if (clamped != DatePickerModel.DATE_NONE) {
                        dispatchDateChange(st, nodeId, clamped);
                    }
                },
                initY,
                initM,
                initD);

        applyDialogBounds(dialog, st.min, st.max);
        dialog.setOnDismissListener(d -> {
            if (st.activeDialog == dialog) {
                st.activeDialog = null;
            }
        });
        st.activeDialog = dialog;
        dialog.show();
    }

    private static Activity findActivity(Context context) {
        Context c = context;
        while (c instanceof ContextWrapper) {
            if (c instanceof Activity) return (Activity) c;
            c = ((ContextWrapper) c).getBaseContext();
        }
        return null;
    }

    private static void applyDialogBounds(DatePickerDialog dialog, int min, int max) {
        final int[] bounds = DatePickerModel.normalizeBounds(min, max);
        final android.widget.DatePicker dp = dialog.getDatePicker();
        if (dp == null) return;
        final int lo = bounds[0];
        final int hi = bounds[1];
        final int effectiveMin = lo != DatePickerModel.DATE_NONE
                ? lo
                : (hi != DatePickerModel.DATE_NONE && hi < 19000101 ? 10101 : 19000101);
        final int effectiveMax = hi != DatePickerModel.DATE_NONE
                ? hi
                : (lo != DatePickerModel.DATE_NONE && lo > 21001231 ? 99991231 : 21001231);
        final long targetMin = DatePickerModel.toLocalStartOfDayMillis(effectiveMin);
        final long targetMax = DatePickerModel.toLocalEndOfDayMillis(effectiveMax);
        if (targetMin == Long.MIN_VALUE || targetMax == Long.MIN_VALUE) return;
        // Expand before shrink so shifting [min, max] forward (newMin > oldMax) or clearing bounds
        // while the dialog is open never gets clamped/rejected by DatePicker's internal bounds check.
        if (targetMax > dp.getMaxDate()) {
            dp.setMaxDate(targetMax);
            dp.setMinDate(targetMin);
        } else {
            dp.setMinDate(targetMin);
            dp.setMaxDate(targetMax);
        }
    }

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density) {
        st.host = host;
        st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final DatePickerModel model = DatePickerModel.decode(scene, table, nodeIndex);
        if (model == null) return;

        tables.bind(scene);
        st.widthDp = Math.max(0f, SceneSemantics.finite(scene.width(nodeIndex), 0f));
        st.heightDp = Math.max(0f, SceneSemantics.finite(scene.height(nodeIndex), 0f));

        final boolean coreDisabled = SceneSemantics.disabled(scene, tables, nodeIndex);
        final boolean effectiveDisabled = model.disabled() || coreDisabled;
        final boolean isRtl = scene.facts().layoutDirectionAt(nodeIndex) == NvRuntimeAbi.LAYOUT_DIR_RTL;

        st.value = model.value();
        st.min = model.min();
        st.max = model.max();
        st.effectiveDisabled = effectiveDisabled;

        if (effectiveDisabled) {
            st.dismissDialog();
        } else if (st.activeDialog != null && st.activeDialog.isShowing()) {
            applyDialogBounds(st.activeDialog, st.min, st.max);
        }

        int visBg = 0;
        int visBorderColor = 0;
        float visBorderWidth = 0f;
        float visRadius = 0f;
        boolean hasExplicitOpacity = false;
        float visOpacity = 1f;
        boolean explicitZeroRadius = false;
        if (tables.visual != null) {
            final int vr = scene.rowOf(tables.visual, nodeIndex);
            if (vr >= 0) {
                visBg = tables.visual.color(vr, NvTables.Visual.BACKGROUND);
                visBorderColor = tables.visual.color(vr, NvTables.Visual.BORDER_COLOR);
                visBorderWidth = Math.max(
                        0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_WIDTH), 0f));
                visRadius = Math.max(
                        0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_RADIUS), 0f));
                final float rawOp = Math.max(
                        0f,
                        Math.min(
                                1f,
                                SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f)));
                if (rawOp < 1f) {
                    hasExplicitOpacity = true;
                    visOpacity = rawOp;
                }
                explicitZeroRadius = DatePickerModel.isExplicitZeroRadius(
                        tables.visual,
                        vr,
                        Rgba.a(visBg) > 0,
                        visBorderWidth > 0f,
                        hasExplicitOpacity);
            }
        }

        final View view = st.view;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);
        if (view.isClickable() != enabled) view.setClickable(enabled);
        applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || st.button == null) {
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : DatePickerModel.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final Button btn = st.button;
        final int targetDir = isRtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
        if (st.lastLayoutDirection != targetDir) {
            btn.setLayoutDirection(targetDir);
            st.lastLayoutDirection = targetDir;
        }

        final String iso = DatePickerModel.formatIsoDate(model.value());
        final boolean isPlaceholder = iso == null;
        final String displayText = isPlaceholder ? model.placeholder() : iso;
        if (!displayText.contentEquals(btn.getText())) {
            btn.setText(displayText);
        }

        final boolean dark = resolveDarkScheme(scene, nodeIndex, btn.getContext());
        final int resolvedTextArgb = resolveTextArgb(scene, nodeIndex, Rgba.a(visBg) > 0, dark);
        final int textArgb = isPlaceholder
                ? Rgba.toArgb(DatePickerModel.defaultPlaceholderRgba(dark))
                : resolvedTextArgb;
        if (!st.textStyled || st.lastTextArgb != textArgb) {
            btn.setTextColor(textArgb);
            st.lastTextArgb = textArgb;
        }
        final float fontSizeSp = resolveFontSizeSp(scene, nodeIndex);
        final int fontBits = Float.floatToRawIntBits(fontSizeSp);
        if (!st.textStyled || st.lastFontSizeBits != fontBits) {
            btn.setTextSize(TypedValue.COMPLEX_UNIT_SP, fontSizeSp);
            st.lastFontSizeBits = fontBits;
        }
        st.textStyled = true;

        final int padXPx = Math.max(0, Math.round(DatePickerModel.defaultPaddingXDp() * density));
        if (st.lastPadXPx != padXPx) {
            btn.setPaddingRelative(padXPx, 0, padXPx, 0);
            btn.setCompoundDrawablePadding(Math.max(1, Math.round(6f * density)));
            st.lastPadXPx = padXPx;
        }

        final int iconArgb = model.hasTint()
                ? Rgba.toArgb(model.tintRgba())
                : resolvedTextArgb;
        final int iconDensityBits = Float.floatToRawIntBits(density);
        if (!st.iconStyled
                || st.lastIconArgb != iconArgb
                || st.lastIconDensityBits != iconDensityBits) {
            st.calendarDrawable.configure(iconArgb, density);
            btn.setCompoundDrawablesRelativeWithIntrinsicBounds(null, null, st.calendarDrawable, null);
            st.lastIconArgb = iconArgb;
            st.lastIconDensityBits = iconDensityBits;
            st.iconStyled = true;
        }

        applyFallbackContentDescription(st, btn, scene, nodeIndex, model.label());

        final float alpha = hasExplicitOpacity
                ? visOpacity
                : (enabled ? 1f : DatePickerModel.DISABLED_OPACITY);
        if (btn.getAlpha() != alpha) {
            btn.setAlpha(alpha);
        }

        final int fillArgb = Rgba.a(visBg) > 0
                ? Rgba.toArgb(visBg)
                : Rgba.toArgb(DatePickerModel.defaultBgRgba(dark));
        final boolean hasExplicitBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        final int borderArgb = hasExplicitBorder
                ? Rgba.toArgb(visBorderColor)
                : Rgba.toArgb(DatePickerModel.borderRgba(model.hasTint(), model.tintRgba(), dark));
        final float strokeDp = hasExplicitBorder ? visBorderWidth : 1f;
        final int strokePx = Math.max(1, Math.round(strokeDp * density));
        final float radiusDp = visRadius > 0f
                ? visRadius
                : (explicitZeroRadius ? 0f : DatePickerModel.defaultCornerRadiusDp());

        st.resolvedRadiusDp = radiusDp;
        final GradientDrawable bg = st.background;
        if (!st.bgStyled
                || st.lastFillArgb != fillArgb
                || st.lastBorderArgb != borderArgb
                || st.lastStrokePx != strokePx) {
            bg.setColor(fillArgb);
            bg.setStroke(strokePx, borderArgb);
            st.lastFillArgb = fillArgb;
            st.lastBorderArgb = borderArgb;
            st.lastStrokePx = strokePx;
            st.bgStyled = true;
        }
        if (btn.getBackground() != bg) {
            btn.setBackground(bg);
        }
        applyGeometryClamp(st);
    }

    private boolean resolveDarkScheme(SceneReader scene, int nodeIndex, Context ctx) {
        final int cs = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex);
        if (cs == NvTables.Values.ColorSchemeHint.DARK) return true;
        if (cs == NvTables.Values.ColorSchemeHint.LIGHT) return false;
        return ctx != null && ctx.getResources() != null && ctx.getResources().getConfiguration() != null
                && (ctx.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    private int resolveTextArgb(SceneReader scene, int nodeIndex, boolean hasExplicitBg, boolean dark) {
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0 && tables.typography.isExplicit(tr, NvTables.Typography.COLOR)) {
                final int c = tables.typography.color(tr, NvTables.Typography.COLOR);
                if (Rgba.a(c) > 0) return Rgba.toArgb(c);
            }
            if (hasExplicitBg) {
                final int inherited = SceneSemantics.resolveInheritedColor(scene, tables.typography, nodeIndex);
                if (inherited != SceneSemantics.DEFAULT_COLOR && Rgba.a(inherited) > 0) return Rgba.toArgb(inherited);
            }
        }
        return Rgba.toArgb(DatePickerModel.defaultTextRgba(dark));
    }

    private float resolveFontSizeSp(SceneReader scene, int nodeIndex) {
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0 && tables.typography.isExplicit(tr, NvTables.Typography.FONT_SIZE)) {
                final float sz = SceneSemantics.finite(
                        tables.typography.f32(tr, NvTables.Typography.FONT_SIZE), 14f);
                if (sz > 0f) return sz;
            }
        }
        return 14f;
    }

    private void applyFallbackContentDescription(
            NodeState st, View view, SceneReader scene, int nodeIndex, String label) {
        final boolean hasA11yLabel = tables.accessibility != null
                && scene.rowOf(tables.accessibility, nodeIndex) >= 0
                && !scene.text(
                                tables.accessibility,
                                scene.rowOf(tables.accessibility, nodeIndex),
                                NvTables.Accessibility.LABEL)
                        .isEmpty();
        if (hasA11yLabel) {
            st.appliedFallbackLabel = false;
        } else if (!label.isEmpty()) {
            final CharSequence curDesc = view.getContentDescription();
            if (curDesc == null || st.appliedFallbackLabel) {
                if (curDesc == null || !label.contentEquals(curDesc)) {
                    view.setContentDescription(label);
                }
                st.appliedFallbackLabel = true;
            }
        } else if (st.appliedFallbackLabel) {
            view.setContentDescription(null);
            st.appliedFallbackLabel = false;
        }
    }

    private static void dispatchDateChange(NodeState state, int nodeId, int packed) {
        if (state.host == null) return;
        final int encoded = DatePickerModel.encodeDatePayload(packed);
        state.host.send(r -> r.tableEvent(NvDatePickerTables.DatePicker.KEY,
                NvDatePickerTables.DatePicker.Event.CHANGE, nodeId, nowUs(), 0, encoded, 0, 0, 0, 0, 0, null));
    }

    private static void applyGeometryClamp(NodeState st) {
        if (st.button == null || !st.bgStyled) return;
        final float maxRadiusDp = (st.widthDp > 0f && st.heightDp > 0f)
                ? Math.min(st.widthDp, st.heightDp) * 0.5f : st.resolvedRadiusDp;
        final float radiusPx = Math.min(st.resolvedRadiusDp, maxRadiusDp) * st.density;
        final int radiusBits = Float.floatToRawIntBits(radiusPx);
        if (st.lastRadiusBits != radiusBits) { st.background.setCornerRadius(radiusPx); st.lastRadiusBits = radiusBits; }
    }

    private static void applyFocusable(View view, boolean focusable) {
        if (Build.VERSION.SDK_INT >= 26) {
            final int mode = focusable ? View.FOCUSABLE : View.NOT_FOCUSABLE;
            if (view.getFocusable() != mode) view.setFocusable(mode);
        } else if (view.isFocusable() != focusable) {
            view.setFocusable(focusable);
        }
        if (view.isFocusableInTouchMode()) view.setFocusableInTouchMode(false);
    }

    private static boolean isSubtreeDisabled(View view) {
        for (View v = view; v != null; ) {
            if (!v.isEnabled()) return true;
            final ViewParent p = v.getParent();
            v = p instanceof View ? (View) p : null;
        }
        return false;
    }

    private static float sanitizeDensity(float density) { return Float.isFinite(density) && density > 0f ? density : 1f; }
    private static long nowUs() { return System.nanoTime() / 1000L; }

    private static final class NodeState {
        final Context context;
        final View view;
        final Button button;
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        final CalendarGlyphDrawable calendarDrawable = new CalendarGlyphDrawable();
        View.OnLayoutChangeListener layoutListener;
        View.OnAttachStateChangeListener attachListener;
        DatePickerDialog activeDialog;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedRadiusDp;
        int value = DatePickerModel.DATE_NONE;
        int min = DatePickerModel.DATE_NONE;
        int max = DatePickerModel.DATE_NONE;
        boolean effectiveDisabled;
        boolean appliedFallbackLabel;
        boolean textStyled;
        int lastTextArgb;
        int lastFontSizeBits = -1;
        int lastPadXPx = -1;
        boolean bgStyled;
        int lastFillArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits = -1;
        int lastLayoutDirection = -1;
        boolean iconStyled;
        int lastIconArgb;
        int lastIconDensityBits = -1;

        NodeState(
                Context context,
                View view,
                Button button,
                int subtag,
                FrameHost host,
                float density) {
            this.context = context;
            this.view = view;
            this.button = button;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void dismissDialog() {
            final DatePickerDialog d = activeDialog;
            activeDialog = null;
            if (d != null && d.isShowing()) {
                try {
                    d.dismiss();
                } catch (IllegalArgumentException ignored) {
                    // Window may already be detached during Activity teardown.
                }
            }
        }

        void detach() {
            dismissDialog();
            if (button != null) {
                if (layoutListener != null) {
                    button.removeOnLayoutChangeListener(layoutListener);
                    layoutListener = null;
                }
                if (attachListener != null) {
                    button.removeOnAttachStateChangeListener(attachListener);
                    attachListener = null;
                }
            }
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }
}
