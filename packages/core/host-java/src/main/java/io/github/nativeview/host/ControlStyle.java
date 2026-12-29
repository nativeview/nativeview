package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

/**
 * Pure-Java scene visual and typography metadata shared by native control leaves across Android
 * Views and Jetpack Compose: visual-child deferral, explicit box/typography flags, inherited
 * {@code color_scheme}, and foreground text/glyph color resolution.
 */
public final class ControlStyle {
    public static final ControlStyle DEFAULT = new ControlStyle(
            false, false, false, false, false, false, NvTables.Values.ColorSchemeHint.AUTO);

    public final boolean hasVisualChildren;
    public final boolean hasExplicitOpacity;
    public final boolean hasExplicitZeroRadius;
    public final boolean hasExplicitTextColor;
    public final boolean hasExplicitFontSize;
    public final boolean hasExplicitFontWeight;
    public final int colorScheme;

    public ControlStyle(
            boolean hasVisualChildren,
            boolean hasExplicitOpacity,
            boolean hasExplicitZeroRadius,
            boolean hasExplicitTextColor,
            boolean hasExplicitFontSize,
            boolean hasExplicitFontWeight,
            int colorScheme) {
        this.hasVisualChildren = hasVisualChildren;
        this.hasExplicitOpacity = hasExplicitOpacity;
        this.hasExplicitZeroRadius = hasExplicitZeroRadius;
        this.hasExplicitTextColor = hasExplicitTextColor;
        this.hasExplicitFontSize = hasExplicitFontSize;
        this.hasExplicitFontWeight = hasExplicitFontWeight;
        this.colorScheme = colorScheme;
    }

    /** Captures shared control visual/typography flags and inherited {@code color_scheme} for {@code nodeIndex}. */
    public static ControlStyle read(SceneReader scene, int nodeIndex) {
        if (scene == null || nodeIndex <= 0) return DEFAULT;
        final boolean hasVisual = SceneSemantics.hasVisualChildren(
                scene, nodeIndex, scene.findTable(NvTables.Layout.KEY));
        boolean hasExplicitOpacity = false;
        boolean hasExplicitZeroRadius = false;
        final TableReader visual = scene.findTable(NvTables.Visual.KEY);
        if (visual != null) {
            final int vr = scene.rowOf(visual, nodeIndex);
            if (vr >= 0) {
                final int bg = visual.color(vr, NvTables.Visual.BACKGROUND);
                final float bw = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.BORDER_WIDTH), 0f);
                final float rawOp = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.OPACITY), 1f);
                hasExplicitOpacity = Math.max(0f, Math.min(1f, rawOp)) < 1f;
                hasExplicitZeroRadius = SceneSemantics.isExplicitZeroRadius(
                        visual, vr, Rgba.a(bg) > 0, bw > 0f, hasExplicitOpacity);
            }
        }
        boolean hasExplicitTextColor = false;
        boolean hasExplicitFontSize = false;
        boolean hasExplicitFontWeight = false;
        final TableReader typo = scene.findTable(NvTables.Typography.KEY);
        if (typo != null) {
            final int tr = scene.rowOf(typo, nodeIndex);
            if (tr >= 0) {
                hasExplicitTextColor = typo.isExplicit(tr, NvTables.Typography.COLOR);
                hasExplicitFontSize = typo.isExplicit(tr, NvTables.Typography.FONT_SIZE);
                hasExplicitFontWeight = typo.isExplicit(tr, NvTables.Typography.FONT_WEIGHT);
            }
        }
        final int colorScheme = SceneSemantics.effectiveColorScheme(scene, visual, nodeIndex);
        return new ControlStyle(
                hasVisual, hasExplicitOpacity, hasExplicitZeroRadius,
                hasExplicitTextColor, hasExplicitFontSize, hasExplicitFontWeight, colorScheme);
    }

    /**
     * Resolves a control's foreground RGBA color: explicit own {@code Typography.color} when opaque,
     * else inherited {@code Typography.color} when the control paints an explicit background, else
     * {@code fallbackRgba}.
     */
    public static int resolveForegroundRgba(
            SceneReader scene, TableReader typography, int nodeIndex, boolean hasExplicitBg, int fallbackRgba) {
        if (typography != null) {
            final int tr = scene.rowOf(typography, nodeIndex);
            if (tr >= 0 && typography.isExplicit(tr, NvTables.Typography.COLOR)) {
                final int c = typography.color(tr, NvTables.Typography.COLOR);
                if (Rgba.a(c) > 0) return c;
            }
            if (hasExplicitBg) {
                final int inherited = SceneSemantics.resolveInheritedColor(scene, typography, nodeIndex);
                if (inherited != SceneSemantics.DEFAULT_COLOR && Rgba.a(inherited) > 0) return inherited;
            }
        }
        return fallbackRgba;
    }

    /** Resolves {@link #resolveForegroundRgba} converted to Android/Compose {@code ARGB8888}. */
    public static int resolveForegroundArgb(
            SceneReader scene, TableReader typography, int nodeIndex, boolean hasExplicitBg, int fallbackRgba) {
        return Rgba.toArgb(resolveForegroundRgba(scene, typography, nodeIndex, hasExplicitBg, fallbackRgba));
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof ControlStyle)) return false;
        final ControlStyle that = (ControlStyle) o;
        return hasVisualChildren == that.hasVisualChildren
                && hasExplicitOpacity == that.hasExplicitOpacity
                && hasExplicitZeroRadius == that.hasExplicitZeroRadius
                && hasExplicitTextColor == that.hasExplicitTextColor
                && hasExplicitFontSize == that.hasExplicitFontSize
                && hasExplicitFontWeight == that.hasExplicitFontWeight
                && colorScheme == that.colorScheme;
    }

    @Override
    public int hashCode() {
        int h = colorScheme;
        h = 31 * h + (hasVisualChildren ? 1 : 0);
        h = 31 * h + (hasExplicitOpacity ? 1 : 0);
        h = 31 * h + (hasExplicitZeroRadius ? 1 : 0);
        h = 31 * h + (hasExplicitTextColor ? 1 : 0);
        h = 31 * h + (hasExplicitFontSize ? 1 : 0);
        h = 31 * h + (hasExplicitFontWeight ? 1 : 0);
        return h;
    }
}
