package io.github.nativeview.modules.segmented_control;

import io.github.nativeview.host.OptionList;
import android.content.Context;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.RadioButton;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.android.NvControlViews;
import io.github.nativeview.android.NvStatefulViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeLeafMeasurer;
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
import java.util.List;

/**
 * Zero-AndroidX pluggable Android Views {@link NvAndroidNativeViewComponent} for
 * {@code nv.segmented_control}: mounts a horizontal {@link LinearLayout} of segment
 * {@link Button} items (subtag {@code 0}) styled with {@link NvSegmentedControlPolicy}
 * rounded track/pill {@link GradientDrawable}s, per-segment disabled state, {@code tint},
 * {@link SceneSemantics#effectiveColorScheme} light/dark defaults, RTL support,
 * {@code setFocusableInTouchMode(false)}, and {@link AccessibilityNodeInfo} radio/checked
 * metadata; or a child-hosting {@link FrameLayout} (subtag {@code 1}) when visual children exist.
 */
public final class NvSegmentedControlAndroidComponent extends NvStatefulViewComponent<NvSegmentedControlAndroidComponent.NodeState> {
    static final int SUBTAG_CONTROL = 0;
    static final int SUBTAG_CONTAINER = 1;

    private final NativeLeafMeasurer nativeMeasurer = new NativeLeafMeasurer(SegmentedControlModel.defaultHeightDp());
    private final SegmentRow probe = new SegmentRow();

    @Override public Key64 tableKey() { return NvSegmentedControlTables.SegmentedControl.KEY; }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        return controlSubtag(scene, nodeIndex, SUBTAG_CONTROL, SUBTAG_CONTAINER);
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
        return nativeMeasurer.measure(
                in,
                (input, box) -> probe.measure(context, input, box),
                (input, minHeight, wh) -> SegmentedControlModel.measureLeaf(textMeasurer, input, minHeight, wh),
                outWh);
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
        final float d = NvControlViews.sanitizeDensity(density);
        final View view;
        final LinearLayout row;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            row = null;
        } else {
            row = SegmentRow.newRow(context, d);
            view = row;
        }

        final NodeState state = new NodeState(view, row, subtag, host, d);
        track(nodeId, state);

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

        view.setOnFocusChangeListener((v, hasFocus) -> onFocusWithinChanged(state, nodeId, hasFocus));

        applyRow(state, nodeId, scene, table, host, d);
        return view;
    }


    @Override
    protected void detachUntracked(View view) {
        view.setOnFocusChangeListener(null);
    }

    @Override
    protected boolean invalidateResource(NodeState st, int resourceId) {
        if (st.lastOptionsResId != resourceId) return false;
        st.optionsLoaded = false;
        return true;
    }

    @Override
    protected void applyRow(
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
                explicitZeroRadius = SceneSemantics.isExplicitZeroRadius(
                        tables.visual, vr, Rgba.a(visBg) > 0, visBorderWidth > 0f, hasExplicitOpacity);
            }
        }

        final View view = st.view;
        st.effectiveDisabled = effectiveDisabled;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);

        if (st.subtag == SUBTAG_CONTAINER || st.row == null) {
            NvControlViews.applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);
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
            List<OptionList.Option> decoded = Collections.emptyList();
            if (resId != 0 && host != null) {
                final ByteBuffer bytes = host.resource(resId);
                if (bytes != null
                        && NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND.equals(host.resourceKind())) {
                    final List<OptionList.Option> parsed = SegmentedControlModel.decodeOptions(bytes);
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

        final boolean dark = NvControlViews.isDark(scene, tables, nodeIndex, row.getContext());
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
        final float fontSizeSp = SceneSemantics.explicitFontSize(scene, tables.typography, nodeIndex, 13f);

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

        SegmentRow.applyMetrics(row, density);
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
        st.applyFallbackLabel(row, scene, tables, nodeIndex, model.label());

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
            final Button btn = SegmentRow.newButton(st.context);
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
                if (reconcileDepth != 0 || st.effectiveDisabled || NvControlViews.isSubtreeDisabled(v)
                        || segIdx < 0 || segIdx >= st.options.size()
                        || st.options.get(segIdx).disabled() || segIdx == st.selectedIndex) return;
                dispatchChange(st, nodeId, segIdx);
            });
            btn.setOnFocusChangeListener((v, hasFocus) -> onFocusWithinChanged(st, nodeId, hasFocus));
            row.addView(btn, SegmentRow.buttonLayout());
            st.buttons.add(btn);
            st.pillDrawables.add(pill);
        }

        for (int i = 0; i < count; i++) {
            final OptionList.Option opt = st.options.get(i);
            final Button btn = st.buttons.get(i);
            final GradientDrawable pill = st.pillDrawables.get(i);
            final boolean selected = i == st.selectedIndex;
            final boolean segEnabled = controlEnabled && !opt.disabled();

            btn.setEnabled(segEnabled);
            btn.setClickable(segEnabled);
            btn.setSelected(selected);
            btn.setLayoutDirection(layoutDir);
            NvControlViews.applyFocusable(btn, segEnabled);
            SegmentRow.styleButton(btn, opt.label(), fontSizeSp, selected, density);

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

    private static void dispatchChange(NodeState state, int nodeId, int segIndex) {
        if (state.host == null) return;
        final int encoded = SegmentedControlModel.encodeSegmentIndex(segIndex);
        state.host.send(r -> r.tableEvent(
                NvSegmentedControlTables.SegmentedControl.KEY,
                NvSegmentedControlTables.SegmentedControl.Event.CHANGE,
                nodeId, NvControlViews.nowUs(), 0, encoded, 0, 0, 0, 0, 0, null));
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

    static final class NodeState extends NvStatefulViewComponent.NodeState {
        final LinearLayout row;
        final int subtag;
        final GradientDrawable trackBackground = new GradientDrawable();
        final List<Button> buttons = new ArrayList<>();
        final List<GradientDrawable> pillDrawables = new ArrayList<>();
        View.OnLayoutChangeListener layoutListener;
        float resolvedOuterRadiusDp;
        float resolvedPillRadiusDp;
        List<OptionList.Option> options = Collections.emptyList();
        int lastOptionsResId;
        boolean optionsLoaded;
        int selectedIndex = -1;
        boolean trackStyled;
        int lastLayoutDirection = -1;

        NodeState(View view, LinearLayout row, int subtag, FrameHost host, float density) {
            super(view, host, density);
            this.row = row;
            this.subtag = subtag;
        }

        @Override
        public void detach() {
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
