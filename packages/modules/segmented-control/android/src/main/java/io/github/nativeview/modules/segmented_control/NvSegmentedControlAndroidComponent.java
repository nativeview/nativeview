package io.github.nativeview.modules.segmented_control;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.RadioButton;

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
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Zero-AndroidX pluggable Android Views {@link NvAndroidNativeViewComponent} for
 * {@code nv.segmented_control}: mounts a horizontal {@link LinearLayout} of segment
 * {@link Button} items (subtag {@code 0}) styled with {@link NvSegmentedControlPolicy}
 * rounded track/pill {@link GradientDrawable}s, per-segment disabled state, {@code tint},
 * {@link SceneSemantics#effectiveColorScheme} light/dark defaults, RTL support,
 * {@code setFocusableInTouchMode(false)}, and {@link AccessibilityNodeInfo} radio/checked
 * metadata; or a child-hosting {@link FrameLayout} (subtag {@code 1}) when visual children exist.
 */
public final class NvSegmentedControlAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_CONTROL = 0;
    static final int SUBTAG_CONTAINER = 1;

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private int reconcileDepth;

    @Override public Key64 tableKey() { return NvSegmentedControlTables.SegmentedControl.KEY; }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return SegmentedControlModel.hasVisualChildren(scene, nodeIndex, layout)
                ? SUBTAG_CONTAINER : SUBTAG_CONTROL;
    }

    @Override public ViewGroup childContainer(View view) { return view instanceof FrameLayout ? (FrameLayout) view : null; }
    @Override public boolean watchesChildren() { return true; }
    @Override public boolean watchesTypography() { return true; }
    @Override public boolean ownsVisualStyle() { return true; }
    @Override public boolean ownsVisualStyle(int subtag) { return subtag == SUBTAG_CONTROL; }
    @Override public boolean ownsClickListener(int subtag) { return subtag == SUBTAG_CONTROL; }
    @Override public boolean ownsNativePointer(View view, int subtag) { return subtag == SUBTAG_CONTROL && view != null && view.isEnabled(); }
    @Override public boolean hasLeafMeasurer() { return true; }

    @Override
    public boolean measureLeaf(
            Context context, float density, float fontScale,
            NativeRuntime.TextMeasurer textMeasurer, LeafMeasure.Input in, float[] outWh) {
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        final NodeState st = states.get(in.nodeId);
        if (st == null) return SegmentedControlModel.measureLeafDefault(in, outWh);
        if (st.options.isEmpty()) return SegmentedControlModel.measureLeaf(in, 1, 0f, outWh);
        final int count = Math.min(st.options.size(), SegmentedControlModel.MAX_SEGMENTS);
        float widestLabelDp = 0f;
        if (textMeasurer != null) {
            final float fontSize = Float.isFinite(in.fontSize) && in.fontSize > 0f ? in.fontSize : 13f;
            final int fontWeight = in.fontWeight > 0 ? in.fontWeight : 500;
            final float[] meas = new float[2];
            for (int i = 0; i < count; i++) {
                final String lbl = st.options.get(i).label();
                if (!lbl.isEmpty()) {
                    textMeasurer.measure(lbl, fontSize, fontWeight, Float.POSITIVE_INFINITY, meas);
                    if (Float.isFinite(meas[0]) && meas[0] > widestLabelDp) widestLabelDp = meas[0];
                }
            }
        }
        return SegmentedControlModel.measureLeaf(in, count, widestLabelDp, outWh);
    }

    @Override public void onReconcileStart() { reconcileDepth++; }
    @Override public void onReconcileEnd() { if (reconcileDepth > 0) reconcileDepth--; }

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
        final LinearLayout row;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            row = null;
        } else {
            row = new LinearLayout(context);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setClipToPadding(false);
            row.setFocusableInTouchMode(false);
            view = row;
        }

        final NodeState state = new NodeState(context, view, row, subtag, host, d);
        states.put(nodeId, state);

        if (row != null) {
            row.setAccessibilityDelegate(new View.AccessibilityDelegate() {
                @SuppressWarnings("deprecation")
                @Override
                public void onInitializeAccessibilityNodeInfo(View hostView, AccessibilityNodeInfo info) {
                    super.onInitializeAccessibilityNodeInfo(hostView, info);
                    final int n = Math.min(state.options.size(), SegmentedControlModel.MAX_SEGMENTS);
                    info.setCollectionInfo(AccessibilityNodeInfo.CollectionInfo.obtain(
                            1, n, false, AccessibilityNodeInfo.CollectionInfo.SELECTION_MODE_SINGLE));
                }
            });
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
            row.addOnLayoutChangeListener(state.layoutListener);
        }

        view.setOnFocusChangeListener((v, hasFocus) -> onChildOrRowFocusChanged(state, nodeId, hasFocus));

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
    public void onDirtyResource(
            int resourceId, SceneReader scene, TableReader table, FrameHost host, float density) {
        if (resourceId == 0) return;
        final float d = sanitizeDensity(density);
        for (Map.Entry<Integer, NodeState> entry : states.entrySet()) {
            final NodeState state = entry.getValue();
            if (state.lastOptionsResId == resourceId) {
                state.optionsLoaded = false;
                applyRow(state, entry.getKey(), scene, table, host, d);
            }
        }
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState state = states.remove(nodeId);
        if (state != null) {
            state.detach();
        } else if (view != null) {
            view.setOnFocusChangeListener(null);
        }
    }

    @Override
    public void clear() {
        for (NodeState state : states.values()) state.detach();
        states.clear();
    }

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density) {
        st.host = host;
        st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final SegmentedControlModel model = SegmentedControlModel.decode(scene, table, nodeIndex);
        if (model == null) return;

        tables.bind(scene);
        st.widthDp = Math.max(0f, SceneSemantics.finite(scene.width(nodeIndex), 0f));
        st.heightDp = Math.max(0f, SceneSemantics.finite(scene.height(nodeIndex), 0f));

        final boolean coreDisabled = SceneSemantics.disabled(scene, tables, nodeIndex);
        final boolean effectiveDisabled = model.disabled() || coreDisabled;
        final boolean isRtl = scene.facts().layoutDirectionAt(nodeIndex) == NvRuntimeAbi.LAYOUT_DIR_RTL;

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
                explicitZeroRadius = SegmentedControlModel.isExplicitZeroRadius(
                        tables.visual, vr, Rgba.a(visBg) > 0, visBorderWidth > 0f, hasExplicitOpacity);
            }
        }

        final View view = st.view;
        st.effectiveDisabled = effectiveDisabled;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);

        if (st.subtag == SUBTAG_CONTAINER || st.row == null) {
            applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : SegmentedControlModel.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final LinearLayout row = st.row;
        final int targetDir = isRtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
        if (st.lastLayoutDirection != targetDir) {
            row.setLayoutDirection(targetDir);
            st.lastLayoutDirection = targetDir;
        }

        final int resId = model.optionsResourceId();
        if (!st.optionsLoaded || resId != st.lastOptionsResId || (resId != 0 && scene.isResourceDirty(resId))) {
            st.lastOptionsResId = resId;
            st.optionsLoaded = true;
            List<SegmentedControlModel.Option> decoded = Collections.emptyList();
            if (resId != 0 && host != null) {
                final ByteBuffer bytes = host.resource(resId);
                if (bytes != null
                        && NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND.equals(host.resourceKind())) {
                    final List<SegmentedControlModel.Option> parsed = SegmentedControlModel.decodeOptions(bytes);
                    if (parsed != null) decoded = parsed;
                }
            }
            if (!decoded.equals(st.options)) {
                st.options = decoded;
                row.requestLayout();
            }
        }

        final int count = Math.min(st.options.size(), SegmentedControlModel.MAX_SEGMENTS);
        final int rawSel = model.selectedIndex();
        st.selectedIndex = (rawSel >= 0 && rawSel < count) ? rawSel : -1;

        final boolean dark = resolveDarkScheme(scene, nodeIndex, row.getContext());
        final int trackRgba = Rgba.a(visBg) > 0 ? visBg : SegmentedControlModel.trackRgba(dark);
        final int trackArgb = Rgba.toArgb(trackRgba);
        final boolean hasExplicitBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        final int borderArgb = hasExplicitBorder
                ? Rgba.toArgb(visBorderColor)
                : Rgba.toArgb(SegmentedControlModel.borderRgba(dark));
        final int strokePx = Math.max(1, Math.round((hasExplicitBorder ? visBorderWidth : 1f) * density));
        final int pillRgba = model.hasTint()
                ? model.tintRgba()
                : SegmentedControlModel.pillRgba(dark);
        final int pillArgb = Rgba.toArgb(pillRgba);
        final int textRgba = resolveTextRgba(scene, nodeIndex, Rgba.a(visBg) > 0, dark);
        final int unselectedTextArgb = Rgba.toArgb(textRgba);
        final int selectedTextArgb = model.hasTint()
                ? Rgba.toArgb(SegmentedControlModel.contrastingTextRgba(model.tintRgba(), trackRgba))
                : unselectedTextArgb;
        final float fontSizeSp = resolveFontSizeSp(scene, nodeIndex);

        final float outerRadiusDp;
        final float pillRadiusDp;
        if (visRadius > 0f) {
            outerRadiusDp = visRadius;
            pillRadiusDp = Math.max(0f, visRadius - SegmentedControlModel.innerInsetDp());
        } else if (explicitZeroRadius) {
            outerRadiusDp = 0f;
            pillRadiusDp = 0f;
        } else {
            outerRadiusDp = SegmentedControlModel.outerRadiusDp();
            pillRadiusDp = SegmentedControlModel.pillRadiusDp();
        }
        st.resolvedOuterRadiusDp = outerRadiusDp;
        st.resolvedPillRadiusDp = pillRadiusDp;

        final int insetPx = Math.max(0, Math.round(SegmentedControlModel.innerInsetDp() * density));
        row.setPadding(insetPx, insetPx, insetPx, insetPx);
        st.trackBackground.setColor(trackArgb);
        st.trackBackground.setStroke(strokePx, borderArgb);
        st.trackStyled = true;
        if (row.getBackground() != st.trackBackground) {
            row.setBackground(st.trackBackground);
        }

        final float alpha = hasExplicitOpacity
                ? visOpacity
                : (enabled ? 1f : SegmentedControlModel.DISABLED_OPACITY);
        if (row.getAlpha() != alpha) row.setAlpha(alpha);
        applyFallbackContentDescription(st, row, scene, nodeIndex, model.label());

        syncSegmentButtons(
                st,
                nodeId,
                count,
                enabled,
                targetDir,
                pillArgb,
                selectedTextArgb,
                unselectedTextArgb,
                fontSizeSp,
                density);
        applyGeometryClamp(st);
    }

    private void syncSegmentButtons(
            NodeState st,
            int nodeId,
            int count,
            boolean controlEnabled,
            int layoutDir,
            int pillArgb,
            int selectedTextArgb,
            int unselectedTextArgb,
            float fontSizeSp,
            float density) {
        final LinearLayout row = st.row;
        while (st.buttons.size() > count) {
            final int last = st.buttons.size() - 1;
            final Button removed = st.buttons.remove(last);
            st.pillDrawables.remove(last);
            removed.setOnClickListener(null);
            removed.setOnFocusChangeListener(null);
            row.removeView(removed);
        }
        while (st.buttons.size() < count) {
            final int segIdx = st.buttons.size();
            final Button btn = new Button(st.context);
            btn.setAllCaps(false);
            btn.setIncludeFontPadding(false);
            btn.setStateListAnimator(null);
            btn.setGravity(Gravity.CENTER);
            btn.setMaxLines(1);
            btn.setEllipsize(TextUtils.TruncateAt.END);
            btn.setMinWidth(0);
            btn.setMinimumWidth(0);
            btn.setMinHeight(0);
            btn.setMinimumHeight(0);
            btn.setFocusableInTouchMode(false);
            final GradientDrawable pill = new GradientDrawable();
            btn.setAccessibilityDelegate(new View.AccessibilityDelegate() {
                @SuppressWarnings("deprecation")
                @Override
                public void onInitializeAccessibilityNodeInfo(View hostView, AccessibilityNodeInfo info) {
                    super.onInitializeAccessibilityNodeInfo(hostView, info);
                    final boolean checked = segIdx == st.selectedIndex;
                    info.setClassName(RadioButton.class.getName());
                    info.setCheckable(true);
                    info.setChecked(checked);
                    info.setCollectionItemInfo(AccessibilityNodeInfo.CollectionItemInfo.obtain(
                            0, 1, segIdx, 1, false, checked));
                }
            });
            btn.setOnClickListener(v -> {
                if (reconcileDepth != 0 || st.effectiveDisabled || isSubtreeDisabled(v)
                        || segIdx < 0 || segIdx >= st.options.size()
                        || st.options.get(segIdx).disabled() || segIdx == st.selectedIndex) return;
                dispatchChange(st, nodeId, segIdx);
            });
            btn.setOnFocusChangeListener((v, hasFocus) -> onChildOrRowFocusChanged(st, nodeId, hasFocus));
            final LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.MATCH_PARENT, 1f);
            row.addView(btn, lp);
            st.buttons.add(btn);
            st.pillDrawables.add(pill);
        }

        final int padXPx = Math.max(0, Math.round(SegmentedControlModel.segmentPaddingXDp() * 0.5f * density));
        for (int i = 0; i < count; i++) {
            final SegmentedControlModel.Option opt = st.options.get(i);
            final Button btn = st.buttons.get(i);
            final GradientDrawable pill = st.pillDrawables.get(i);
            final boolean selected = i == st.selectedIndex;
            final boolean segEnabled = controlEnabled && !opt.disabled();

            if (!opt.label().contentEquals(btn.getText())) {
                btn.setText(opt.label());
            }
            btn.setEnabled(segEnabled);
            btn.setClickable(segEnabled);
            btn.setSelected(selected);
            btn.setLayoutDirection(layoutDir);
            applyFocusable(btn, segEnabled);
            btn.setPadding(padXPx, 0, padXPx, 0);
            btn.setTextSize(TypedValue.COMPLEX_UNIT_SP, fontSizeSp);
            btn.setTypeface(selected ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);

            int fgArgb = selected ? selectedTextArgb : unselectedTextArgb;
            if (opt.disabled() && controlEnabled) {
                final int a = Math.round(Color.alpha(fgArgb) * SegmentedControlModel.DISABLED_OPACITY);
                fgArgb = (fgArgb & 0x00FFFFFF) | (a << 24);
            }
            btn.setTextColor(fgArgb);

            pill.setColor(selected ? pillArgb : Color.TRANSPARENT);
            if (btn.getBackground() != pill) {
                btn.setBackground(pill);
            }
        }
    }

    private boolean resolveDarkScheme(SceneReader scene, int nodeIndex, Context ctx) {
        final int cs = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex);
        if (cs == NvTables.Values.ColorSchemeHint.DARK) return true;
        if (cs == NvTables.Values.ColorSchemeHint.LIGHT) return false;
        return ctx != null
                && ctx.getResources() != null
                && ctx.getResources().getConfiguration() != null
                && (ctx.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                        == Configuration.UI_MODE_NIGHT_YES;
    }

    private int resolveTextRgba(SceneReader scene, int nodeIndex, boolean hasExplicitBg, boolean dark) {
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0 && tables.typography.isExplicit(tr, NvTables.Typography.COLOR)) {
                final int c = tables.typography.color(tr, NvTables.Typography.COLOR);
                if (Rgba.a(c) > 0) return c;
            }
            if (hasExplicitBg) {
                final int inherited = SceneSemantics.resolveInheritedColor(scene, tables.typography, nodeIndex);
                if (inherited != SceneSemantics.DEFAULT_COLOR && Rgba.a(inherited) > 0) return inherited;
            }
        }
        return SegmentedControlModel.textRgba(dark);
    }

    private float resolveFontSizeSp(SceneReader scene, int nodeIndex) {
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0 && tables.typography.isExplicit(tr, NvTables.Typography.FONT_SIZE)) {
                final float sz = SceneSemantics.finite(
                        tables.typography.f32(tr, NvTables.Typography.FONT_SIZE), 13f);
                if (sz > 0f) return sz;
            }
        }
        return 13f;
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

    private void onChildOrRowFocusChanged(NodeState st, int nodeId, boolean gained) {
        if (reconcileDepth != 0 || st.host == null) return;
        if (gained) {
            st.cancelPendingBlurCheck();
            if (!st.hasFocus && st.view.isEnabled() && !st.effectiveDisabled && !isSubtreeDisabled(st.view)) {
                st.hasFocus = true;
                st.host.send(r -> r.focus(nodeId, nowUs()));
            }
        } else if (st.hasFocus) {
            st.scheduleBlurCheck(() -> {
                if (reconcileDepth != 0 || st.host == null || !st.hasFocus) return;
                final boolean stillFocused = st.row != null ? st.row.hasFocus() : st.view.hasFocus();
                if (!stillFocused) {
                    st.hasFocus = false;
                    st.host.send(r -> r.blur(nodeId, nowUs()));
                }
            });
        }
    }

    private static void dispatchChange(NodeState state, int nodeId, int segIndex) {
        if (state.host == null) return;
        final int encoded = SegmentedControlModel.encodeSegmentIndex(segIndex);
        state.host.send(r -> r.tableEvent(
                NvSegmentedControlTables.SegmentedControl.KEY,
                NvSegmentedControlTables.SegmentedControl.Event.CHANGE,
                nodeId, nowUs(), 0, encoded, 0, 0, 0, 0, 0, null));
    }

    private static void applyGeometryClamp(NodeState st) {
        if (st.row == null || !st.trackStyled) return;
        final float maxRadiusDp = (st.widthDp > 0f && st.heightDp > 0f)
                ? Math.min(st.widthDp, st.heightDp) * 0.5f
                : st.resolvedOuterRadiusDp;
        final float outerPx = Math.min(st.resolvedOuterRadiusDp, maxRadiusDp) * st.density;
        final float pillPx = Math.min(st.resolvedPillRadiusDp, maxRadiusDp) * st.density;
        st.trackBackground.setCornerRadius(outerPx);
        for (int i = 0; i < st.pillDrawables.size(); i++) {
            st.pillDrawables.get(i).setCornerRadius(pillPx);
        }
    }

    private static void applyFocusable(View view, boolean focusable) {
        if (Build.VERSION.SDK_INT >= 26) {
            final int mode = focusable ? View.FOCUSABLE : View.NOT_FOCUSABLE;
            if (view.getFocusable() != mode) view.setFocusable(mode);
        } else if (view.isFocusable() != focusable) {
            view.setFocusable(focusable);
        }
        if (view.isFocusableInTouchMode()) {
            view.setFocusableInTouchMode(false);
        }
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
        final LinearLayout row;
        final int subtag;
        final GradientDrawable trackBackground = new GradientDrawable();
        final List<Button> buttons = new ArrayList<>();
        final List<GradientDrawable> pillDrawables = new ArrayList<>();
        View.OnLayoutChangeListener layoutListener;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedOuterRadiusDp;
        float resolvedPillRadiusDp;
        List<SegmentedControlModel.Option> options = Collections.emptyList();
        int lastOptionsResId;
        boolean optionsLoaded;
        int selectedIndex = -1;
        boolean effectiveDisabled;
        boolean hasFocus;
        Runnable pendingBlurCheck;
        boolean appliedFallbackLabel;
        boolean trackStyled;
        int lastLayoutDirection = -1;

        NodeState(Context context, View view, LinearLayout row, int subtag, FrameHost host, float density) {
            this.context = context;
            this.view = view;
            this.row = row;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void scheduleBlurCheck(Runnable check) {
            cancelPendingBlurCheck();
            pendingBlurCheck = () -> {
                pendingBlurCheck = null;
                check.run();
            };
            view.post(pendingBlurCheck);
        }

        void cancelPendingBlurCheck() {
            if (pendingBlurCheck != null) {
                view.removeCallbacks(pendingBlurCheck);
                pendingBlurCheck = null;
            }
        }

        void detach() {
            cancelPendingBlurCheck();
            if (row != null && layoutListener != null) {
                row.removeOnLayoutChangeListener(layoutListener);
                layoutListener = null;
            }
            for (int i = 0; i < buttons.size(); i++) {
                buttons.get(i).setOnClickListener(null);
                buttons.get(i).setOnFocusChangeListener(null);
            }
            buttons.clear();
            pillDrawables.clear();
            view.setOnFocusChangeListener(null);
        }
    }
}
