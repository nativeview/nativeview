package io.github.nativeview.modules.color_picker;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.res.Configuration;
import android.graphics.Typeface;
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
import io.github.nativeview.modules.color_picker.generated.NvColorPickerTables;

import java.util.HashMap;
import java.util.Map;

/**
 * Zero-AndroidX pluggable Android Views {@link NvAndroidNativeViewComponent} for
 * {@code nv.color_picker}: mounts a rounded swatch {@link Button} (subtag {@code 0}) with an
 * alpha checkerboard underlay when {@code alpha < 255}, {@link SceneSemantics#effectiveColorScheme}
 * light/dark defaults, {@code setFocusableInTouchMode(false)}, and a zero-AndroidX native
 * {@link AlertDialog} via {@link ColorPickerDialogBuilder}; or a child-hosting {@link FrameLayout}
 * (subtag {@code 1}) when visual children exist.
 */
public final class NvColorPickerAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_BUTTON = 0;
    static final int SUBTAG_CONTAINER = 1;

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private int reconcileDepth;

    @Override public Key64 tableKey() { return NvColorPickerTables.ColorPicker.KEY; }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return ColorPickerModel.hasVisualChildren(scene, nodeIndex, layout)
                ? SUBTAG_CONTAINER : SUBTAG_BUTTON;
    }

    @Override public ViewGroup childContainer(View view) { return view instanceof FrameLayout ? (FrameLayout) view : null; }
    @Override public boolean watchesChildren() { return true; }
    @Override public boolean watchesTypography() { return true; }
    @Override public boolean ownsVisualStyle() { return true; }
    @Override public boolean ownsVisualStyle(int subtag) { return subtag == SUBTAG_BUTTON; }
    @Override public boolean ownsClickListener(int subtag) { return subtag == SUBTAG_BUTTON; }
    @Override public boolean ownsNativePointer(View view, int subtag) { return subtag == SUBTAG_BUTTON && view != null && view.isEnabled(); }
    @Override public boolean hasLeafMeasurer() { return true; }

    @Override
    public boolean measureLeaf(
            Context ctx, float d, float fs, NativeRuntime.TextMeasurer tm,
            LeafMeasure.Input in, float[] outWh) {
        return ColorPickerModel.measureLeaf(in, outWh);
    }

    @Override public void onReconcileStart() { reconcileDepth++; }
    @Override public void onReconcileEnd() { if (reconcileDepth > 0) reconcileDepth--; }

    @Override
    public View mount(
            Context context, int nodeId, int subtag, SceneReader scene,
            TableReader table, FrameHost host, float density) {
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
            button.setMaxLines(1);
            button.setEllipsize(TextUtils.TruncateAt.END);
            button.setTypeface(Typeface.MONOSPACE);
            button.setMinWidth(0);
            button.setMinimumWidth(0);
            button.setMinHeight(0);
            button.setMinimumHeight(0);
            button.setFocusableInTouchMode(false);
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
                @Override public void onViewAttachedToWindow(View v) {}
                @Override public void onViewDetachedFromWindow(View v) { state.dismissDialog(); }
            };
            button.addOnAttachStateChangeListener(state.attachListener);
        }

        applyRow(state, nodeId, scene, table, host, d);
        return view;
    }

    @Override
    public void sync(
            View view, int nodeId, SceneReader scene, TableReader table,
            FrameHost host, float density, boolean full) {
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
        for (NodeState state : states.values()) state.detach();
        states.clear();
    }

    private void openDialog(NodeState st, int nodeId) {
        if (st.button == null || !st.button.isAttachedToWindow()) return;
        final Activity activity = findActivity(st.context);
        if (activity == null || activity.isFinishing() || activity.isDestroyed()) return;
        st.dismissDialog();
        st.activeDialog = ColorPickerDialogBuilder.show(
                activity,
                st.label,
                st.valueRgba,
                st.supportsAlpha,
                st.dark,
                st.rtl,
                st.density,
                new ColorPickerDialogBuilder.Listener() {
                    @Override
                    public void onChange(int rgba) {
                        if (st.effectiveDisabled || st.host == null
                                || (st.button != null && isSubtreeDisabled(st.button))) return;
                        dispatchColorEvent(st, nodeId, NvColorPickerTables.ColorPicker.Event.CHANGE, rgba);
                    }

                    @Override
                    public void onCommit(int rgba) {
                        if (st.effectiveDisabled || st.host == null
                                || (st.button != null && isSubtreeDisabled(st.button))) return;
                        dispatchColorEvent(st, nodeId, NvColorPickerTables.ColorPicker.Event.COMMIT, rgba);
                    }

                    @Override
                    public void onDismiss(AlertDialog dialog) {
                        if (st.activeDialog == dialog) st.activeDialog = null;
                    }
                });
    }

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density) {
        st.host = host;
        st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final ColorPickerModel model = ColorPickerModel.decode(scene, table, nodeIndex);
        if (model == null) return;

        tables.bind(scene);
        final boolean coreDisabled = SceneSemantics.disabled(scene, tables, nodeIndex);
        final boolean effectiveDisabled = model.disabled() || coreDisabled;
        final boolean isRtl = scene.facts().layoutDirectionAt(nodeIndex) == NvRuntimeAbi.LAYOUT_DIR_RTL;

        st.valueRgba = model.effectiveValueRgba();
        st.supportsAlpha = model.supportsAlpha();
        st.label = model.label();
        st.effectiveDisabled = effectiveDisabled;
        if (effectiveDisabled) st.dismissDialog();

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
                visBorderWidth = Math.max(0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_WIDTH), 0f));
                visRadius = Math.max(0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_RADIUS), 0f));
                final float rawOp = Math.max(0f, Math.min(1f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f)));
                if (rawOp < 1f) {
                    hasExplicitOpacity = true;
                    visOpacity = rawOp;
                }
                explicitZeroRadius = ColorPickerModel.isExplicitZeroRadius(
                        tables.visual, vr, Rgba.a(visBg) > 0, visBorderWidth > 0f, hasExplicitOpacity);
            }
        }

        final View view = st.view;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);
        applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || st.button == null) {
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : ColorPickerModel.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final Button btn = st.button;
        if (btn.isClickable() != enabled) btn.setClickable(enabled);
        final int targetDir = isRtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
        if (st.lastLayoutDirection != targetDir) {
            btn.setLayoutDirection(targetDir);
            st.lastLayoutDirection = targetDir;
        }

        final boolean dark = resolveDarkScheme(scene, nodeIndex, btn.getContext());
        st.dark = dark;
        st.rtl = isRtl;
        final float widthDp = Math.max(0f, SceneSemantics.finite(scene.width(nodeIndex), 0f));
        final float heightDp = Math.max(0f, SceneSemantics.finite(scene.height(nodeIndex), 0f));
        final boolean showHex = widthDp >= ColorPickerModel.HEX_LABEL_MIN_WIDTH_DP;

        final int surfaceArgb = Rgba.a(visBg) > 0
                ? Rgba.toArgb(visBg)
                : Rgba.toArgb(ColorPickerModel.surfaceRgba(dark));
        final boolean hasExplicitBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        final int borderArgb = hasExplicitBorder
                ? Rgba.toArgb(visBorderColor)
                : Rgba.toArgb(ColorPickerModel.borderRgba(model.hasTint(), model.tintRgba(), dark));
        final float strokeDp = hasExplicitBorder ? visBorderWidth : ColorPickerModel.borderWidthDp();
        final float radiusDp = visRadius > 0f
                ? visRadius
                : (explicitZeroRadius ? 0f : ColorPickerModel.cornerRadiusDp());

        st.swatchDrawable.configure(
                surfaceArgb,
                borderArgb,
                st.valueRgba,
                Rgba.toArgb(ColorPickerModel.checkerLightRgba(dark)),
                Rgba.toArgb(ColorPickerModel.checkerDarkRgba(dark)),
                strokeDp * density,
                radiusDp * density,
                ColorPickerModel.checkerSizeDp() * density,
                3f * density,
                true,
                showHex,
                isRtl,
                density);
        if (btn.getBackground() != st.swatchDrawable) btn.setBackground(st.swatchDrawable);

        final String hex = ColorPickerModel.formatPickerHex(st.valueRgba, st.supportsAlpha);
        if (showHex) {
            final float insetDp = Math.min(3f + strokeDp, Math.min(widthDp, heightDp > 0f ? heightDp : ColorPickerModel.defaultHeightDp()) * 0.25f);
            final float innerH = Math.max(0f, (heightDp > 0f ? heightDp : ColorPickerModel.defaultHeightDp()) - insetDp * 2f);
            final float swDp = Math.max(Math.min(innerH, 16f), Math.min(innerH, 32f));
            final int startPadPx = Math.round((insetDp + swDp + 8f) * density);
            final int endPadPx = Math.round((insetDp + 4f) * density);
            btn.setPaddingRelative(startPadPx, 0, endPadPx, 0);
            btn.setTextColor(Rgba.toArgb(resolveTextRgba(scene, nodeIndex, dark)));
            btn.setTextSize(TypedValue.COMPLEX_UNIT_SP, resolveFontSizeSp(scene, nodeIndex));
            if (!hex.contentEquals(btn.getText())) btn.setText(hex);
        } else {
            btn.setPaddingRelative(0, 0, 0, 0);
            if (btn.getText().length() != 0) btn.setText("");
        }
        final String fallbackDesc = model.label().isEmpty() ? hex : (model.label() + " " + hex);
        applyFallbackContentDescription(st, btn, scene, nodeIndex, fallbackDesc);

        final float alpha = hasExplicitOpacity ? visOpacity : (enabled ? 1f : ColorPickerModel.DISABLED_OPACITY);
        if (btn.getAlpha() != alpha) btn.setAlpha(alpha);
    }

    private int resolveTextRgba(SceneReader scene, int nodeIndex, boolean dark) {
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0 && tables.typography.isExplicit(tr, NvTables.Typography.COLOR)) {
                final int c = tables.typography.color(tr, NvTables.Typography.COLOR);
                if (Rgba.a(c) > 0) return c;
            }
        }
        return ColorPickerModel.textRgba(dark);
    }

    private float resolveFontSizeSp(SceneReader scene, int nodeIndex) {
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0 && tables.typography.isExplicit(tr, NvTables.Typography.FONT_SIZE)) {
                final float sz = SceneSemantics.finite(tables.typography.f32(tr, NvTables.Typography.FONT_SIZE), 12f);
                if (sz > 0f) return sz;
            }
        }
        return 12f;
    }

    private boolean resolveDarkScheme(SceneReader scene, int nodeIndex, Context ctx) {
        final int cs = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex);
        if (cs == NvTables.Values.ColorSchemeHint.DARK) return true;
        if (cs == NvTables.Values.ColorSchemeHint.LIGHT) return false;
        return ctx != null && ctx.getResources() != null && ctx.getResources().getConfiguration() != null
                && (ctx.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                        == Configuration.UI_MODE_NIGHT_YES;
    }

    private void applyFallbackContentDescription(
            NodeState st, View view, SceneReader scene, int nodeIndex, String label) {
        final boolean hasA11yLabel = tables.accessibility != null
                && scene.rowOf(tables.accessibility, nodeIndex) >= 0
                && !scene.text(tables.accessibility, scene.rowOf(tables.accessibility, nodeIndex),
                        NvTables.Accessibility.LABEL).isEmpty();
        if (hasA11yLabel) {
            st.appliedFallbackLabel = false;
        } else if (!label.isEmpty()) {
            final CharSequence curDesc = view.getContentDescription();
            if (curDesc == null || st.appliedFallbackLabel) {
                if (curDesc == null || !label.contentEquals(curDesc)) view.setContentDescription(label);
                st.appliedFallbackLabel = true;
            }
        } else if (st.appliedFallbackLabel) {
            view.setContentDescription(null);
            st.appliedFallbackLabel = false;
        }
    }

    private static void dispatchColorEvent(NodeState state, int nodeId, int eventId, int rgba) {
        if (state.host == null) return;
        final int encoded = ColorPickerModel.encodeColorPayload(rgba, state.supportsAlpha);
        state.host.send(r -> r.tableEvent(
                NvColorPickerTables.ColorPicker.KEY, eventId, nodeId, nowUs(), 0,
                encoded, 0, 0, 0, 0, 0, null));
    }

    private static Activity findActivity(Context context) {
        Context c = context;
        while (c instanceof ContextWrapper) {
            if (c instanceof Activity) return (Activity) c;
            c = ((ContextWrapper) c).getBaseContext();
        }
        return null;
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
        final ColorSwatchDrawable swatchDrawable = new ColorSwatchDrawable();
        View.OnAttachStateChangeListener attachListener;
        AlertDialog activeDialog;
        FrameHost host;
        float density;
        int valueRgba = 0xFF000000;
        boolean supportsAlpha;
        String label = "";
        boolean dark;
        boolean rtl;
        boolean effectiveDisabled;
        boolean appliedFallbackLabel;
        int lastLayoutDirection = -1;

        NodeState(Context context, View view, Button button, int subtag, FrameHost host, float density) {
            this.context = context;
            this.view = view;
            this.button = button;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void dismissDialog() {
            final AlertDialog d = activeDialog;
            activeDialog = null;
            if (d != null && d.isShowing()) {
                try { d.dismiss(); } catch (IllegalArgumentException ignored) {}
            }
        }

        void detach() {
            dismissDialog();
            if (button != null && attachListener != null) {
                button.removeOnAttachStateChangeListener(attachListener);
                attachListener = null;
            }
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }
}
