package io.github.nativeview.android.internal;

import io.github.nativeview.host.BoxShapeNative;

import java.util.Arrays;

/**
 * The outline a box's fill, borders, clips, and focus ring follow: a rectangle, a rounded or
 * continuous rounded rectangle, or a resolved {@code Visual::border_shape}. Immutable.
 */
public final class NvBoxOutline {
    /** Active {@code nv.res.box_shape} bytes, or {@code null} for a (rounded) rectangle. */
    final byte[] shape;
    final float radiusPx;
    final boolean continuous;
    final float density;

    private NvBoxOutline(byte[] shape, float radiusPx, boolean continuous, float density) {
        this.shape = shape;
        this.radiusPx = radiusPx;
        this.continuous = continuous;
        this.density = density;
    }

    /** The outline of these values; {@code previous} when it already is that outline (no allocation). */
    public static NvBoxOutline of(
            byte[] shape, float radiusDp, boolean continuous, float density, NvBoxOutline previous) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        // A shape replaces the corner radius.
        final float r = shape == null && Float.isFinite(radiusDp) && radiusDp > 0f ? radiusDp * d : 0f;
        final boolean smooth = continuous && r > 0f;
        if (previous != null && previous.radiusPx == r && previous.continuous == smooth && previous.density == d
                && Arrays.equals(previous.shape, shape)) {
            return previous;
        }
        return new NvBoxOutline(shape, r, smooth, d);
    }

    public boolean isShape() { return shape != null; }

    /** Whether the outline differs from the plain rectangle. */
    public boolean isCurved() { return shape != null || radiusPx > 0f; }

    /** Whether the point is inside the box's {@code border_shape} (always true without one). */
    public boolean contains(float x, float y, float w, float h) {
        return shape == null || BoxShapeNative.containsPointScaled(shape, x, y, w, h, density);
    }

    @Override
    public boolean equals(Object other) {
        if (this == other) return true;
        if (!(other instanceof NvBoxOutline)) return false;
        final NvBoxOutline o = (NvBoxOutline) other;
        return radiusPx == o.radiusPx && continuous == o.continuous && density == o.density && Arrays.equals(shape, o.shape);
    }

    @Override
    public int hashCode() {
        return Arrays.hashCode(shape) * 31 + Float.floatToIntBits(radiusPx);
    }
}
