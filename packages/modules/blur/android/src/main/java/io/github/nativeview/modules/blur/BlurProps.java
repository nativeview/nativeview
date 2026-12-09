package io.github.nativeview.modules.blur;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.blur.generated.NvBlurTables;
import io.github.nativeview.modules.blur.generated.NvBlurTables.Values.BlurMaterial;

/**
 * Pure-Java {@code nv.blur_surface} prop decoding, material sigma mapping, and sanitization
 * matching Rust {@code nativeview-blur} and C++20 {@code nv::blur_cxx}.
 */
public final class BlurProps {
    public final int material;
    public final float intensity;
    public final boolean hasTint;
    public final int tintRgba;
    public final float borderRadiusDp;
    public final boolean continuousCorners;
    public final float opacity;
    public final boolean visible;

    public BlurProps(
            int material,
            float intensity,
            boolean hasTint,
            int tintRgba,
            float borderRadiusDp,
            boolean continuousCorners,
            float opacity,
            boolean visible) {
        this.material = decodeMaterial(material);
        this.intensity = sanitizeIntensity(intensity);
        this.hasTint = hasTint;
        this.tintRgba = hasTint ? tintRgba : 0;
        this.borderRadiusDp = Float.isFinite(borderRadiusDp) && borderRadiusDp > 0f ? borderRadiusDp : 0f;
        this.continuousCorners = continuousCorners;
        this.opacity = sanitizeOpacity(opacity);
        this.visible = visible;
    }

    /** Decodes a wire {@code BlurMaterial} discriminant, defaulting unknown values to {@code REGULAR}. */
    public static int decodeMaterial(int raw) {
        switch (raw) {
            case BlurMaterial.ULTRA_THIN:
            case BlurMaterial.THIN:
            case BlurMaterial.REGULAR:
            case BlurMaterial.THICK:
            case BlurMaterial.CHROME:
            case BlurMaterial.SYSTEM_MATERIAL:
                return raw;
            default:
                return BlurMaterial.REGULAR;
        }
    }

    /** Base logical blur radius / Gaussian sigma in dp matching {@code BlurMaterial::css_blur_px()}. */
    public static float baseBlurRadiusDp(int material) {
        switch (material) {
            case BlurMaterial.ULTRA_THIN:
                return 6.0f;
            case BlurMaterial.THIN:
                return 10.0f;
            case BlurMaterial.REGULAR:
                return 16.0f;
            case BlurMaterial.THICK:
                return 24.0f;
            case BlurMaterial.CHROME:
                return 20.0f;
            case BlurMaterial.SYSTEM_MATERIAL:
                return 18.0f;
            default:
                return 16.0f;
        }
    }

    /** Clamps {@code intensity} into {@code [0, 1]}, defaulting non-finite values to {@code 1.0}. */
    public static float sanitizeIntensity(float intensity) {
        if (!Float.isFinite(intensity)) return 1.0f;
        if (intensity < 0.0f) return 0.0f;
        if (intensity > 1.0f) return 1.0f;
        return intensity;
    }

    /** Clamps {@code opacity} into {@code [0, 1]}, defaulting non-finite values to {@code 1.0}. */
    public static float sanitizeOpacity(float opacity) {
        if (!Float.isFinite(opacity)) return 1.0f;
        if (opacity < 0.0f) return 0.0f;
        if (opacity > 1.0f) return 1.0f;
        return opacity;
    }

    /** Resolves effective logical blur radius in dp for {@code material} and {@code intensity}. */
    public static float blurRadiusDp(int material, float intensity) {
        return Math.max(0.0f, baseBlurRadiusDp(decodeMaterial(material)) * sanitizeIntensity(intensity));
    }

    /** Clamps corner radius into {@code [0, 0.5 * min(width, height)]}. */
    public static float clampCornerRadius(float radius, float width, float height) {
        if (!Float.isFinite(radius) || radius <= 0.0f
                || !Float.isFinite(width) || !Float.isFinite(height)
                || width <= 0.0f || height <= 0.0f) {
            return 0.0f;
        }
        return Math.min(radius, 0.5f * Math.min(width, height));
    }

    /** Packs RGBA8888 ({@code r | g<<8 | b<<16 | a<<24}). */
    public static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    /** Translucent neutral frost plate color for blurred surfaces and API < 31 tint fallback. */
    public static int materialFrostTintRgba(int material, float intensity) {
        final float k = sanitizeIntensity(intensity);
        if (k <= 0.0f) return 0;
        final float baseAlpha;
        switch (decodeMaterial(material)) {
            case BlurMaterial.ULTRA_THIN:
                baseAlpha = 0.12f;
                break;
            case BlurMaterial.THIN:
                baseAlpha = 0.16f;
                break;
            case BlurMaterial.THICK:
                baseAlpha = 0.30f;
                break;
            case BlurMaterial.CHROME:
                baseAlpha = 0.26f;
                break;
            case BlurMaterial.SYSTEM_MATERIAL:
                baseAlpha = 0.24f;
                break;
            case BlurMaterial.REGULAR:
            default:
                baseAlpha = 0.22f;
                break;
        }
        final int a = Math.max(0, Math.min(255, Math.round(baseAlpha * k * 255.0f)));
        return packRgba(255, 255, 255, a);
    }

    /** Returns the effective logical blur radius in dp. */
    public float blurRadiusDp() {
        return blurRadiusDp(material, intensity);
    }

    /** Returns {@code tintRgba} when present with non-zero alpha, otherwise {@code 0}. */
    public int effectiveTintRgba() {
        return (hasTint && ((tintRgba >>> 24) & 0xFF) > 0) ? tintRgba : 0;
    }

    /** True when this surface should draw a blur backdrop or tint overlay. */
    public boolean hasEffect() {
        return visible && opacity > 0.001f && (blurRadiusDp() > 0.0f || effectiveTintRgba() != 0);
    }

    /** Reads {@code nv.blur_surface} merged with {@code nv.visual} corner/visibility properties. */
    public static BlurProps read(SceneReader scene, TableReader blurTable, int nodeIndex, int row) {
        final int material = blurTable.u32(row, NvBlurTables.BlurSurface.MATERIAL);
        final float intensity = blurTable.f32(row, NvBlurTables.BlurSurface.INTENSITY);
        final boolean hasTint = blurTable.isPresent(row, NvBlurTables.BlurSurface.TINT);
        final int tintRgba = hasTint ? blurTable.color(row, NvBlurTables.BlurSurface.TINT) : 0;

        float borderRadiusDp = 0.0f;
        boolean continuousCorners = false;
        float opacity = 1.0f;
        boolean visible = true;

        final TableReader visual = scene.findTable(NvTables.Visual.KEY);
        if (visual != null) {
            final int vRow = scene.rowOf(visual, nodeIndex);
            if (vRow >= 0) {
                final float r = visual.f32(vRow, NvTables.Visual.BORDER_RADIUS);
                borderRadiusDp = Float.isFinite(r) && r > 0.0f ? r : 0.0f;
                continuousCorners =
                        visual.u32(vRow, NvTables.Visual.CORNER_CURVE) == NvTables.Values.CornerCurve.CONTINUOUS;
                opacity = sanitizeOpacity(visual.f32(vRow, NvTables.Visual.OPACITY));
                visible = visual.u32(vRow, NvTables.Visual.VISIBILITY) != NvTables.Values.Visibility.HIDDEN;
            }
        }

        return new BlurProps(material, intensity, hasTint, tintRgba, borderRadiusDp, continuousCorners, opacity, visible);
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof BlurProps)) return false;
        final BlurProps that = (BlurProps) o;
        return material == that.material
                && Float.floatToRawIntBits(intensity) == Float.floatToRawIntBits(that.intensity)
                && hasTint == that.hasTint
                && tintRgba == that.tintRgba
                && Float.floatToRawIntBits(borderRadiusDp) == Float.floatToRawIntBits(that.borderRadiusDp)
                && continuousCorners == that.continuousCorners
                && Float.floatToRawIntBits(opacity) == Float.floatToRawIntBits(that.opacity)
                && visible == that.visible;
    }

    @Override
    public int hashCode() {
        int h = material;
        h = 31 * h + Float.floatToRawIntBits(intensity);
        h = 31 * h + (hasTint ? 1 : 0);
        h = 31 * h + tintRgba;
        h = 31 * h + Float.floatToRawIntBits(borderRadiusDp);
        h = 31 * h + (continuousCorners ? 1 : 0);
        h = 31 * h + Float.floatToRawIntBits(opacity);
        h = 31 * h + (visible ? 1 : 0);
        return h;
    }
}
