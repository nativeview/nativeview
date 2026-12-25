package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.view.View;

/**
 * A view's focus ring and CSS outline ({@link NvOutlinePainter}) in {@link View#getOverlay()}: above
 * its children and outside its bounds.
 */
public final class NvOutlineDrawable extends Drawable implements View.OnLayoutChangeListener {
    private static final int MAX_REACH_PX = 16384;

    private final View host;
    private final NvOutlinePainter painter;

    NvOutlineDrawable(View host, NvOutlinePainter painter) {
        this.host = host;
        this.painter = painter;
        host.addOnLayoutChangeListener(this);
    }

    void detach() { host.removeOnLayoutChangeListener(this); }

    /** Covers the host's box plus what the painter reaches outside it. */
    void syncBounds() { syncBounds(host.getWidth(), host.getHeight()); }

    private void syncBounds(int w, int h) {
        final float reach = painter.extentPx();
        final int pad = reach > 0f ? (int) Math.ceil(Math.min(reach, MAX_REACH_PX)) : 0;
        setBounds(-pad, -pad, Math.max(0, w) + pad, Math.max(0, h) + pad);
    }

    @Override
    public void onLayoutChange(
            View v, int left, int top, int right, int bottom, int oldLeft, int oldTop, int oldRight, int oldBottom) {
        syncBounds(right - left, bottom - top);
    }

    @Override public void draw(Canvas canvas) { painter.paint(canvas, 0f, 0f, host.getWidth(), host.getHeight()); }
    @Override public void setAlpha(int alpha) { painter.setAlpha(alpha); invalidateSelf(); }
    @Override public void setColorFilter(ColorFilter filter) { painter.setColorFilter(filter); invalidateSelf(); }
    @SuppressWarnings("deprecation")
    @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
}
