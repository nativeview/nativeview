package io.github.nativeview.android;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Path;
import android.graphics.RectF;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ScrollView;

import java.util.function.Consumer;

/**
 * Viewport-clipping container and scroll views used by {@link NvSceneRenderer}. Clipping inside
 * {@link View#dispatchDraw} leaves {@link View#getOverlay()} ({@link NvViewStyle.OutlineDrawable}
 * focus rings) unclipped and avoids per-frame {@code getClipBounds} allocations.
 */
final class NvBoxViews {
    private NvBoxViews() {}

    private static void drawViewportClipped(View v, Canvas c, Consumer<Canvas> drawSuper) {
        final int s = c.save();
        c.clipRect(v.getScrollX(), v.getScrollY(), v.getScrollX() + v.getWidth(), v.getScrollY() + v.getHeight());
        try { drawSuper.accept(c); } finally { c.restoreToCount(s); }
    }

    static final class BoxFrameLayout extends FrameLayout {
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final Path clipPath = new Path();
        private final RectF clipRect = new RectF();
        private boolean clipOverflow;
        private float clipRadiusPx;

        BoxFrameLayout(Context context) {
            super(context);
            setClipChildren(false);
        }

        void setClipOverflow(boolean clip) { setClipOverflow(clip, 0f); }

        void setClipOverflow(boolean clip, float radiusPx) {
            final float r = clip && radiusPx > 0f ? radiusPx : 0f;
            if (clipOverflow != clip || clipRadiusPx != r) {
                clipOverflow = clip;
                clipRadiusPx = r;
                invalidate();
            }
        }

        boolean clipsOverflow() { return clipOverflow; }

        @Override
        protected void dispatchDraw(Canvas c) {
            if (!clipOverflow) {
                super.dispatchDraw(c);
                return;
            }
            if (clipRadiusPx <= 0f) {
                drawViewportClipped(this, c, superDispatch);
                return;
            }
            final int s = c.save();
            final float sx = getScrollX();
            final float sy = getScrollY();
            final float w = getWidth();
            final float h = getHeight();
            final float r = Math.min(clipRadiusPx, Math.min(w, h) * 0.5f);
            clipRect.set(sx, sy, sx + w, sy + h);
            clipPath.rewind();
            clipPath.addRoundRect(clipRect, r, r, Path.Direction.CW);
            c.clipPath(clipPath);
            try { super.dispatchDraw(c); } finally { c.restoreToCount(s); }
        }
    }

    static BoxFrameLayout newBoxView(Context context) { return new BoxFrameLayout(context); }

    static ScrollView newScrollView(Context context) {
        return new ScrollView(context) {
            private final Consumer<Canvas> superDispatch = super::dispatchDraw;
            @Override protected void dispatchDraw(Canvas c) { drawViewportClipped(this, c, superDispatch); }
        };
    }

    static HorizontalScrollView newHorizontalScrollView(Context context) {
        return new HorizontalScrollView(context) {
            private final Consumer<Canvas> superDispatch = super::dispatchDraw;
            @Override protected void dispatchDraw(Canvas c) { drawViewportClipped(this, c, superDispatch); }
        };
    }
}
