package io.github.nativeview.modules.stepper;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Build;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;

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
import io.github.nativeview.modules.stepper.generated.NvStepperTables;

import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.Map;

/**
 * Zero-AndroidX pluggable Android Views {@link NvAndroidNativeViewComponent} for
 * {@code nv.stepper}: mounts a horizontal split {@code −} / {@code +} pill ({@link LinearLayout}
 * with two native {@link Button}s + center divider, subtag {@code 0}) styled with HiDPI
 * {@link GradientDrawable} and {@link RippleDrawable}, light/dark {@code color_scheme} inheritance,
 * {@code tint}, per-button boundary enablement without double-dimming, RTL layout/stepping, and
 * {@code StepperEvent.CHANGE} + {@code StepperEvent.COMMIT} dispatch; or a child-hosting
 * {@link FrameLayout} (subtag {@code 1}) when visual children exist.
 */
public final class NvStepperAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_CONTROL = 0;
    static final int SUBTAG_CONTAINER = 1;
    private static final String MINUS_GLYPH = "\u2212";
    private static final String PLUS_GLYPH = "+";

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final IdentityHashMap<View, NodeState> stateByView = new IdentityHashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private int reconcileDepth;

    @Override public Key64 tableKey() { return NvStepperTables.Stepper.KEY; }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return StepperModel.hasVisualChildren(scene, nodeIndex, layout)
                ? SUBTAG_CONTAINER : SUBTAG_CONTROL;
    }

    @Override public ViewGroup childContainer(View view) { return view instanceof FrameLayout ? (FrameLayout) view : null; }
    @Override public boolean watchesChildren() { return true; }
    @Override public boolean watchesTypography() { return true; }
    @Override public boolean ownsVisualStyle() { return true; }
    @Override public boolean ownsVisualStyle(int subtag) { return subtag == SUBTAG_CONTROL; }
    @Override public boolean ownsClickListener(int subtag) { return subtag == SUBTAG_CONTROL; }
    @Override public boolean ownsNativePointer(View view, int subtag) {
        if (subtag != SUBTAG_CONTROL || view == null || !view.isAttachedToWindow()
                || view.getVisibility() != View.VISIBLE || !view.isEnabled()
                || isSubtreeDisabled(view)) {
            return false;
        }
        final NodeState st = stateByView.get(view);
        if (st == null || st.detached || st.effectiveDisabled) return false;
        final boolean hasRange = StepperModel.normalizeMax(st.min, st.max)
                > StepperModel.normalizeMin(st.min, st.max);
        return hasRange && ((st.decButton != null && st.decButton.isEnabled())
                || (st.incButton != null && st.incButton.isEnabled()));
    }
    @Override public boolean hasLeafMeasurer() { return true; }

    @Override
    public boolean measureLeaf(
            Context ctx, float d, float fs, NativeRuntime.TextMeasurer tm,
            LeafMeasure.Input in, float[] outWh) {
        return StepperModel.measureLeaf(in, outWh);
    }

    @Override public void onReconcileStart() { reconcileDepth++; }
    @Override public void onReconcileEnd() { if (reconcileDepth > 0) reconcileDepth--; }

    @Override
    public View mount(
            Context context, int nodeId, int subtag,
            SceneReader scene, TableReader table, FrameHost host, float density) {
        final float d = sanitizeDensity(density);
        final View view;
        final LinearLayout row;
        final Button decBtn;
        final Button incBtn;
        final View divider;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            row = null;
            decBtn = null;
            incBtn = null;
            divider = null;
        } else {
            row = new LinearLayout(context);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setClipToPadding(true);
            row.setFocusableInTouchMode(false);

            decBtn = makeHalfButton(context, MINUS_GLYPH, "Decrement");
            divider = new View(context);
            divider.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            incBtn = makeHalfButton(context, PLUS_GLYPH, "Increment");

            final LinearLayout.LayoutParams halfLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.MATCH_PARENT, 1f);
            final LinearLayout.LayoutParams divLp = new LinearLayout.LayoutParams(
                    Math.max(1, Math.round(StepperModel.defaultBorderWidthDp() * d)),
                    ViewGroup.LayoutParams.MATCH_PARENT);
            row.addView(decBtn, halfLp);
            row.addView(divider, divLp);
            row.addView(incBtn, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
            view = row;
        }

        final NodeState state = new NodeState(context, view, row, decBtn, incBtn, divider, subtag, host, d);
        states.put(nodeId, state);
        stateByView.put(view, state);

        if (row != null && decBtn != null && incBtn != null) {
            decBtn.setOnClickListener(v -> handleStep(state, nodeId, v, -1));
            incBtn.setOnClickListener(v -> handleStep(state, nodeId, v, 1));
            decBtn.setOnFocusChangeListener((v, hasFocus) -> onChildOrRowFocusChanged(state, nodeId, hasFocus));
            incBtn.setOnFocusChangeListener((v, hasFocus) -> onChildOrRowFocusChanged(state, nodeId, hasFocus));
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

    private static Button makeHalfButton(Context context, String glyph, String contentDesc) {
        final Button btn = new Button(context);
        btn.setText(glyph);
        btn.setContentDescription(contentDesc);
        btn.setAllCaps(false);
        btn.setIncludeFontPadding(false);
        btn.setStateListAnimator(null);
        btn.setGravity(Gravity.CENTER);
        btn.setPadding(0, 0, 0, 0);
        btn.setMinWidth(0);
        btn.setMinimumWidth(0);
        btn.setMinHeight(0);
        btn.setMinimumHeight(0);
        btn.setTypeface(Typeface.DEFAULT_BOLD);
        btn.setFocusableInTouchMode(false);
        return btn;
    }

    private void handleStep(NodeState st, int nodeId, View btn, int delta) {
        if (reconcileDepth != 0 || st.effectiveDisabled || isSubtreeDisabled(btn) || st.host == null) {
            return;
        }
        final Float next = StepperModel.stepValue(st.value, st.min, st.max, st.step, st.wraps, delta);
        if (next == null) return;
        final int bits = StepperModel.encodeStepperValue(next);
        final long ts = nowUs();
        st.host.send(r -> {
            r.tableEvent(
                    NvStepperTables.Stepper.KEY,
                    NvStepperTables.Stepper.Event.CHANGE,
                    nodeId, ts, 0, bits, 0, 0, 0, 0, 0, null);
            r.tableEvent(
                    NvStepperTables.Stepper.KEY,
                    NvStepperTables.Stepper.Event.COMMIT,
                    nodeId, ts, 0, bits, 0, 0, 0, 0, 0, null);
        });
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
            stateByView.remove(state.view);
            state.detach();
        } else if (view != null) {
            stateByView.remove(view);
            view.setOnFocusChangeListener(null);
        }
    }

    @Override
    public void clear() {
        for (NodeState state : states.values()) state.detach();
        states.clear();
        stateByView.clear();
    }

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table,
            FrameHost host, float density) {
        st.host = host;
        st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final StepperModel model = StepperModel.decode(scene, table, nodeIndex);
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
        st.step = model.step();
        st.wraps = model.wraps();
        st.effectiveDisabled = effectiveDisabled;
        st.isRtl = isRtl;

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
                explicitZeroRadius = StepperModel.isExplicitZeroRadius(
                        tables.visual, vr, Rgba.a(visBg) > 0, visBorderWidth > 0f, hasExplicitOpacity);
            }
        }

        final View view = st.view;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);

        if (st.subtag == SUBTAG_CONTAINER || st.row == null) {
            applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : StepperModel.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final LinearLayout row = st.row;
        final int targetDir = isRtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
        if (st.lastLayoutDirection != targetDir) {
            row.setLayoutDirection(targetDir);
            st.lastLayoutDirection = targetDir;
            st.lastRadiusBits = -1;
        }

        final boolean dark = resolveEffectiveIsDark(scene, nodeIndex, row.getContext());
        final int surfaceArgb = Rgba.a(visBg) > 0
                ? Rgba.toArgb(visBg)
                : Rgba.toArgb(StepperModel.surfaceRgba(dark));
        final boolean hasExplicitBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        final int borderArgb = hasExplicitBorder
                ? Rgba.toArgb(visBorderColor)
                : Rgba.toArgb(StepperModel.borderRgba(dark));
        final int dividerArgb = hasExplicitBorder
                ? Rgba.toArgb(visBorderColor)
                : Rgba.toArgb(StepperModel.dividerRgba(dark));
        final float strokeDp = hasExplicitBorder ? visBorderWidth : StepperModel.defaultBorderWidthDp();
        final int strokePx = Math.max(1, Math.round(strokeDp * density));
        final float radiusDp = visRadius > 0f
                ? visRadius
                : (explicitZeroRadius ? 0f : StepperModel.defaultCornerRadiusDp());
        st.resolvedRadiusDp = radiusDp;

        if (!st.bgStyled || st.lastFillArgb != surfaceArgb || st.lastBorderArgb != borderArgb || st.lastStrokePx != strokePx) {
            st.pillBackground.setColor(surfaceArgb);
            st.pillBackground.setStroke(strokePx, borderArgb);
            st.lastFillArgb = surfaceArgb;
            st.lastBorderArgb = borderArgb;
            st.lastStrokePx = strokePx;
            st.bgStyled = true;
        }
        if (row.getBackground() != st.pillBackground) row.setBackground(st.pillBackground);

        st.divider.setBackgroundColor(dividerArgb);
        final int divMarginPx = Math.max(strokePx, Math.round(6f * density));
        final LinearLayout.LayoutParams divLp = (LinearLayout.LayoutParams) st.divider.getLayoutParams();
        if (divLp.width != strokePx || divLp.topMargin != divMarginPx || divLp.bottomMargin != divMarginPx) {
            divLp.width = strokePx;
            divLp.topMargin = divMarginPx;
            divLp.bottomMargin = divMarginPx;
            st.divider.setLayoutParams(divLp);
        }

        final int baseGlyphArgb = model.hasTint()
                ? Rgba.toArgb(model.tintRgba())
                : resolveGlyphArgb(scene, nodeIndex, Rgba.a(visBg) > 0, dark);
        final int rippleBaseArgb = model.hasTint()
                ? Rgba.toArgb(model.tintRgba())
                : Rgba.toArgb(StepperModel.accentRgba(dark));
        final int rippleArgb = (rippleBaseArgb & 0x00FFFFFF) | (0x26 << 24);
        final float fontSizeSp = resolveFontSizeSp(scene, nodeIndex);

        final boolean canDec = StepperModel.canDecrement(model.value(), model.min(), model.max(), model.wraps(), effectiveDisabled);
        final boolean canInc = StepperModel.canIncrement(model.value(), model.min(), model.max(), model.wraps(), effectiveDisabled);

        styleHalfButton(st.decButton, st.decMask, st, canDec, effectiveDisabled, baseGlyphArgb, rippleArgb, fontSizeSp, true);
        styleHalfButton(st.incButton, st.incMask, st, canInc, effectiveDisabled, baseGlyphArgb, rippleArgb, fontSizeSp, false);

        final float alpha = hasExplicitOpacity
                ? visOpacity
                : (enabled ? 1f : StepperModel.DISABLED_OPACITY);
        if (row.getAlpha() != alpha) row.setAlpha(alpha);
        applyFallbackContentDescription(st, row, scene, nodeIndex, model.label());
        applyGeometryClamp(st);
    }

    private void styleHalfButton(
            Button btn, GradientDrawable mask, NodeState st,
            boolean halfEnabled, boolean controlDisabled,
            int baseGlyphArgb, int rippleArgb, float fontSizeSp, boolean isDec) {
        if (btn.isEnabled() != halfEnabled) btn.setEnabled(halfEnabled);
        if (btn.isClickable() != halfEnabled) btn.setClickable(halfEnabled);
        applyFocusable(btn, halfEnabled);
        btn.setTextSize(TypedValue.COMPLEX_UNIT_SP, fontSizeSp);

        int fgArgb = baseGlyphArgb;
        if (!halfEnabled && !controlDisabled) {
            final int dimmedAlpha = Math.round(Color.alpha(fgArgb) * StepperModel.BOUNDARY_DISABLED_ALPHA);
            fgArgb = (fgArgb & 0x00FFFFFF) | (dimmedAlpha << 24);
        }
        btn.setTextColor(fgArgb);

        final int lastRipple = isDec ? st.lastDecRippleArgb : st.lastIncRippleArgb;
        if (btn.getBackground() == null || lastRipple != rippleArgb) {
            mask.setColor(Color.WHITE);
            btn.setBackground(new RippleDrawable(ColorStateList.valueOf(rippleArgb), null, mask));
            if (isDec) st.lastDecRippleArgb = rippleArgb;
            else st.lastIncRippleArgb = rippleArgb;
        }
    }

    private boolean resolveEffectiveIsDark(SceneReader scene, int nodeIndex, Context ctx) {
        final int cs = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex);
        if (cs == NvTables.Values.ColorSchemeHint.DARK) return true;
        if (cs == NvTables.Values.ColorSchemeHint.LIGHT) return false;
        return ctx != null
                && ctx.getResources() != null
                && ctx.getResources().getConfiguration() != null
                && (ctx.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                        == Configuration.UI_MODE_NIGHT_YES;
    }

    private int resolveGlyphArgb(SceneReader scene, int nodeIndex, boolean hasExplicitBg, boolean dark) {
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
        return Rgba.toArgb(StepperModel.glyphRgba(dark));
    }

    private float resolveFontSizeSp(SceneReader scene, int nodeIndex) {
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0 && tables.typography.isExplicit(tr, NvTables.Typography.FONT_SIZE)) {
                final float sz = SceneSemantics.finite(
                        tables.typography.f32(tr, NvTables.Typography.FONT_SIZE), 16f);
                if (sz > 0f) return sz;
            }
        }
        return 16f;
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

    private static void applyGeometryClamp(NodeState st) {
        if (st.row == null || !st.bgStyled) return;
        final float maxRadiusDp = (st.widthDp > 0f && st.heightDp > 0f)
                ? Math.min(st.widthDp, st.heightDp) * 0.5f : st.resolvedRadiusDp;
        final float radiusPx = Math.min(st.resolvedRadiusDp, maxRadiusDp) * st.density;
        final int radiusBits = Float.floatToRawIntBits(radiusPx);
        if (st.lastRadiusBits != radiusBits) {
            st.pillBackground.setCornerRadius(radiusPx);
            final float[] startRadii = new float[] {radiusPx, radiusPx, 0f, 0f, 0f, 0f, radiusPx, radiusPx};
            final float[] endRadii = new float[] {0f, 0f, radiusPx, radiusPx, radiusPx, radiusPx, 0f, 0f};
            st.decMask.setCornerRadii(st.isRtl ? endRadii : startRadii);
            st.incMask.setCornerRadii(st.isRtl ? startRadii : endRadii);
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
        final LinearLayout row;
        final Button decButton;
        final Button incButton;
        final View divider;
        final int subtag;
        final GradientDrawable pillBackground = new GradientDrawable();
        final GradientDrawable decMask = new GradientDrawable();
        final GradientDrawable incMask = new GradientDrawable();
        View.OnLayoutChangeListener layoutListener;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedRadiusDp;
        float value;
        float min;
        float max = 100f;
        float step = 1f;
        boolean wraps;
        boolean detached;
        boolean effectiveDisabled;
        boolean isRtl;
        boolean hasFocus;
        Runnable pendingBlurCheck;
        boolean appliedFallbackLabel;
        boolean bgStyled;
        int lastFillArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits = -1;
        int lastLayoutDirection = -1;
        int lastDecRippleArgb;
        int lastIncRippleArgb;

        NodeState(
                Context context, View view, LinearLayout row,
                Button decButton, Button incButton, View divider,
                int subtag, FrameHost host, float density) {
            this.context = context;
            this.view = view;
            this.row = row;
            this.decButton = decButton;
            this.incButton = incButton;
            this.divider = divider;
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
            detached = true;
            host = null;
            cancelPendingBlurCheck();
            if (row != null && layoutListener != null) {
                row.removeOnLayoutChangeListener(layoutListener);
                layoutListener = null;
            }
            if (decButton != null) {
                decButton.setOnClickListener(null);
                decButton.setOnFocusChangeListener(null);
            }
            if (incButton != null) {
                incButton.setOnClickListener(null);
                incButton.setOnFocusChangeListener(null);
            }
            view.setOnFocusChangeListener(null);
        }
    }
}
