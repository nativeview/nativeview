package io.github.nativeview.modules.glass;

import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.glass.generated.NvGlassOpticsPolicy;
import io.github.nativeview.modules.glass.generated.NvGlassPolicy;
import io.github.nativeview.modules.glass.generated.NvGlassTables;

/**
 * Single-source decoded {@code nv.glass} properties and optical parameters shared by Android Views
 * and Jetpack Compose, driven by generated {@link NvGlassTables} and {@link NvGlassPolicy}.
 */
public final class GlassProps {
    public final int variant;
    public final int flags;
    public final boolean hasTint;
    public final int tintRgba;
    public final float refraction;
    public final float specular;
    public final float cornerRadiusDp;
    public final int mergeGroup;
    public final float mergeSpacingDp;
    public final boolean continuousCorners;
    public final float opacity;
    public final boolean visible;

    public GlassProps(
            int variant,
            int flags,
            boolean hasTint,
            int tintRgba,
            float refraction,
            float specular,
            float cornerRadiusDp,
            int mergeGroup,
            float mergeSpacingDp,
            boolean continuousCorners,
            float opacity,
            boolean visible) {
        this.variant = sanitizeVariant(variant);
        this.flags = flags;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
        this.refraction = refraction;
        this.specular = specular;
        this.cornerRadiusDp = Float.isFinite(cornerRadiusDp) && cornerRadiusDp > 0f ? cornerRadiusDp : 0f;
        this.mergeGroup = mergeGroup;
        this.mergeSpacingDp = sanitizeSpacing(mergeSpacingDp);
        this.continuousCorners = continuousCorners || (flags & NvGlassPolicy.GLASS_FLAG_CONTINUOUS_CORNERS) != 0;
        this.opacity = Float.isFinite(opacity) ? Math.max(0f, Math.min(1f, opacity)) : 1f;
        this.visible = visible;
    }

    public static int sanitizeVariant(int raw) {
        if (raw >= NvGlassTables.Values.GlassVariant.REGULAR
                && raw <= NvGlassTables.Values.GlassVariant.CONTAINER) {
            return raw;
        }
        return NvGlassTables.Values.GlassVariant.REGULAR;
    }

    public static float sanitizeSpacing(float raw) {
        if (!Float.isFinite(raw) || raw < 0f) return NvGlassPolicy.GLASS_DEFAULT_MERGE_SPACING_PX;
        return Math.min(raw, NvGlassPolicy.GLASS_MAX_MERGE_SPACING_PX);
    }

    public static float sanitizeUnit(float raw, float def) {
        if (!Float.isFinite(raw) || raw < 0f) return def;
        return Math.min(1f, raw);
    }

    public static float clampCornerRadius(float radiusPx, float width, float height) {
        if (!Float.isFinite(radiusPx) || radiusPx <= 0f || width <= 0f || height <= 0f) return 0f;
        return Math.min(radiusPx, 0.5f * Math.min(width, height));
    }

    public boolean isContainer() {
        return variant == NvGlassTables.Values.GlassVariant.CONTAINER;
    }

    public boolean isInteractive() {
        return (flags & NvGlassPolicy.GLASS_FLAG_INTERACTIVE) != 0;
    }

    public float blurSigmaDp() {
        switch (variant) {
            case NvGlassTables.Values.GlassVariant.CLEAR:
                return NvGlassOpticsPolicy.GLASS_CLEAR_BLUR_PX;
            case NvGlassTables.Values.GlassVariant.TINTED:
                return NvGlassOpticsPolicy.GLASS_TINTED_BLUR_PX;
            case NvGlassTables.Values.GlassVariant.CONTAINER:
                return 0f;
            default:
                return NvGlassOpticsPolicy.GLASS_REGULAR_BLUR_PX;
        }
    }

    public float saturation() {
        switch (variant) {
            case NvGlassTables.Values.GlassVariant.CLEAR:
                return NvGlassOpticsPolicy.GLASS_CLEAR_SATURATION_PCT / 100f;
            case NvGlassTables.Values.GlassVariant.TINTED:
                return NvGlassOpticsPolicy.GLASS_TINTED_SATURATION_PCT / 100f;
            case NvGlassTables.Values.GlassVariant.CONTAINER:
                return 1f;
            default:
                return NvGlassOpticsPolicy.GLASS_REGULAR_SATURATION_PCT / 100f;
        }
    }

    public float resolvedRefraction() {
        if (isContainer()) return 0f;
        float def = NvGlassOpticsPolicy.GLASS_REGULAR_REFRACTION_PCT / 100f;
        if (variant == NvGlassTables.Values.GlassVariant.CLEAR) {
            def = NvGlassOpticsPolicy.GLASS_CLEAR_REFRACTION_PCT / 100f;
        } else if (variant == NvGlassTables.Values.GlassVariant.TINTED) {
            def = NvGlassOpticsPolicy.GLASS_TINTED_REFRACTION_PCT / 100f;
        }
        return sanitizeUnit(refraction, def);
    }

    public float displacementDp() {
        return resolvedRefraction() * NvGlassOpticsPolicy.GLASS_MAX_DISPLACEMENT_PX;
    }

    public float resolvedSpecular() {
        if (isContainer()) return 0f;
        float def = NvGlassOpticsPolicy.GLASS_REGULAR_SPECULAR_PCT / 100f;
        if (variant == NvGlassTables.Values.GlassVariant.CLEAR) {
            def = NvGlassOpticsPolicy.GLASS_CLEAR_SPECULAR_PCT / 100f;
        } else if (variant == NvGlassTables.Values.GlassVariant.TINTED) {
            def = NvGlassOpticsPolicy.GLASS_TINTED_SPECULAR_PCT / 100f;
        }
        float s = sanitizeUnit(specular, def);
        return isInteractive() ? Math.min(1f, s + 0.10f) : s;
    }

    public float baseTintAlpha() {
        switch (variant) {
            case NvGlassTables.Values.GlassVariant.CLEAR: return 0.06f;
            case NvGlassTables.Values.GlassVariant.TINTED: return 0.26f;
            case NvGlassTables.Values.GlassVariant.CONTAINER: return 0f;
            default: return 0.14f;
        }
    }

    public int effectiveTintRgba() {
        if (hasTint && ((tintRgba >>> 24) & 0xFF) > 0) return tintRgba;
        if (variant == NvGlassTables.Values.GlassVariant.TINTED) return 0x40F9F5F1;
        return 0;
    }

    public boolean hasEffect() {
        return visible && opacity > 0.001f && !isContainer();
    }

    public static Builder builder() {
        return new Builder();
    }

    public static GlassProps regular() {
        return new Builder().variant(NvGlassTables.Values.GlassVariant.REGULAR).build();
    }

    public static GlassProps clear() {
        return new Builder().variant(NvGlassTables.Values.GlassVariant.CLEAR).build();
    }

    public static GlassProps tinted(int tintRgba) {
        return new Builder()
                .variant(NvGlassTables.Values.GlassVariant.TINTED)
                .tintRgba(tintRgba)
                .build();
    }

    public static GlassProps container(float mergeSpacingDp) {
        return new Builder()
                .variant(NvGlassTables.Values.GlassVariant.CONTAINER)
                .mergeSpacingDp(mergeSpacingDp)
                .build();
    }

    public static final class Builder {
        private int variant = NvGlassTables.Values.GlassVariant.REGULAR;
        private int flags = 0;
        private boolean hasTint = false;
        private int tintRgba = 0;
        private float refraction = -1f;
        private float specular = -1f;
        private float cornerRadiusDp = 16f;
        private int mergeGroup = 0;
        private float mergeSpacingDp = NvGlassPolicy.GLASS_DEFAULT_MERGE_SPACING_PX;
        private boolean continuousCorners = true;
        private float opacity = 1f;
        private boolean visible = true;

        public Builder variant(int variant) { this.variant = variant; return this; }
        public Builder flags(int flags) { this.flags = flags; return this; }
        public Builder interactive(boolean enabled) {
            if (enabled) this.flags |= NvGlassPolicy.GLASS_FLAG_INTERACTIVE;
            else this.flags &= ~NvGlassPolicy.GLASS_FLAG_INTERACTIVE;
            return this;
        }
        public Builder continuousCorners(boolean enabled) {
            this.continuousCorners = enabled;
            if (enabled) this.flags |= NvGlassPolicy.GLASS_FLAG_CONTINUOUS_CORNERS;
            else this.flags &= ~NvGlassPolicy.GLASS_FLAG_CONTINUOUS_CORNERS;
            return this;
        }
        public Builder tintRgba(int rgba) { this.hasTint = true; this.tintRgba = rgba; return this; }
        public Builder clearTint() { this.hasTint = false; this.tintRgba = 0; return this; }
        public Builder refraction(float refraction) { this.refraction = refraction; return this; }
        public Builder specular(float specular) { this.specular = specular; return this; }
        public Builder cornerRadiusDp(float dp) { this.cornerRadiusDp = dp; return this; }
        public Builder mergeGroup(int group) { this.mergeGroup = group; return this; }
        public Builder mergeSpacingDp(float dp) { this.mergeSpacingDp = dp; return this; }
        public Builder opacity(float opacity) { this.opacity = opacity; return this; }
        public Builder visible(boolean visible) { this.visible = visible; return this; }

        public GlassProps build() {
            return new GlassProps(
                    variant, flags, hasTint, tintRgba, refraction, specular,
                    cornerRadiusDp, mergeGroup, mergeSpacingDp, continuousCorners, opacity, visible);
        }
    }

    public static GlassProps decode(TableReader glassTable, int glassRow, TableReader visualTable, int visualRow) {
        final int variant = glassTable.u32(glassRow, NvGlassTables.Glass.VARIANT);
        final int flags = glassTable.u32(glassRow, NvGlassTables.Glass.GLASS_FLAGS);
        final boolean hasTint = glassTable.isPresent(glassRow, NvGlassTables.Glass.TINT);
        final int tintRgba = hasTint ? glassTable.color(glassRow, NvGlassTables.Glass.TINT) : 0;
        final float ref = glassTable.f32(glassRow, NvGlassTables.Glass.REFRACTION);
        final float spec = glassTable.f32(glassRow, NvGlassTables.Glass.SPECULAR);
        final float overrideR = glassTable.f32(glassRow, NvGlassTables.Glass.CORNER_RADIUS);
        final int mergeGroup = glassTable.u32(glassRow, NvGlassTables.Glass.MERGE_GROUP);
        final float mergeSpacing = glassTable.f32(glassRow, NvGlassTables.Glass.MERGE_SPACING);

        float visR = 0f;
        boolean visCont = false;
        float op = 1f;
        boolean vis = true;
        if (visualTable != null && visualRow >= 0) {
            visR = visualTable.f32(visualRow, NvTables.Visual.BORDER_RADIUS);
            visCont = visualTable.u32(visualRow, NvTables.Visual.CORNER_CURVE) == NvTables.Values.CornerCurve.CONTINUOUS;
            op = visualTable.f32(visualRow, NvTables.Visual.OPACITY);
            vis = visualTable.u32(visualRow, NvTables.Visual.VISIBILITY) != NvTables.Values.Visibility.HIDDEN;
        }
        final float finalR = (Float.isFinite(overrideR) && overrideR >= 0f) ? overrideR : visR;
        return new GlassProps(variant, flags, hasTint, tintRgba, ref, spec, finalR, mergeGroup, mergeSpacing, visCont, op, vis);
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof GlassProps)) return false;
        final GlassProps p = (GlassProps) o;
        return variant == p.variant && flags == p.flags && hasTint == p.hasTint && tintRgba == p.tintRgba
                && Float.floatToRawIntBits(refraction) == Float.floatToRawIntBits(p.refraction)
                && Float.floatToRawIntBits(specular) == Float.floatToRawIntBits(p.specular)
                && Float.floatToRawIntBits(cornerRadiusDp) == Float.floatToRawIntBits(p.cornerRadiusDp)
                && mergeGroup == p.mergeGroup
                && Float.floatToRawIntBits(mergeSpacingDp) == Float.floatToRawIntBits(p.mergeSpacingDp)
                && continuousCorners == p.continuousCorners
                && Float.floatToRawIntBits(opacity) == Float.floatToRawIntBits(p.opacity)
                && visible == p.visible;
    }

    @Override
    public int hashCode() {
        int h = variant * 31 + flags;
        h = h * 31 + (hasTint ? tintRgba : 0);
        h = h * 31 + Float.floatToRawIntBits(refraction);
        h = h * 31 + Float.floatToRawIntBits(specular);
        h = h * 31 + Float.floatToRawIntBits(cornerRadiusDp);
        h = h * 31 + mergeGroup;
        h = h * 31 + Float.floatToRawIntBits(mergeSpacingDp);
        return h * 31 + (visible ? 1 : 0);
    }
}
