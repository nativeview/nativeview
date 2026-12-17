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

    /**
     * Fit + position + view box (mirror of Rust {@code Framing}): the {@code NV_IMAGE_FIT_*}
     * {@code fit}, alignment fractions {@code (positionX, positionY)} (CSS {@code object-position}),
     * and the framed part {@code (viewX, viewY, viewW, viewH)} as fractions of the natural size
     * (CSS {@code object-view-box}).
     */
    public static final class Framing {
        public final int fit;
        public final float positionX;
        public final float positionY;
        public final float viewX;
        public final float viewY;
        public final float viewW;
        public final float viewH;

        public Framing(int fit, float positionX, float positionY, float viewX, float viewY, float viewW, float viewH) {
            this.fit = fit;
            this.positionX = positionX;
            this.positionY = positionY;
            this.viewX = viewX;
            this.viewY = viewY;
            this.viewW = viewW;
            this.viewH = viewH;
        }

        /** The whole content under {@code fit}, centered. */
        public static Framing of(int fit) {
            return new Framing(fit, 0.5f, 0.5f, 0f, 0f, 1f, 1f);
        }

        private boolean viewFinite() {
            return Float.isFinite(viewX) && Float.isFinite(viewY) && Float.isFinite(viewW) && Float.isFinite(viewH);
        }

        /** Whether the view box frames the whole content (exactly full, or any non-finite component). */
        public boolean isFullView() {
            return (viewX == 0f && viewY == 0f && viewW == 1f && viewH == 1f) || !viewFinite();
        }

        /** Whole content, centered: expressible by a platform's built-in scale mode alone. */
        public boolean isPlain() {
            final float px = Float.isFinite(positionX) ? positionX : 0.5f;
            final float py = Float.isFinite(positionY) ? positionY : 0.5f;
            return isFullView() && px == 0.5f && py == 0.5f;
        }

        /** Decoder target {@code [w, h]} so the framed part fills {@code (dstW, dstH)} at full resolution. */
        public float[] decodeTarget(float dstW, float dstH) {
            if (isFullView() || !(viewW > 0f && viewH > 0f)) return new float[] {dstW, dstH};
            return new float[] {dstW / Math.min(viewW, 1f), dstH / Math.min(viewH, 1f)};
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Framing)) return false;
            final Framing t = (Framing) o;
            return fit == t.fit
                    && Float.compare(t.positionX, positionX) == 0
                    && Float.compare(t.positionY, positionY) == 0
                    && Float.compare(t.viewX, viewX) == 0
                    && Float.compare(t.viewY, viewY) == 0
                    && Float.compare(t.viewW, viewW) == 0
                    && Float.compare(t.viewH, viewH) == 0;
        }

        @Override
        public int hashCode() {
            int r = fit;
            for (float v : new float[] {positionX, positionY, viewX, viewY, viewW, viewH}) r = 31 * r + Float.hashCode(v);
            return r;
        }

        @Override
        public String toString() {
            return "Framing{fit=" + fit + ", position=(" + positionX + ", " + positionY + "), view=(" + viewX + ", "
                    + viewY + ", " + viewW + ", " + viewH + ")}";
        }
    }

    /**
     * Where framed content lands in its box (mirror of Rust {@code ImagePlacement}): draw
     * {@code src*} into {@code dst*}, or the whole image into {@code image*} clipped to {@code dst*}.
     */
    public static final class Placement {
        public final float srcX;
        public final float srcY;
        public final float srcW;
        public final float srcH;
        public final float dstX;
        public final float dstY;
        public final float dstW;
        public final float dstH;
        public final float imageX;
        public final float imageY;
        public final float imageW;
        public final float imageH;

        public Placement(
                float srcX, float srcY, float srcW, float srcH,
                float dstX, float dstY, float dstW, float dstH,
                float imageX, float imageY, float imageW, float imageH) {
            this.srcX = srcX;
            this.srcY = srcY;
            this.srcW = srcW;
            this.srcH = srcH;
            this.dstX = dstX;
            this.dstY = dstY;
            this.dstW = dstW;
            this.dstH = dstH;
            this.imageX = imageX;
            this.imageY = imageY;
            this.imageW = imageW;
            this.imageH = imageH;
        }

        /** All twelve values in {@code src, dst, image} order. */
        public float[] values() {
            return new float[] {srcX, srcY, srcW, srcH, dstX, dstY, dstW, dstH, imageX, imageY, imageW, imageH};
        }

        boolean allFinite() {
            for (float v : values()) {
                if (!Float.isFinite(v)) return false;
            }
            return true;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Placement)) return false;
            return java.util.Arrays.equals(values(), ((Placement) o).values());
        }

        @Override
        public int hashCode() {
            return java.util.Arrays.hashCode(values());
        }

        @Override
        public String toString() {
            return "Placement" + java.util.Arrays.toString(values());
        }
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

    /** Smallest visible extent {@link #compute} draws (mirror of Rust {@code MIN_VISIBLE}). */
    public static final float MIN_VISIBLE = 1e-4f;

    private static float[] fittedSize(int fit, float bw, float bh, float cw, float ch) {
        switch (fit) {
            case NvMediaFitValues.ImageFit.FILL:
                return new float[] {bw, bh};
            case NvMediaFitValues.ImageFit.CONTAIN: {
                final float s = Math.min(bw / cw, bh / ch);
                return new float[] {cw * s, ch * s};
            }
            case NvMediaFitValues.ImageFit.NONE:
                return new float[] {cw, ch};
            case NvMediaFitValues.ImageFit.SCALE_DOWN: {
                final float s = Math.min(Math.min(bw / cw, bh / ch), 1f);
                return new float[] {cw * s, ch * s};
            }
            case NvMediaFitValues.ImageFit.COVER:
            default: {
                final float s = Math.max(bw / cw, bh / ch);
                return new float[] {cw * s, ch * s};
            }
        }
    }

    /**
     * Frames an {@code (imgW, imgH)} image into {@code (dstX, dstY, dstW, dstH)} (mirror of Rust
     * {@code compute_placement}); {@code null} when nothing is visible or an input is invalid.
     */
    public static Placement compute(
            float dstX, float dstY, float dstW, float dstH, float imgW, float imgH, Framing framing) {
        for (float v : new float[] {dstX, dstY, dstW, dstH, imgW, imgH}) {
            if (!Float.isFinite(v)) return null;
        }
        if (dstW <= 0f || dstH <= 0f || imgW <= 0f || imgH <= 0f) return null;
        final boolean full = !(Float.isFinite(framing.viewX) && Float.isFinite(framing.viewY)
                && Float.isFinite(framing.viewW) && Float.isFinite(framing.viewH));
        final float cx = (full ? 0f : framing.viewX) * imgW;
        final float cy = (full ? 0f : framing.viewY) * imgH;
        final float cw = (full ? 1f : framing.viewW) * imgW;
        final float ch = (full ? 1f : framing.viewH) * imgH;
        if (!(Float.isFinite(cx) && Float.isFinite(cy) && Float.isFinite(cw) && Float.isFinite(ch)) || !(cw > 0f && ch > 0f)) {
            return null;
        }
        final float[] f = fittedSize(framing.fit, dstW, dstH, cw, ch);
        final float px = Float.isFinite(framing.positionX) ? framing.positionX : 0.5f;
        final float py = Float.isFinite(framing.positionY) ? framing.positionY : 0.5f;
        final float ux = dstX + (dstW - f[0]) * px;
        final float uy = dstY + (dstH - f[1]) * py;
        final float sx = f[0] / cw;
        final float sy = f[1] / ch;
        final float imageX = ux - cx * sx;
        final float imageY = uy - cy * sy;
        final float imageW = imgW * sx;
        final float imageH = imgH * sy;
        final float x0 = Math.max(Math.max(dstX, ux), imageX);
        final float y0 = Math.max(Math.max(dstY, uy), imageY);
        final float x1 = Math.min(Math.min(dstX + dstW, ux + f[0]), imageX + imageW);
        final float y1 = Math.min(Math.min(dstY + dstH, uy + f[1]), imageY + imageH);
        final float visW = x1 - x0;
        final float visH = y1 - y0;
        if (!(visW > MIN_VISIBLE && visH > MIN_VISIBLE)) return null;
        final float srcX = Math.min(Math.max((x0 - imageX) / sx, 0f), imgW);
        final float srcY = Math.min(Math.max((y0 - imageY) / sy, 0f), imgH);
        final Placement p = new Placement(
                srcX, srcY, Math.min(Math.max(visW / sx, 0f), imgW - srcX), Math.min(Math.max(visH / sy, 0f), imgH - srcY),
                x0, y0, visW, visH,
                imageX, imageY, imageW, imageH);
        return p.allFinite() && p.srcW > 0f && p.srcH > 0f ? p : null;
    }

    /**
     * {@link #compute} for a downscaled {@code (decW, decH)} texture of a {@code (natW, natH)}
     * image: layout uses the natural size, {@code src*} decoded texture pixels.
     */
    public static Placement computeScaled(
            float dstX, float dstY, float dstW, float dstH, int natW, int natH, int decW, int decH, Framing framing) {
        if (decW <= 0 || decH <= 0) return null;
        final Placement base = compute(dstX, dstY, dstW, dstH, (float) natW, (float) natH, framing);
        if (base == null) return null;
        if (decW == natW && decH == natH) return base;
        final float dw = (float) decW;
        final float dh = (float) decH;
        final float sx = dw / (float) natW;
        final float sy = dh / (float) natH;
        final float srcX = Math.min(base.srcX * sx, dw);
        final float srcY = Math.min(base.srcY * sy, dh);
        return new Placement(
                srcX, srcY, Math.min(base.srcW * sx, dw - srcX), Math.min(base.srcH * sy, dh - srcY),
                base.dstX, base.dstY, base.dstW, base.dstH,
                base.imageX, base.imageY, base.imageW, base.imageH);
    }
}
