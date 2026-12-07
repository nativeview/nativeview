package io.github.nativeview.modules.button;

import android.content.Context;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.button.generated.NvButtonTables;

import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.button}: mounts a
 * real {@link android.widget.Button}, resolves variant/size/tint chrome from generated
 * {@code NvButtonPolicy} merged with explicit {@code nv.visual} and {@code nv.typography}
 * overrides via a reused {@link GradientDrawable}, honors {@code disabled || loading}, and wires
 * clicks to press dispatch.
 */
public final class NvButtonAndroidComponent implements NvAndroidNativeViewComponent {
    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private final NvButtonStyle resolved = new NvButtonStyle();

    @Override
    public Key64 tableKey() {
        return NvButtonTables.Button.KEY;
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
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final Button button = new Button(context);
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

        final NodeState state = new NodeState(button, host, sanitizeDensity(density));
        states.put(nodeId, state);

        // Fallback press listener when `nv.interaction` does not carry PRESS (`NvSceneRenderer.bindPress`
        // replaces this with its overlay-aware press listener whenever `pressable` is true).
        button.setOnClickListener(v -> {
            if (!v.isEnabled() || state.effectiveDisabled || state.host == null) return;
            final float cx = state.widthDp > 0f ? state.widthDp * 0.5f : v.getWidth() / (2f * state.density);
            final float cy = state.heightDp > 0f ? state.heightDp * 0.5f : v.getHeight() / (2f * state.density);
            state.host.send(r -> r.press(nodeId, nowUs(), cx, cy));
        });

        applyRow(state, nodeId, scene, table, host, state.density);
        return button;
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
        if (state == null || state.button != view) return;
        applyRow(state, nodeId, scene, table, host, sanitizeDensity(density));
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState state = states.remove(nodeId);
        if (state != null) {
            state.button.setOnClickListener(null);
        } else if (view != null) {
            view.setOnClickListener(null);
        }
    }

    @Override
    public void clear() {
        for (NodeState state : states.values()) {
            state.button.setOnClickListener(null);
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

        final Button button = st.button;
        st.effectiveDisabled = resolved.effectiveDisabled;

        final CharSequence currentText = button.getText();
        if (!label.contentEquals(currentText == null ? "" : currentText)) {
            button.setText(label);
        }

        final boolean enabled = !resolved.effectiveDisabled;
        if (button.isEnabled() != enabled) {
            button.setEnabled(enabled);
        }
        if (button.isClickable() != enabled) {
            button.setClickable(enabled);
        }

        final int fillArgb = Rgba.toArgb(resolved.fillRgba);
        final int borderArgb = Rgba.toArgb(resolved.borderRgba);
        final int strokePx = (resolved.borderWidthDp > 0f && Rgba.a(resolved.borderRgba) > 0)
                ? Math.max(1, Math.round(resolved.borderWidthDp * density))
                : 0;
        final float maxRadiusDp = (st.widthDp > 0f && st.heightDp > 0f)
                ? Math.min(st.widthDp, st.heightDp) * 0.5f
                : resolved.radiusDp;
        final float radiusPx = Math.min(resolved.radiusDp, maxRadiusDp) * density;
        final int radiusBits = Float.floatToRawIntBits(radiusPx);

        final GradientDrawable bg = st.background;
        final boolean styled = st.bgStyled && button.getBackground() == bg;
        if (!styled || st.lastFillArgb != fillArgb) {
            bg.setColor(fillArgb);
            st.lastFillArgb = fillArgb;
        }
        if (!styled || st.lastRadiusBits != radiusBits) {
            bg.setCornerRadius(radiusPx);
            st.lastRadiusBits = radiusBits;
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

        final int padXPx = Math.round(resolved.padXDp * density);
        final float effPadYDp = st.heightDp > 0f
                ? Math.min(resolved.padYDp, Math.max(0f, (st.heightDp - resolved.fontSizeDp) * 0.25f))
                : resolved.padYDp;
        final int padYPx = Math.round(effPadYDp * density);
        if (st.lastPadXPx != padXPx || st.lastPadYPx != padYPx) {
            button.setPadding(padXPx, padYPx, padXPx, padYPx);
            st.lastPadXPx = padXPx;
            st.lastPadYPx = padYPx;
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
        final Button button;
        final GradientDrawable background = new GradientDrawable();
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        boolean effectiveDisabled;
        boolean bgStyled;
        boolean fgStyled;
        int lastFillArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits;
        int lastFgArgb;
        int lastFontSizeBits;
        int lastFontWeight = -1;
        int lastPadXPx = -1;
        int lastPadYPx = -1;

        NodeState(Button button, FrameHost host, float density) {
            this.button = button;
            this.host = host;
            this.density = density;
        }
    }
}
