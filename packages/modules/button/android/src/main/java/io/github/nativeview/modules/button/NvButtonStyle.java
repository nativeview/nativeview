package io.github.nativeview.modules.button;

import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.button.generated.NvButtonPolicy;
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonSize;
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonVariant;

/**
 * Pure Java resolved button style derived from single-source {@link NvButtonPolicy} combined with
 * {@code nv.button} ({@code variant}, {@code size}, {@code tint}, {@code disabled}, {@code loading})
 * and explicit {@code nv.visual} / {@code nv.typography} overrides. Shared by Android Views and
 * Jetpack Compose leaves.
 */
public final class NvButtonStyle {
    public static final int DEFAULT_FONT_WEIGHT = 600;
    public static final float DISABLED_OPACITY = 0.5f;

    public int fillRgba;
    public int fgRgba;
    public int borderRgba;
    public float borderWidthDp;
    public float radiusDp;
    public float fontSizeDp;
    public int fontWeight;
    public float minHeightDp;
    public float padXDp;
    public float padYDp;
    public float opacity;
    public boolean effectiveDisabled;

    /** Clamps a wire {@code ButtonVariant} discriminant to a valid policy index. */
    public static int clampVariant(int variant) {
        if (variant >= 0 && variant < NvButtonPolicy.BUTTON_VARIANT_FILL_RGBA_COUNT) {
            return variant;
        }
        return ButtonVariant.PRIMARY;
    }

    /** Clamps a wire {@code ButtonSize} discriminant to a valid policy index. */
    public static int clampSize(int size) {
        if (size >= 0 && size < NvButtonPolicy.BUTTON_HEIGHT_PX_COUNT) {
            return size;
        }
        return ButtonSize.MD;
    }

    /**
     * Resolves button geometry, colors, typography, and opacity into {@code out} without allocating,
     * using the light or ({@code dark}) dark {@code BUTTON_POLICY} palette.
     */
    public static NvButtonStyle resolve(
            NvButtonStyle out,
            int variant,
            int size,
            boolean disabled,
            boolean loading,
            boolean coreDisabled,
            boolean hasTint,
            int tintRgba,
            int visBackgroundRgba,
            int visBorderColorRgba,
            float visBorderWidthDp,
            float visRadiusDp,
            boolean hasExplicitOpacity,
            float visOpacity,
            boolean hasExplicitColor,
            int explicitColorRgba,
            boolean hasExplicitFontSize,
            float explicitFontSizeDp,
            boolean hasExplicitFontWeight,
            int explicitFontWeight,
            boolean dark) {
        final int v = clampVariant(variant);
        final int s = clampSize(size);
        final boolean blocked = disabled || loading || coreDisabled;

        final int policyFill = (int) (dark
                ? NvButtonPolicy.buttonVariantFillDarkRgba(v)
                : NvButtonPolicy.buttonVariantFillRgba(v));
        final int policyFg = (int) (dark
                ? NvButtonPolicy.buttonVariantFgDarkRgba(v)
                : NvButtonPolicy.buttonVariantFgRgba(v));
        final int policyBorder = (int) (dark
                ? NvButtonPolicy.buttonVariantBorderDarkRgba(v)
                : NvButtonPolicy.buttonVariantBorderRgba(v));

        final int defaultFill = (v == ButtonVariant.PRIMARY && hasTint) ? tintRgba : policyFill;
        final int fill = Rgba.a(visBackgroundRgba) > 0 ? visBackgroundRgba : defaultFill;

        final int defaultBorder =
                ((v == ButtonVariant.OUTLINE || v == ButtonVariant.SECONDARY) && hasTint)
                        ? tintRgba
                        : policyBorder;
        final float borderWidth =
                (Float.isFinite(visBorderWidthDp) && visBorderWidthDp > 0f)
                        ? visBorderWidthDp
                        : (Rgba.a(defaultBorder) > 0 ? (float) NvButtonPolicy.BUTTON_BORDER_PX : 0f);
        final int border = Rgba.a(visBorderColorRgba) > 0 ? visBorderColorRgba : defaultBorder;

        final float radius =
                (Float.isFinite(visRadiusDp) && visRadiusDp > 0f)
                        ? visRadiusDp
                        : (float) NvButtonPolicy.BUTTON_RADIUS_PX;

        final int defaultFg =
                ((v == ButtonVariant.GHOST || v == ButtonVariant.OUTLINE) && hasTint)
                        ? tintRgba
                        : policyFg;
        final int fg = hasExplicitColor ? explicitColorRgba : defaultFg;

        final float fontSize =
                (hasExplicitFontSize && Float.isFinite(explicitFontSizeDp) && explicitFontSizeDp > 0f)
                        ? explicitFontSizeDp
                        : (float) NvButtonPolicy.buttonFontSizePx(s);
        final int fontWeight =
                (hasExplicitFontWeight && explicitFontWeight > 0)
                        ? explicitFontWeight
                        : DEFAULT_FONT_WEIGHT;

        final float opacity =
                (hasExplicitOpacity && Float.isFinite(visOpacity) && visOpacity >= 0f && visOpacity < 1f)
                        ? visOpacity
                        : (blocked ? DISABLED_OPACITY : 1f);

        out.fillRgba = fill;
        out.fgRgba = fg;
        out.borderRgba = border;
        out.borderWidthDp = borderWidth;
        out.radiusDp = radius;
        out.fontSizeDp = fontSize;
        out.fontWeight = fontWeight;
        out.minHeightDp = (float) NvButtonPolicy.buttonHeightPx(s);
        out.padXDp = (float) NvButtonPolicy.buttonHpadPx(s);
        out.padYDp = (float) NvButtonPolicy.buttonVpadPx(s);
        out.opacity = opacity;
        out.effectiveDisabled = blocked;
        return out;
    }

    /** Returns {@code true} when {@code nodeIndex} has at least one non-{@code display:none} child. */
    public static boolean hasVisualChildren(SceneReader scene, int nodeIndex) {
        if (scene == null || nodeIndex <= 0) return false;
        final int count = scene.childCount(nodeIndex);
        for (int k = 0; k < count; k++) {
            final int child = scene.resolve(scene.childId(nodeIndex, k));
            if (child > 0 && !SceneSemantics.displayNone(scene, child)) {
                return true;
            }
        }
        return false;
    }

    /** Reads node {@code nodeIndex}'s own explicit {@code nv.typography} color override if set. */
    public static boolean hasExplicitTypoColor(TableReader typo, int row) {
        return typo != null && row >= 0
                && (typo.explicitMask(row) & NvTables.Typography.COLOR.explicitMask()) != 0;
    }

    /** Reads node {@code nodeIndex}'s own explicit {@code nv.typography} font size override if set. */
    public static boolean hasExplicitTypoFontSize(TableReader typo, int row) {
        return typo != null && row >= 0
                && (typo.explicitMask(row) & NvTables.Typography.FONT_SIZE.explicitMask()) != 0;
    }

    /** Reads node {@code nodeIndex}'s own explicit {@code nv.typography} font weight override if set. */
    public static boolean hasExplicitTypoFontWeight(TableReader typo, int row) {
        return typo != null && row >= 0
                && (typo.explicitMask(row) & NvTables.Typography.FONT_WEIGHT.explicitMask()) != 0;
    }
}
