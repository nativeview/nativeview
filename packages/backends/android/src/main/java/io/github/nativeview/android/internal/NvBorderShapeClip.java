package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.Path;
import android.view.View;

import java.util.Arrays;
import java.util.function.Consumer;

/**
 * {@code Visual::border_shape} state of a container view: the active shape bytes for hit-testing
 * and the inner-path child clip, cached per scroll offset, size, and border inset.
 */
final class NvBorderShapeClip {
    private final Path path = new Path();
    private byte[] bytes;
    private float density = 1f;
    private boolean valid, ok;
    private float sx, sy, w, h, inset;

    /** Sets the shape; returns {@code true} when it changed (the caller invalidates). */
    boolean set(byte[] shapeBytes, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        if (Arrays.equals(bytes, shapeBytes) && Float.floatToRawIntBits(this.density) == Float.floatToRawIntBits(d)) {
            return false;
        }
        bytes = shapeBytes;
        this.density = d;
        valid = false;
        return true;
    }

    byte[] bytes() { return bytes; }

    float density() { return density; }

    /**
     * Runs {@code drawSuper} clipped to the shape's inner path (inset by {@code insetPx}) at the
     * view's scroll offset. A collapsed inner path ({@code insetPx >= min(w, h) / 2}) leaves no
     * padding box, so children draw nothing.
     */
    void dispatchDraw(View v, Canvas c, float insetPx, Consumer<Canvas> drawSuper) {
        final float x = v.getScrollX(), y = v.getScrollY(), vw = v.getWidth(), vh = v.getHeight();
        if (!valid || sx != x || sy != y || w != vw || h != vh || inset != insetPx) {
            ok = NvBoxShapeDrawable.buildPath(path, bytes, x, y, vw, vh, insetPx, density);
            sx = x; sy = y; w = vw; h = vh; inset = insetPx;
            valid = true;
        }
        if (!ok) return;
        final int s = c.save();
        c.clipPath(path);
        try { drawSuper.accept(c); } finally { c.restoreToCount(s); }
    }
}
