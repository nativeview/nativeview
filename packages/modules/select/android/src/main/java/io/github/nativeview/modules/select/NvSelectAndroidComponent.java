package io.github.nativeview.modules.select;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.LayerDrawable;
import android.os.Build;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.AdapterView;
import android.widget.FrameLayout;
import android.widget.Spinner;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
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
import io.github.nativeview.modules.select.generated.NvSelectTables;

import java.nio.ByteBuffer;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.select}: mounts a
 * real {@link android.widget.Spinner} (subtag {@code 0}) backed by a custom {@link BaseAdapter}
 * honoring disabled options, placeholder rows, controlled snapback when {@code syncGeneration}
 * does not advance, RTL {@code layoutDirection}, single-source {@link NvSelectPolicy} chrome,
 * {@code Visual::opacity} clamping, focus/blur, and fallback {@code contentDescription}; or a
 * child-hosting {@link FrameLayout} (subtag {@code 1}) when visual children exist.
 */
public final class NvSelectAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_SPINNER = 0;
    static final int SUBTAG_CONTAINER = 1;

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private final NativeLeafMeasurer nativeMeasurer = new NativeLeafMeasurer(SelectModel.defaultHeightDp());
    private final TriggerProbe probe = new TriggerProbe();
    private int reconcileDepth;

    @Override
    public Key64 tableKey() {
        return NvSelectTables.Select.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return SelectModel.hasVisualChildren(scene, nodeIndex, layout)
                ? SUBTAG_CONTAINER
                : SUBTAG_SPINNER;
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
        return subtag == SUBTAG_SPINNER;
    }

    @Override
    public boolean ownsClickListener(int subtag) {
        return subtag == SUBTAG_SPINNER;
    }

    @Override
    public boolean hasLeafMeasurer() {
        return true;
    }

    @Override
    public boolean measureLeaf(
            Context context,
            float density,
            float fontScale,
            NativeRuntime.TextMeasurer textMeasurer,
            LeafMeasure.Input in,
            float[] outWh) {
        return nativeMeasurer.measure(
                in,
                (input, box) -> probe.measure(context, input, box),
                (input, minHeight, wh) -> SelectModel.measureLeaf(textMeasurer, input, minHeight, wh),
                outWh);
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
        final Spinner spinner;
        final SelectAdapter adapter;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            spinner = null;
            adapter = null;
        } else {
            adapter = new SelectAdapter(context);
            spinner = TriggerProbe.newTrigger(context, adapter, d);
            view = spinner;
        }

        final NodeState state = new NodeState(view, spinner, adapter, subtag, host, d);
        states.put(nodeId, state);

        view.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || state.host == null) return;
            if (hasFocus && v.isEnabled() && !state.effectiveDisabled && !isSubtreeDisabled(v)) {
                state.host.send(r -> r.focus(nodeId, nowUs()));
            } else if (!hasFocus) {
                state.host.send(r -> r.blur(nodeId, nowUs()));
            }
        });

        if (spinner != null) {
            spinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
                @Override
                public void onItemSelected(AdapterView<?> parent, View itemView, int position, long id) {
                    if (state.syncing || reconcileDepth != 0) return;
                    if (position == state.lastAdapterPos) return;
                    final int optIdx = state.adapter.optionIndexAt(position);
                    if (state.effectiveDisabled
                            || isSubtreeDisabled(spinner)
                            || optIdx < 0
                            || optIdx >= state.options.size()
                            || state.options.get(optIdx).disabled()) {
                        snapSelection(state, spinner);
                        return;
                    }
                    final int genBefore = state.syncGeneration;
                    dispatchSelectChange(state, nodeId, optIdx);
                    if (state.syncGeneration == genBefore
                            && spinner.getSelectedItemPosition() != state.lastAdapterPos) {
                        snapSelection(state, spinner);
                    }
                }

                @Override
                public void onNothingSelected(AdapterView<?> parent) {
                    // Controlled selection is synced exclusively from Rust scene rows.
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
            spinner.addOnLayoutChangeListener(state.layoutListener);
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
            if (view instanceof Spinner) {
                ((Spinner) view).setOnItemSelectedListener(null);
            }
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

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density) {
        st.host = host;
        st.density = density;
        st.syncGeneration++;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final SelectModel model = SelectModel.decode(scene, table, nodeIndex);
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
                        Math.min(
                                1f,
                                SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f)));
                if (rawOp < 1f) {
                    hasExplicitOpacity = true;
                    visOpacity = rawOp;
                }
                explicitZeroRadius = SelectModel.isExplicitZeroRadius(
                        tables.visual,
                        vr,
                        Rgba.a(visBg) > 0,
                        visBorderWidth > 0f,
                        hasExplicitOpacity);
            }
        }

        final View view = st.view;
        st.effectiveDisabled = effectiveDisabled;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);
        applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || st.spinner == null) {
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : SelectModel.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final Spinner sp = st.spinner;
        final int targetDir = isRtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
        if (st.lastLayoutDirection != targetDir) {
            sp.setLayoutDirection(targetDir);
            st.lastLayoutDirection = targetDir;
        }

        // Refresh options resource when id changed, never loaded, or marked dirty by the scene.
        final int resId = model.optionsResourceId();
        if (!st.optionsLoaded || resId != st.lastOptionsResId || (resId != 0 && scene.isResourceDirty(resId))) {
            st.lastOptionsResId = resId;
            st.optionsLoaded = true;
            List<SelectModel.Option> decoded = Collections.emptyList();
            if (resId != 0 && host != null) {
                final ByteBuffer bytes = host.resource(resId);
                if (bytes != null && NvSelectTables.Select.OPTIONS_RESOURCE_KIND.equals(host.resourceKind())) {
                    final List<SelectModel.Option> parsed = SelectModel.decodeOptions(bytes);
                    if (parsed != null) {
                        decoded = parsed;
                    }
                }
            }
            st.options = decoded;
        }

        final boolean dark = resolveDarkScheme(scene, nodeIndex, sp.getContext());
        final int textRgba = resolveTextRgba(scene, nodeIndex, Rgba.a(visBg) > 0, dark);
        final int textArgb = Rgba.toArgb(textRgba);
        final float fontSizeSp = resolveFontSizeSp(scene, nodeIndex);
        final int placeholderArgb = Rgba.toArgb(SelectModel.defaultPlaceholderRgba(dark));
        final int padXPx = Math.max(0, Math.round(SelectModel.defaultPaddingXDp() * density));

        final int selIdx = model.selectedIndex();
        final boolean validSelection = selIdx >= 0 && selIdx < st.options.size();
        final boolean showPlaceholder = !validSelection;
        final int adapterPos = validSelection ? selIdx : 0;

        st.selectedIndex = validSelection ? selIdx : -1;
        st.lastAdapterPos = adapterPos;
        st.syncing = true;
        try {
            st.adapter.update(
                    st.options,
                    model.placeholder(),
                    showPlaceholder,
                    textArgb,
                    placeholderArgb,
                    fontSizeSp,
                    padXPx,
                    targetDir,
                    density);
            if (sp.getSelectedItemPosition() != adapterPos) {
                sp.setSelection(adapterPos, false);
            }
        } finally {
            st.syncing = false;
        }

        applyFallbackContentDescription(st, sp, scene, nodeIndex, model.label());

        final float alpha = hasExplicitOpacity
                ? visOpacity
                : (enabled ? 1f : SelectModel.DISABLED_OPACITY);
        if (sp.getAlpha() != alpha) {
            sp.setAlpha(alpha);
        }

        final int fillArgb = Rgba.a(visBg) > 0
                ? Rgba.toArgb(visBg)
                : Rgba.toArgb(SelectModel.defaultBgRgba(dark));
        final int popupFillArgb = Rgba.toArgb(SelectModel.popupBgRgba(visBg, dark, textRgba));
        final boolean hasExplicitBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        final int borderArgb = hasExplicitBorder
                ? Rgba.toArgb(visBorderColor)
                : Rgba.toArgb(SelectModel.borderRgba(model.hasTint(), model.tintRgba(), dark));
        final float strokeDp = hasExplicitBorder ? visBorderWidth : 1f;
        final int strokePx = Math.max(1, Math.round(strokeDp * density));
        final float radiusDp = visRadius > 0f
                ? visRadius
                : (explicitZeroRadius ? 0f : SelectModel.defaultCornerRadiusDp());

        st.resolvedRadiusDp = radiusDp;
        final int chevronArgb = model.hasTint()
                ? Rgba.toArgb(model.tintRgba())
                : textArgb;
        final GradientDrawable bg = st.background;
        if (!st.bgStyled
                || st.lastFillArgb != fillArgb
                || st.lastPopupFillArgb != popupFillArgb
                || st.lastBorderArgb != borderArgb
                || st.lastStrokePx != strokePx) {
            bg.setColor(fillArgb);
            bg.setStroke(strokePx, borderArgb);
            st.popupBackground.setColor(popupFillArgb);
            st.popupBackground.setStroke(strokePx, borderArgb);
            st.lastFillArgb = fillArgb;
            st.lastPopupFillArgb = popupFillArgb;
            st.lastBorderArgb = borderArgb;
            st.lastStrokePx = strokePx;
            st.bgStyled = true;
        }
        if (st.lastChevronArgb != chevronArgb
                || st.lastChevronRtl != isRtl
                || st.lastChevronDensityBits != Float.floatToRawIntBits(density)) {
            st.chevronDrawable.configure(chevronArgb, density, isRtl);
            st.lastChevronArgb = chevronArgb;
            st.lastChevronRtl = isRtl;
            st.lastChevronDensityBits = Float.floatToRawIntBits(density);
        }
        if (sp.getBackground() != st.layeredBackground) {
            sp.setBackground(st.layeredBackground);
            // The theme's stock Spinner background left its padding behind (an end inset for the
            // stock arrow) and the layered background reports none, so it would stay: the adapter's
            // rows own every inset (text padding plus the chevron), so the Spinner keeps none.
            sp.setPaddingRelative(0, 0, 0, 0);
        }
        if (!st.popupBgAttached) {
            sp.setPopupBackgroundDrawable(st.popupBackground);
            st.popupBgAttached = true;
        }
        applyGeometryClamp(st);
    }

    private boolean resolveDarkScheme(SceneReader scene, int nodeIndex, Context ctx) {
        final int cs = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex);
        if (cs == NvTables.Values.ColorSchemeHint.DARK) return true;
        if (cs == NvTables.Values.ColorSchemeHint.LIGHT) return false;
        if (ctx != null && ctx.getResources() != null && ctx.getResources().getConfiguration() != null) {
            return (ctx.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                    == Configuration.UI_MODE_NIGHT_YES;
        }
        return false;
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
        return SelectModel.defaultTextRgba(dark);
    }

    private float resolveFontSizeSp(SceneReader scene, int nodeIndex) {
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0 && tables.typography.isExplicit(tr, NvTables.Typography.FONT_SIZE)) {
                final float sz = SceneSemantics.finite(
                        tables.typography.f32(tr, NvTables.Typography.FONT_SIZE), 0f);
                if (sz > 0f) return sz;
            }
        }
        return SelectModel.defaultFontSizeDp();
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

    private static void dispatchSelectChange(NodeState state, int nodeId, int optIndex) {
        if (state.host == null) return;
        final int encoded = SelectModel.encodeSelectIndex(optIndex);
        state.host.send(r -> r.tableEvent(
                NvSelectTables.Select.KEY,
                NvSelectTables.Select.Event.CHANGE,
                nodeId,
                nowUs(),
                0,
                encoded,
                0,
                0,
                0,
                0,
                0,
                null));
    }

    private static void snapSelection(NodeState state, Spinner spinner) {
        state.syncing = true;
        try {
            if (state.lastAdapterPos >= 0 && state.lastAdapterPos < state.adapter.getCount()) {
                spinner.setSelection(state.lastAdapterPos, false);
            }
        } finally {
            state.syncing = false;
        }
    }

    private static void applyGeometryClamp(NodeState st) {
        if (st.spinner == null) return;
        final int wPx = Math.round(st.widthDp * st.density);
        if (wPx > 0 && st.lastDropDownWidthPx != wPx) {
            st.spinner.setDropDownWidth(wPx);
            st.lastDropDownWidthPx = wPx;
        }
        if (!st.bgStyled) return;
        final float maxRadiusDp = (st.widthDp > 0f && st.heightDp > 0f)
                ? Math.min(st.widthDp, st.heightDp) * 0.5f
                : st.resolvedRadiusDp;
        final float radiusPx = Math.min(st.resolvedRadiusDp, maxRadiusDp) * st.density;
        final float popupRadiusPx = Math.min(Math.min(st.resolvedRadiusDp, maxRadiusDp), SelectModel.popupMaxRadiusDp()) * st.density;
        final int radiusBits = Float.floatToRawIntBits(radiusPx);
        if (st.lastRadiusBits != radiusBits) {
            st.background.setCornerRadius(radiusPx);
            st.popupBackground.setCornerRadius(popupRadiusPx);
            st.lastRadiusBits = radiusBits;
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

    private static float sanitizeDensity(float density) {
        return Float.isFinite(density) && density > 0f ? density : 1f;
    }

    private static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    private static final class NodeState {
        final View view;
        final Spinner spinner;
        final SelectAdapter adapter;
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        final GradientDrawable popupBackground = new GradientDrawable();
        final ChevronDrawable chevronDrawable = new ChevronDrawable();
        final LayerDrawable layeredBackground = TriggerProbe.newTriggerBackground(background, chevronDrawable);
        View.OnLayoutChangeListener layoutListener;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedRadiusDp;
        List<SelectModel.Option> options = Collections.emptyList();
        int lastOptionsResId;
        boolean optionsLoaded;
        int selectedIndex = -1;
        int lastAdapterPos;
        int syncGeneration;
        boolean effectiveDisabled;
        boolean syncing;
        boolean appliedFallbackLabel;
        boolean bgStyled;
        boolean popupBgAttached;
        int lastFillArgb;
        int lastPopupFillArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits = -1;
        int lastDropDownWidthPx;
        int lastLayoutDirection = -1;
        int lastChevronArgb;
        boolean lastChevronRtl;
        int lastChevronDensityBits = -1;

        NodeState(
                View view,
                Spinner spinner,
                SelectAdapter adapter,
                int subtag,
                FrameHost host,
                float density) {
            this.view = view;
            this.spinner = spinner;
            this.adapter = adapter;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void detach() {
            if (spinner != null) {
                spinner.setOnItemSelectedListener(null);
                if (layoutListener != null) {
                    spinner.removeOnLayoutChangeListener(layoutListener);
                    layoutListener = null;
                }
            }
            view.setOnFocusChangeListener(null);
        }
    }
}
