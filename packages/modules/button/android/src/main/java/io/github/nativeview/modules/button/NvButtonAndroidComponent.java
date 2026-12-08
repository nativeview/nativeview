package io.github.nativeview.modules.button;

import android.content.Context;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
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
import io.github.nativeview.modules.button.generated.NvButtonPolicy;
import io.github.nativeview.modules.button.generated.NvButtonTables;

import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.button}: mounts a
 * real {@link android.widget.Button} (subtag {@code 0}) when standalone or a child-hosting
 * {@link FrameLayout} (subtag {@code 1}) when visual children exist, resolves variant/size/tint
 * chrome from generated {@code NvButtonPolicy} merged with {@code nv.visual} and
 * {@code nv.typography} overrides via a reused {@link GradientDrawable}, honors
 * {@code disabled || loading || coreDisabled}, tracks focus/resize, and routes clicks through
 * {@code NvSceneRenderer.bindPress}.
 */
public final class NvButtonAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_BUTTON = 0;
    static final int SUBTAG_CONTAINER = 1;

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private final NvButtonStyle resolved = new NvButtonStyle();
    private int reconcileDepth;

    @Override
    public Key64 tableKey() {
        return NvButtonTables.Button.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        return NvButtonStyle.hasVisualChildren(scene, nodeIndex) ? SUBTAG_CONTAINER : SUBTAG_BUTTON;
    }

    @Override
    public ViewGroup childContainer(View view) {
        return view instanceof FrameLayout ? (FrameLayout) view : null;
    }

    @Override
    public boolean watchesTypography() {
        return true;
    }

    @Override
    public boolean watchesChildren() {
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

    @Override
    public boolean handlesPress() {
        return true;
    }

    @Override
    public boolean hasLeafMeasurer() {
        return true;
    }

    private final float[] textScratch = new float[2];

    @Override
    public boolean measureLeaf(
            Context context,
            float density,
            float fontScale,
            NativeRuntime.TextMeasurer textMeasurer,
            LeafMeasure.Input in,
            float[] outWh) {
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        int sz = LeafMeasure.rowBits(in.rowWords, NvButtonTables.Button.SIZE, 1);
        if (sz < 0 || sz >= NvButtonPolicy.BUTTON_HEIGHT_PX_COUNT) sz = 1;
        final float minH = NvButtonPolicy.buttonHeightPx(sz);
        final float padX = NvButtonPolicy.buttonHpadPx(sz);
        final float padY = NvButtonPolicy.buttonVpadPx(sz);
        final float fontSize = (in.flags & NvRuntimeAbi.LEAF_MEASURE_FONT_SIZE_EXPLICIT) != 0
                        && Float.isFinite(in.fontSize) && in.fontSize > 0f
                ? in.fontSize
                : NvButtonPolicy.buttonFontSizePx(sz);
        final int fontWeight = (in.flags & NvRuntimeAbi.LEAF_MEASURE_FONT_WEIGHT_EXPLICIT) != 0
                        && in.fontWeight > 0
                ? in.fontWeight
                : 600;
        final float expPx = LeafMeasure.clampNonNeg(in.paddingX);
        final float expPy = LeafMeasure.clampNonNeg(in.paddingY);
        final float expBw = LeafMeasure.clampNonNeg(in.borderWidth);
        final float extraPx = Math.max(0f, padX * 2f - expPx);
        final float extraPy = Math.max(0f, padY * 2f - expPy);
        final float minCw = Math.max(0f, minH - expPx - expBw * 2f);
        final float minCh = Math.max(0f, minH - expPy - expBw * 2f);
        float maxTextW = Float.POSITIVE_INFINITY;
        if (LeafMeasure.hasKnown(in.knownWidth)) {
            maxTextW = Math.max(0f, LeafMeasure.clampNonNeg(in.knownWidth) - extraPx);
        } else if (in.availWidthKind == NvRuntimeAbi.AVAIL_SPACE_DEFINITE) {
            maxTextW = Math.max(0f, LeafMeasure.clampNonNeg(in.availWidth) - extraPx);
        } else if (in.availWidthKind == NvRuntimeAbi.AVAIL_SPACE_MIN_CONTENT) {
            maxTextW = 0f;
        }
        final String label = LeafMeasure.rowStr(in.rowWords, in.textSlab, NvButtonTables.Button.LABEL);
        float textW = 0f;
        float textH = fontSize * 1.2f;
        if (!label.isEmpty() && textMeasurer != null) {
            textScratch[0] = 0f;
            textScratch[1] = 0f;
            textMeasurer.measure(label, fontSize, fontWeight, maxTextW, textScratch);
            textW = LeafMeasure.clampNonNeg(textScratch[0]);
            textH = Math.max(textH, LeafMeasure.clampNonNeg(textScratch[1]));
        }
        if (LeafMeasure.rowBits(in.rowWords, NvButtonTables.Button.LOADING, 0) != 0) {
            final float spinner = Math.max(12f, fontSize);
            textW = textW > 0f ? textW + spinner + 6f : spinner;
            textH = Math.max(textH, spinner);
        }
        final float intrinsicW = Math.max(minCw, textW + extraPx);
        final float intrinsicH = Math.max(minCh, textH + extraPy);
        outWh[0] = LeafMeasure.hasKnown(in.knownWidth) ? LeafMeasure.clampNonNeg(in.knownWidth) : intrinsicW;
        outWh[1] = LeafMeasure.hasKnown(in.knownHeight) ? LeafMeasure.clampNonNeg(in.knownHeight) : intrinsicH;
        return true;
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
            button.setGravity(Gravity.CENTER);
            button.setMaxLines(1);
            button.setEllipsize(TextUtils.TruncateAt.END);
            button.setMinWidth(0);
            button.setMinimumWidth(0);
            button.setMinHeight(0);
            button.setMinimumHeight(0);
            view = button;
        }

        final NodeState state = new NodeState(view, button, subtag, host, d);
        states.put(nodeId, state);

        view.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || state.host == null) return;
            if (hasFocus && v.isEnabled() && !state.effectiveDisabled) {
                state.host.send(r -> r.focus(nodeId, nowUs()));
            } else if (!hasFocus) {
                state.host.send(r -> r.blur(nodeId, nowUs()));
            }
        });

        if (button != null) {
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

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density) {
        st.host = host;
        st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;

        tables.bind(scene);
        st.widthDp = Math.max(0f, SceneSemantics.finite(scene.width(nodeIndex), 0f));
        st.heightDp = Math.max(0f, SceneSemantics.finite(scene.height(nodeIndex), 0f));

        final String label = scene.text(table, row, NvButtonTables.Button.LABEL);
        final int variant = table.u32(row, NvButtonTables.Button.VARIANT);
        final int size = table.u32(row, NvButtonTables.Button.SIZE);
        final boolean disabled = table.bool(row, NvButtonTables.Button.DISABLED);
        final boolean loading = table.bool(row, NvButtonTables.Button.LOADING);
        final boolean hasTint = table.isPresent(row, NvButtonTables.Button.TINT);
        final int tintRgba = hasTint ? table.color(row, NvButtonTables.Button.TINT) : 0;
        final boolean coreDisabled = SceneSemantics.disabled(scene, tables, nodeIndex);

        int visBg = 0;
        int visBorderColor = 0;
        float visBorderWidth = 0f;
        float visRadius = 0f;
        boolean hasExplicitOpacity = false;
        float visOpacity = 1f;
        if (tables.visual != null) {
            final int vr = scene.rowOf(tables.visual, nodeIndex);
            if (vr >= 0) {
                visBg = tables.visual.color(vr, NvTables.Visual.BACKGROUND);
                visBorderColor = tables.visual.color(vr, NvTables.Visual.BORDER_COLOR);
                visBorderWidth = Math.max(0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_WIDTH), 0f));
                visRadius = Math.max(0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_RADIUS), 0f));
                final float rawOp = SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f);
                if (rawOp >= 0f && rawOp < 1f) {
                    hasExplicitOpacity = true;
                    visOpacity = rawOp;
                }
            }
        }

        boolean hasExplicitColor = false;
        int explicitColor = 0;
        boolean hasExplicitFontSize = false;
        float explicitFontSize = 0f;
        boolean hasExplicitFontWeight = false;
        int explicitFontWeight = 0;
        if (tables.typography != null) {
            final int tr = scene.rowOf(tables.typography, nodeIndex);
            if (tr >= 0) {
                if (NvButtonStyle.hasExplicitTypoColor(tables.typography, tr)) {
                    hasExplicitColor = true;
                    explicitColor = tables.typography.color(tr, NvTables.Typography.COLOR);
                }
                if (NvButtonStyle.hasExplicitTypoFontSize(tables.typography, tr)) {
                    hasExplicitFontSize = true;
                    explicitFontSize = tables.typography.f32(tr, NvTables.Typography.FONT_SIZE);
                }
                if (NvButtonStyle.hasExplicitTypoFontWeight(tables.typography, tr)) {
                    hasExplicitFontWeight = true;
                    explicitFontWeight = tables.typography.u32(tr, NvTables.Typography.FONT_WEIGHT);
                }
            }
        }

        NvButtonStyle.resolve(
                resolved,
                variant,
                size,
                disabled,
                loading,
                coreDisabled,
                hasTint,
                tintRgba,
                visBg,
                visBorderColor,
                visBorderWidth,
                visRadius,
                hasExplicitOpacity,
                visOpacity,
                hasExplicitColor,
                explicitColor,
                hasExplicitFontSize,
                explicitFontSize,
                hasExplicitFontWeight,
                explicitFontWeight);

        final View view = st.view;
        st.effectiveDisabled = resolved.effectiveDisabled;
        final boolean enabled = !resolved.effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);
        if (view.isClickable() != enabled) view.setClickable(enabled);

        final boolean focusable = enabled && scene.facts().focusableAt(nodeIndex) != 0;
        applyFocusable(view, focusable);
        if (Build.VERSION.SDK_INT >= 30) {
            final CharSequence targetState = loading ? "Loading" : null;
            if (loading != st.lastLoadingState) {
                view.setStateDescription(targetState);
                st.lastLoadingState = loading;
            }
        }

        if (st.subtag == SUBTAG_CONTAINER || st.button == null) {
            // `NvViewStyle.applyBox` already painted visual box chrome; modulate disabled alpha when no explicit opacity.
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : NvButtonStyle.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final Button button = st.button;
        final String shownText = loading ? "\u2026" : label;
        final CharSequence currentText = button.getText();
        if (!shownText.contentEquals(currentText == null ? "" : currentText)) {
            button.setText(shownText);
        }
        final boolean hasA11yLabel = tables.accessibility != null
                && scene.rowOf(tables.accessibility, nodeIndex) >= 0
                && !scene.text(tables.accessibility, scene.rowOf(tables.accessibility, nodeIndex), NvTables.Accessibility.LABEL).isEmpty();
        if (!hasA11yLabel) {
            final String nextDesc = loading && !label.isEmpty() ? label : null;
            if ((nextDesc == null && st.setLoadingContentDesc)
                    || (nextDesc != null && !nextDesc.contentEquals(button.getContentDescription() == null ? "" : button.getContentDescription()))) {
                button.setContentDescription(nextDesc);
                st.setLoadingContentDesc = nextDesc != null;
            }
        }

        final int fillArgb = Rgba.toArgb(resolved.fillRgba);
        final int borderArgb = Rgba.toArgb(resolved.borderRgba);
        final int strokePx = (resolved.borderWidthDp > 0f && Rgba.a(resolved.borderRgba) > 0)
                ? Math.max(1, Math.round(resolved.borderWidthDp * density))
                : 0;
        st.resolvedRadiusDp = resolved.radiusDp;
        st.resolvedPadXDp = resolved.padXDp;
        st.resolvedPadYDp = resolved.padYDp;
        st.resolvedFontSizeDp = resolved.fontSizeDp;

        final GradientDrawable bg = st.background;
        final boolean styled = st.bgStyled && button.getBackground() == bg;
        if (!styled || st.lastFillArgb != fillArgb) {
            bg.setColor(fillArgb);
            st.lastFillArgb = fillArgb;
        }
        if (!styled || st.lastStrokePx != strokePx || st.lastBorderArgb != borderArgb) {
            bg.setStroke(strokePx, borderArgb);
            st.lastStrokePx = strokePx;
            st.lastBorderArgb = borderArgb;
        }
        st.bgStyled = true;
        if (button.getBackground() != bg) {
            button.setBackground(bg);
        }

        if (button.getAlpha() != resolved.opacity) {
            button.setAlpha(resolved.opacity);
        }

        final int fgArgb = Rgba.toArgb(resolved.fgRgba);
        if (!st.fgStyled || st.lastFgArgb != fgArgb) {
            button.setTextColor(fgArgb);
            st.lastFgArgb = fgArgb;
            st.fgStyled = true;
        }

        final int fontSizeBits = Float.floatToRawIntBits(resolved.fontSizeDp);
        if (st.lastFontSizeBits != fontSizeBits) {
            button.setTextSize(TypedValue.COMPLEX_UNIT_DIP, resolved.fontSizeDp);
            st.lastFontSizeBits = fontSizeBits;
        }

        if (st.lastFontWeight != resolved.fontWeight) {
            button.setTypeface(resolveTypeface(resolved.fontWeight));
            st.lastFontWeight = resolved.fontWeight;
        }

        applyGeometryClamp(st);
    }

    private static void applyGeometryClamp(NodeState st) {
        final Button button = st.button;
        if (button == null) return;
        final float d = st.density;
        final float maxRadiusDp = (st.widthDp > 0f && st.heightDp > 0f)
                ? Math.min(st.widthDp, st.heightDp) * 0.5f
                : st.resolvedRadiusDp;
        final float radiusPx = Math.min(st.resolvedRadiusDp, maxRadiusDp) * d;
        final int radiusBits = Float.floatToRawIntBits(radiusPx);
        if (st.lastRadiusBits != radiusBits) {
            st.background.setCornerRadius(radiusPx);
            st.lastRadiusBits = radiusBits;
        }

        final float effPadXDp = st.widthDp > 0f
                ? Math.min(st.resolvedPadXDp, Math.max(0f, st.widthDp * 0.25f))
                : st.resolvedPadXDp;
        final float effPadYDp = st.heightDp > 0f
                ? Math.min(st.resolvedPadYDp, Math.max(0f, (st.heightDp - st.resolvedFontSizeDp) * 0.25f))
                : st.resolvedPadYDp;
        final int padXPx = Math.round(effPadXDp * d);
        final int padYPx = Math.round(effPadYDp * d);
        if (st.lastPadXPx != padXPx || st.lastPadYPx != padYPx) {
            button.setPadding(padXPx, padYPx, padXPx, padYPx);
            st.lastPadXPx = padXPx;
            st.lastPadYPx = padYPx;
        }
    }

    static void applyFocusable(View view, boolean focusable) {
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

    private static Typeface resolveTypeface(int weight) {
        final int clamped = Math.max(1, Math.min(1000, weight));
        if (Build.VERSION.SDK_INT >= 28) {
            return Typeface.create(Typeface.DEFAULT, clamped, false);
        }
        return clamped >= 600 ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT;
    }

    private static float sanitizeDensity(float density) {
        return Float.isFinite(density) && density > 0f ? density : 1f;
    }

    private static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    private static final class NodeState {
        final View view;
        final Button button;
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        View.OnLayoutChangeListener layoutListener;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedRadiusDp;
        float resolvedPadXDp;
        float resolvedPadYDp;
        float resolvedFontSizeDp;
        boolean effectiveDisabled;
        boolean lastLoadingState;
        boolean setLoadingContentDesc;
        boolean bgStyled;
        boolean fgStyled;
        int lastFillArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits = -1;
        int lastFgArgb;
        int lastFontSizeBits;
        int lastFontWeight = -1;
        int lastPadXPx = -1;
        int lastPadYPx = -1;

        NodeState(View view, Button button, int subtag, FrameHost host, float density) {
            this.view = view;
            this.button = button;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void detach() {
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
            if (button != null && layoutListener != null) {
                button.removeOnLayoutChangeListener(layoutListener);
                layoutListener = null;
            }
        }
    }
}
