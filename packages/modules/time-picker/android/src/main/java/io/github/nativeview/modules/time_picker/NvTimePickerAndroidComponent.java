package io.github.nativeview.modules.time_picker;

import android.app.Activity;
import android.app.TimePickerDialog;
import android.content.Context;
import android.graphics.drawable.GradientDrawable;
import android.util.TypedValue;
import android.view.ContextThemeWrapper;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.android.NvControlViews;
import io.github.nativeview.android.NvStatefulViewComponent;
import io.github.nativeview.host.ControlStyle;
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
import io.github.nativeview.modules.time_picker.generated.NvTimePickerTables;


/**
 * Zero-AndroidX pluggable Android Views {@link NvAndroidNativeViewComponent} for
 * {@code nv.time_picker}: mounts a native {@link Button} trigger (subtag {@code 0}) styled with
 * {@link NvTimePickerPolicy} / {@code Visual} chrome + HiDPI {@link ClockGlyphDrawable} that opens
 * a native light/dark themed {@link TimePickerDialog} honoring {@code use_24h}, {@code [min, max]}
 * clamping, and {@code disabled}, dispatching {@code TimePickerEvent.CHANGE}; or a child-hosting
 * {@link FrameLayout} (subtag {@code 1}) when visual children exist.
 */
public final class NvTimePickerAndroidComponent extends NvStatefulViewComponent<NvTimePickerAndroidComponent.NodeState> {
    static final int SUBTAG_BUTTON = 0;
    static final int SUBTAG_CONTAINER = 1;

    @Override
    public Key64 tableKey() {
        return NvTimePickerTables.TimePicker.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        return controlSubtag(scene, nodeIndex, SUBTAG_BUTTON, SUBTAG_CONTAINER);
    }

    @Override
    public ViewGroup childContainer(View view) {
        return view instanceof FrameLayout ? (FrameLayout) view : null;
    }

    @Override public boolean watchesChildren() { return true; }
    @Override public boolean watchesTypography() { return true; }
    @Override public boolean ownsVisualStyle() { return true; }
    @Override public boolean ownsVisualStyle(int subtag) { return subtag == SUBTAG_BUTTON; }
    @Override public boolean ownsClickListener(int subtag) { return subtag == SUBTAG_BUTTON; }
    @Override public boolean ownsNativePointer(View view, int subtag) {
        if (subtag != SUBTAG_BUTTON || view == null || !view.isAttachedToWindow()
                || view.getVisibility() != View.VISIBLE || !view.isEnabled()
                || NvControlViews.isSubtreeDisabled(view)) {
            return false;
        }
        final NodeState st = byView.get(view);
        return st != null && !st.detached && !st.effectiveDisabled;
    }
    @Override public boolean hasLeafMeasurer() { return true; }

    @Override
    public boolean measureLeaf(
            Context ctx, float d, float fs, NativeRuntime.TextMeasurer tm,
            LeafMeasure.Input in, float[] outWh) {
        return TimePickerModel.measureLeaf(in, outWh);
    }

    @Override
    public View mount(
            Context context, int nodeId, int subtag,
            SceneReader scene, TableReader table, FrameHost host, float density) {
        return mountDialogTrigger(
                context, nodeId, subtag, subtag == SUBTAG_CONTAINER, false,
                scene, table, host, density, NodeState::new, this::openDialog, NvTimePickerAndroidComponent::applyGeometryClamp);
    }

    private void openDialog(NodeState st, int nodeId) {
        if (st.detached || st.button == null || !st.button.isAttachedToWindow()) return;
        if (st.activeDialog != null && st.activeDialog.isShowing()) return;
        final Activity activity = NvControlViews.findActivity(st.context);
        if (activity == null || activity.isFinishing() || activity.isDestroyed()) return;

        final int initial = TimePickerModel.initialDialogTime(st.value, st.min, st.max);
        final int[] hms = TimePickerModel.unpackTime(initial);
        final int initH = hms != null ? hms[0] : 0;
        final int initM = hms != null ? hms[1] : 0;

        final int themeRes = st.effectiveDark
                ? android.R.style.Theme_DeviceDefault_Dialog_Alert
                : android.R.style.Theme_DeviceDefault_Light_Dialog_Alert;
        final Context themed = new ContextThemeWrapper(activity, themeRes);
        final TimePickerDialog dialog = new TimePickerDialog(
                themed,
                (pickerView, hourOfDay, minute) -> {
                    if (st.detached
                            || st.effectiveDisabled
                            || st.host == null
                            || (st.button != null && NvControlViews.isSubtreeDisabled(st.button))) {
                        return;
                    }
                    final int raw = TimePickerModel.packTime(hourOfDay, minute, 0);
                    final int clamped = TimePickerModel.clampTime(raw, st.min, st.max);
                    if (TimePickerModel.isValidTime(clamped) && clamped != st.value) {
                        dispatchTimeChange(st, nodeId, clamped);
                    }
                },
                initH,
                initM,
                st.use24h);
        dialog.setOnDismissListener(d -> {
            if (st.activeDialog == dialog) st.activeDialog = null;
        });
        st.activeDialog = dialog;
        dialog.show();
    }

    @Override
    protected void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table,
            FrameHost host, float density) {
        st.host = host;
        st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final TimePickerModel model = TimePickerModel.decode(scene, table, nodeIndex);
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
        st.use24h = model.use24h();
        st.effectiveDisabled = effectiveDisabled;
        st.effectiveDark = NvControlViews.isDark(scene, tables, nodeIndex, st.context);

        if (effectiveDisabled) {
            st.dismissDialog();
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
                        Math.min(1f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f)));
                if (rawOp < 1f) {
                    hasExplicitOpacity = true;
                    visOpacity = rawOp;
                }
                explicitZeroRadius = SceneSemantics.isExplicitZeroRadius(
                        tables.visual, vr, Rgba.a(visBg) > 0, visBorderWidth > 0f, hasExplicitOpacity);
            }
        }

        final View view = st.view;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);
        if (view.isClickable() != enabled) view.setClickable(enabled);
        NvControlViews.applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || st.button == null) {
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : TimePickerModel.DISABLED_OPACITY;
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

        final boolean showSecs = TimePickerModel.showsSeconds(model.stepSeconds());
        final String formatted = TimePickerModel.formatDisplayTime(model.value(), model.use24h(), showSecs);
        final boolean isPlaceholder = formatted == null;
        final String displayText = isPlaceholder ? model.placeholder() : formatted;
        if (!displayText.contentEquals(btn.getText())) {
            btn.setText(displayText);
        }

        final boolean dark = st.effectiveDark;
        final int resolvedTextArgb = ControlStyle.resolveForegroundArgb(
                scene, tables.typography, nodeIndex, Rgba.a(visBg) > 0, TimePickerModel.textRgba(dark));
        final int textArgb = isPlaceholder
                ? Rgba.toArgb(TimePickerModel.placeholderRgba(dark))
                : resolvedTextArgb;
        if (!st.textStyled || st.lastTextArgb != textArgb) {
            btn.setTextColor(textArgb);
            st.lastTextArgb = textArgb;
        }
        final float fontSizeSp = SceneSemantics.explicitFontSize(scene, tables.typography, nodeIndex, 14f);
        final int fontBits = Float.floatToRawIntBits(fontSizeSp);
        if (!st.textStyled || st.lastFontSizeBits != fontBits) {
            btn.setTextSize(TypedValue.COMPLEX_UNIT_DIP, fontSizeSp);
            st.lastFontSizeBits = fontBits;
        }
        st.textStyled = true;

        final int padXPx = Math.max(0, Math.round(TimePickerModel.defaultPaddingXDp() * density));
        if (st.lastPadXPx != padXPx) {
            btn.setPaddingRelative(padXPx, 0, padXPx, 0);
            btn.setCompoundDrawablePadding(Math.max(1, Math.round(6f * density)));
            st.lastPadXPx = padXPx;
        }

        final int iconArgb = model.hasTint()
                ? Rgba.toArgb(model.tintRgba())
                : Rgba.toArgb(TimePickerModel.iconRgba(dark));
        final int iconDensityBits = Float.floatToRawIntBits(density);
        if (!st.iconStyled || st.lastIconArgb != iconArgb || st.lastIconDensityBits != iconDensityBits) {
            st.clockDrawable.configure(iconArgb, density);
            btn.setCompoundDrawablesRelativeWithIntrinsicBounds(null, null, st.clockDrawable, null);
            st.lastIconArgb = iconArgb;
            st.lastIconDensityBits = iconDensityBits;
            st.iconStyled = true;
        }

        st.applyFallbackLabel(btn, scene, tables, nodeIndex, model.label());

        final float alpha = hasExplicitOpacity
                ? visOpacity
                : (enabled ? 1f : TimePickerModel.DISABLED_OPACITY);
        if (btn.getAlpha() != alpha) btn.setAlpha(alpha);

        final int fillArgb = Rgba.a(visBg) > 0
                ? Rgba.toArgb(visBg)
                : Rgba.toArgb(TimePickerModel.surfaceRgba(dark));
        final boolean hasExplicitBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        final int borderArgb = hasExplicitBorder
                ? Rgba.toArgb(visBorderColor)
                : Rgba.toArgb(TimePickerModel.borderRgba(model.hasTint(), model.tintRgba(), dark));
        final float strokeDp = hasExplicitBorder ? visBorderWidth : TimePickerModel.defaultBorderWidthDp();
        final int strokePx = Math.max(1, Math.round(strokeDp * density));
        final float radiusDp = visRadius > 0f
                ? visRadius
                : (explicitZeroRadius ? 0f : TimePickerModel.defaultCornerRadiusDp());

        st.resolvedRadiusDp = radiusDp;
        final GradientDrawable bg = st.background;
        if (!st.bgStyled || st.lastFillArgb != fillArgb || st.lastBorderArgb != borderArgb || st.lastStrokePx != strokePx) {
            bg.setColor(fillArgb);
            bg.setStroke(strokePx, borderArgb);
            st.lastFillArgb = fillArgb;
            st.lastBorderArgb = borderArgb;
            st.lastStrokePx = strokePx;
            st.bgStyled = true;
        }
        if (btn.getBackground() != bg) btn.setBackground(bg);
        applyGeometryClamp(st);
    }

    private static void dispatchTimeChange(NodeState state, int nodeId, int secs) {
        if (state.host == null) return;
        final int encoded = TimePickerModel.encodeTimePayload(secs);
        state.host.send(r -> r.tableEvent(
                NvTimePickerTables.TimePicker.KEY,
                NvTimePickerTables.TimePicker.Event.CHANGE,
                nodeId, NvControlViews.nowUs(), 0, encoded, 0, 0, 0, 0, 0, null));
    }

    private static void applyGeometryClamp(NodeState st) {
        if (st.button == null || !st.bgStyled) return;
        st.applyClampedRadius(st.background);
    }

    static final class NodeState extends NvStatefulViewComponent.NodeState {
        final Button button;
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        final ClockGlyphDrawable clockDrawable = new ClockGlyphDrawable();
        int value = TimePickerModel.TIME_NONE;
        int min = TimePickerModel.TIME_NONE;
        int max = TimePickerModel.TIME_NONE;
        boolean use24h;
        boolean detached;
        boolean effectiveDark;
        boolean textStyled;
        int lastTextArgb;
        int lastFontSizeBits = -1;
        int lastPadXPx = -1;
        boolean bgStyled;
        int lastFillArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastLayoutDirection = -1;
        boolean iconStyled;
        int lastIconArgb;
        int lastIconDensityBits = -1;

        NodeState(View view, Button button, int subtag, FrameHost host, float density) {
            super(view, host, density);
            this.button = button;
            this.subtag = subtag;
        }

        @Override
        public void detach() {
            detached = true;
            host = null;
            detachControl(button);
        }
    }
}
