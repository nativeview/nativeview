package io.github.nativeview.mediafit;

import io.github.nativeview.mediafit.generated.NvMediaFitValues;

/**
 * Pure-Java aspect-preserving placement, scaled-dimension, and sampling helpers matching
 * {@code nativeview-media-fit} (Rust) and {@code NativeViewMediaFit} (Swift).
 */
public final class MediaFitPlacement {
    private MediaFitPlacement() {}

    public enum ResolvedSampling {
        NEAREST,
        LINEAR,
        TRILINEAR,
        CUBIC,
    }

    public static final class SamplingFlags {
        public final boolean isExact;
        public final boolean isMinifying;

        public SamplingFlags(boolean isExact, boolean isMinifying) {
            this.isExact = isExact;
            this.isMinifying = isMinifying;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof SamplingFlags)) return false;
            final SamplingFlags that = (SamplingFlags) o;
            return isExact == that.isExact && isMinifying == that.isMinifying;
        }

        @Override
        public int hashCode() {
            return 31 * Boolean.hashCode(isExact) + Boolean.hashCode(isMinifying);
        }

        @Override
        public String toString() {
            return "SamplingFlags{isExact=" + isExact + ", isMinifying=" + isMinifying + '}';
        }
    }

    public static final class Dimensions {
        public final int width;
        public final int height;

        public Dimensions(int width, int height) {
            this.width = width;
            this.height = height;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Dimensions)) return false;
            final Dimensions that = (Dimensions) o;
            return width == that.width && height == that.height;
        }

        @Override
        public int hashCode() {
            return 31 * width + height;
        }

        @Override
        public String toString() {
            return "Dimensions{width=" + width + ", height=" + height + '}';
        }
    }

    public static final class Rect {
        public final float x;
        public final float y;
        public final float w;
        public final float h;

        public Rect(float x, float y, float w, float h) {
            this.x = x;
            this.y = y;
            this.w = w;
            this.h = h;
        }

        boolean allFinite() {
            return Float.isFinite(x) && Float.isFinite(y) && Float.isFinite(w) && Float.isFinite(h);
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Rect)) return false;
            final Rect that = (Rect) o;
            return Float.compare(that.x, x) == 0
                    && Float.compare(that.y, y) == 0
                    && Float.compare(that.w, w) == 0
                    && Float.compare(that.h, h) == 0;
        }

        @Override
        public int hashCode() {
            int result = Float.hashCode(x);
            result = 31 * result + Float.hashCode(y);
            result = 31 * result + Float.hashCode(w);
            result = 31 * result + Float.hashCode(h);
            return result;
        }

        @Override
        public String toString() {
            return "Rect{x=" + x + ", y=" + y + ", w=" + w + ", h=" + h + '}';
        }
    }

    public static final class Placement {
        public final float srcX;
        public final float srcY;
        public final float srcW;
        public final float srcH;
        public final float dstX;
        public final float dstY;
        public final float dstW;
        public final float dstH;

        public Placement(
                float srcX, float srcY, float srcW, float srcH,
                float dstX, float dstY, float dstW, float dstH) {
            this.srcX = srcX;
            this.srcY = srcY;
            this.srcW = srcW;
            this.srcH = srcH;
            this.dstX = dstX;
            this.dstY = dstY;
            this.dstW = dstW;
            this.dstH = dstH;
        }

        boolean allFinite() {
            return Float.isFinite(srcX)
                    && Float.isFinite(srcY)
                    && Float.isFinite(srcW)
                    && Float.isFinite(srcH)
                    && Float.isFinite(dstX)
                    && Float.isFinite(dstY)
                    && Float.isFinite(dstW)
                    && Float.isFinite(dstH);
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Placement)) return false;
            final Placement that = (Placement) o;
            return Float.compare(that.srcX, srcX) == 0
                    && Float.compare(that.srcY, srcY) == 0
                    && Float.compare(that.srcW, srcW) == 0
                    && Float.compare(that.srcH, srcH) == 0
                    && Float.compare(that.dstX, dstX) == 0
                    && Float.compare(that.dstY, dstY) == 0
                    && Float.compare(that.dstW, dstW) == 0
                    && Float.compare(that.dstH, dstH) == 0;
        }

        @Override
        public int hashCode() {
            int result = Float.hashCode(srcX);
            result = 31 * result + Float.hashCode(srcY);
            result = 31 * result + Float.hashCode(srcW);
            result = 31 * result + Float.hashCode(srcH);
            result = 31 * result + Float.hashCode(dstX);
            result = 31 * result + Float.hashCode(dstY);
            result = 31 * result + Float.hashCode(dstW);
            result = 31 * result + Float.hashCode(dstH);
            return result;
        }

        @Override
        public String toString() {
            return "Placement{srcX=" + srcX + ", srcY=" + srcY + ", srcW=" + srcW + ", srcH=" + srcH
                    + ", dstX=" + dstX + ", dstY=" + dstY + ", dstW=" + dstW + ", dstH=" + dstH + '}';
        }
    }

    private static float clamp(float v, float lo, float hi) {
        return Math.min(Math.max(v, lo), hi);
    }

    /**
     * Computes {@code (isExact, isMinifying)} flags for an axis-aligned positive-scale draw,
     * matching {@code nativeview_media_fit::compute_matrix_sampling_flags} tolerances
     * ({@code |dstPhys - src| < 0.01} for {@code isExact}, {@code dstPhys + 0.5 < src} for
     * {@code isMinifying}). The two flags are mutually exclusive.
     */
    public static SamplingFlags computeMatrixSamplingFlags(
            float srcW, float srcH, float dstPhysW, float dstPhysH) {
        if (!Float.isFinite(srcW)
                || !Float.isFinite(srcH)
                || !Float.isFinite(dstPhysW)
                || !Float.isFinite(dstPhysH)
                || srcW <= 0f
                || srcH <= 0f
                || dstPhysW <= 1e-4f
                || dstPhysH <= 1e-4f) {
            return new SamplingFlags(false, false);
        }
        final boolean isExact =
                Math.abs(dstPhysW - srcW) < 0.01f && Math.abs(dstPhysH - srcH) < 0.01f;
        final boolean isMinifying =
                dstPhysW + 0.5f < srcW || dstPhysH + 0.5f < srcH;
        return new SamplingFlags(isExact, isMinifying);
    }

    public static ResolvedSampling resolveSamplingMode(int sampling, boolean isExact, boolean isMinifying) {
        switch (sampling) {
            case NvMediaFitValues.ImageSampling.NEAREST:
                return ResolvedSampling.NEAREST;
            case NvMediaFitValues.ImageSampling.LINEAR:
                return ResolvedSampling.LINEAR;
            case NvMediaFitValues.ImageSampling.HIGH:
                if (isExact) return ResolvedSampling.NEAREST;
                if (isMinifying) return ResolvedSampling.TRILINEAR;
                return ResolvedSampling.CUBIC;
            case NvMediaFitValues.ImageSampling.AUTO:
            default:
                if (isExact) return ResolvedSampling.NEAREST;
                if (isMinifying) return ResolvedSampling.TRILINEAR;
                return ResolvedSampling.LINEAR;
        }
    }

    public static Dimensions computeScaledDimensions(int natW, int natH, int maxEdge) {
        if (maxEdge <= 0 || natW <= 0 || natH <= 0) {
            return new Dimensions(natW, natH);
        }
        final int natMax = Math.max(natW, natH);
        if (natMax <= maxEdge) {
            return new Dimensions(natW, natH);
        }
        if (natW >= natH) {
            final long scaledH = ((long) natH * (long) maxEdge + (long) (natW / 2)) / (long) natW;
            return new Dimensions(maxEdge, scaledH == 0L ? 1 : (int) scaledH);
        } else {
            final long scaledW = ((long) natW * (long) maxEdge + (long) (natH / 2)) / (long) natH;
            return new Dimensions(scaledW == 0L ? 1 : (int) scaledW, maxEdge);
        }
    }

    public static Placement compute(
            float dstX, float dstY, float dstW, float dstH, int imgW, int imgH, int fit) {
        if (!Float.isFinite(dstX)
                || !Float.isFinite(dstY)
                || !Float.isFinite(dstW)
                || !Float.isFinite(dstH)
                || dstW <= 0f
                || dstH <= 0f
                || imgW <= 0
                || imgH <= 0) {
            return null;
        }
        final float iw = (float) imgW;
        final float ih = (float) imgH;
        final int effectiveFit =
                (fit == NvMediaFitValues.ImageFit.SCALE_DOWN)
                        ? ((iw > dstW || ih > dstH)
                                ? NvMediaFitValues.ImageFit.CONTAIN
                                : NvMediaFitValues.ImageFit.NONE)
                        : fit;

        final Placement p;
        switch (effectiveFit) {
            case NvMediaFitValues.ImageFit.FILL:
                p = new Placement(0f, 0f, iw, ih, dstX, dstY, dstW, dstH);
                break;
            case NvMediaFitValues.ImageFit.CONTAIN: {
                final float scale = Math.min(dstW / iw, dstH / ih);
                final float outW = Math.max(0f, iw * scale);
                final float outH = Math.max(0f, ih * scale);
                p = new Placement(
                        0f, 0f, iw, ih,
                        dstX + (dstW - outW) * 0.5f,
                        dstY + (dstH - outH) * 0.5f,
                        outW, outH);
                break;
            }
            case NvMediaFitValues.ImageFit.NONE:
            case NvMediaFitValues.ImageFit.SCALE_DOWN: {
                final float unclippedX = dstX + (dstW - iw) * 0.5f;
                final float unclippedY = dstY + (dstH - ih) * 0.5f;
                final float clipX0 = Math.max(unclippedX, dstX);
                final float clipY0 = Math.max(unclippedY, dstY);
                final float clipX1 = Math.min(unclippedX + iw, dstX + dstW);
                final float clipY1 = Math.min(unclippedY + ih, dstY + dstH);
                final float visW = clipX1 - clipX0;
                final float visH = clipY1 - clipY0;
                if (!Float.isFinite(visW) || !Float.isFinite(visH) || visW <= 0f || visH <= 0f) {
                    return null;
                }
                p = new Placement(
                        clamp(clipX0 - unclippedX, 0f, iw),
                        clamp(clipY0 - unclippedY, 0f, ih),
                        Math.min(visW, iw),
                        Math.min(visH, ih),
                        clipX0, clipY0, visW, visH);
                break;
            }
            case NvMediaFitValues.ImageFit.COVER:
            default: {
                final float scale = Math.max(dstW / iw, dstH / ih);
                final float srcW = clamp(dstW / scale, 0f, iw);
                final float srcH = clamp(dstH / scale, 0f, ih);
                p = new Placement(
                        (iw - srcW) * 0.5f,
                        (ih - srcH) * 0.5f,
                        srcW, srcH,
                        dstX, dstY, dstW, dstH);
                break;
            }
        }
        return p.allFinite() ? p : null;
    }

    public static Placement computeScaled(
            float dstX, float dstY, float dstW, float dstH,
            int natW, int natH, int decW, int decH, int fit) {
        if (decW <= 0 || decH <= 0) return null;
        final Placement base = compute(dstX, dstY, dstW, dstH, natW, natH, fit);
        if (base == null) return null;
        if (decW == natW && decH == natH) return base;
        final float sx = (float) decW / (float) natW;
        final float sy = (float) decH / (float) natH;
        final float dw = (float) decW;
        final float dh = (float) decH;
        final float srcX = clamp(base.srcX * sx, 0f, dw);
        final float srcY = clamp(base.srcY * sy, 0f, dh);
        final float srcW = clamp(base.srcW * sx, 0f, dw - srcX);
        final float srcH = clamp(base.srcH * sy, 0f, dh - srcY);
        final Placement scaled = new Placement(srcX, srcY, srcW, srcH, base.dstX, base.dstY, base.dstW, base.dstH);
        return scaled.allFinite() ? scaled : null;
    }

    public static Rect unclippedDestRect(float dstW, float dstH, float natW, float natH, int fit) {
        if (!Float.isFinite(dstW)
                || !Float.isFinite(dstH)
                || !Float.isFinite(natW)
                || !Float.isFinite(natH)
                || dstW <= 0f
                || dstH <= 0f
                || natW <= 0f
                || natH <= 0f) {
            return null;
        }
        final float w;
        final float h;
        switch (fit) {
            case NvMediaFitValues.ImageFit.FILL:
                w = dstW;
                h = dstH;
                break;
            case NvMediaFitValues.ImageFit.CONTAIN: {
                final float s = Math.min(dstW / natW, dstH / natH);
                w = natW * s;
                h = natH * s;
                break;
            }
            case NvMediaFitValues.ImageFit.NONE:
                w = natW;
                h = natH;
                break;
            case NvMediaFitValues.ImageFit.SCALE_DOWN: {
                final float s = Math.min(Math.min(dstW / natW, dstH / natH), 1.0f);
                w = natW * s;
                h = natH * s;
                break;
            }
            case NvMediaFitValues.ImageFit.COVER:
            default: {
                final float s = Math.max(dstW / natW, dstH / natH);
                w = natW * s;
                h = natH * s;
                break;
            }
        }
        final Rect r = new Rect((dstW - w) * 0.5f, (dstH - h) * 0.5f, w, h);
        return r.allFinite() ? r : null;
    }
}
