package io.github.nativeview.modules.image;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.drawable.BitmapDrawable;
import android.graphics.drawable.Drawable;
import android.widget.ImageView;

import io.github.nativeview.mediafit.MediaFitPlacement;

/**
 * {@link ImageView} that places its drawable with the shared {@code nativeview-media-fit}
 * placement: the whole drawable is mapped onto {@link MediaFitPlacement.Placement#imageX}..
 * by the image matrix and clipped to {@code dst*}, so every fit, position and view box matches
 * the other hosts ({@link ImageView.ScaleType} has no crop or alignment).
 */
class FramedImageView extends ImageView {
    private MediaFitPlacement.Framing framing = MediaFitPlacement.Framing.of(0);
    private final Matrix matrix = new Matrix();
    private final Matrix softwareMatrix = new Matrix();
    private final Paint softwarePaint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private Bitmap softwareSource;
    private Bitmap softwareFallback;
    private float dstLeft;
    private float dstTop;
    private float dstRight;
    private float dstBottom;
    private boolean visible;

    FramedImageView(Context context) {
        super(context);
        setScaleType(ScaleType.MATRIX);
    }

    FramedImageView(Context context, android.util.AttributeSet attrs) {
        super(context, attrs);
        setScaleType(ScaleType.MATRIX);
    }

    FramedImageView(Context context, android.util.AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
        setScaleType(ScaleType.MATRIX);
    }

    MediaFitPlacement.Framing framing() {
        return framing;
    }

    void setFraming(MediaFitPlacement.Framing next) {
        if (next.equals(framing)) return;
        framing = next;
        place();
    }

    @Override
    public void setImageDrawable(Drawable drawable) {
        softwareSource = null;
        softwareFallback = null;
        super.setImageDrawable(drawable);
        place();
    }

    @Override
    protected boolean setFrame(int l, int t, int r, int b) {
        final boolean changed = super.setFrame(l, t, r, b);
        place();
        return changed;
    }

    /**
     * Maps the drawable's intrinsic bounds onto the placement's whole-image rect. The natural
     * size is the bitmap's pixel size in layout units ({@code dp}), as on every other host.
     */
    private void place() {
        final Drawable d = getDrawable();
        final int w = getWidth() - getPaddingLeft() - getPaddingRight();
        final int h = getHeight() - getPaddingTop() - getPaddingBottom();
        final int dw = d != null ? d.getIntrinsicWidth() : 0;
        final int dh = d != null ? d.getIntrinsicHeight() : 0;
        final float density = getResources().getDisplayMetrics().density;
        final android.graphics.Bitmap bmp = d instanceof BitmapDrawable ? ((BitmapDrawable) d).getBitmap() : null;
        final float natW = bmp != null ? bmp.getWidth() * density : dw;
        final float natH = bmp != null ? bmp.getHeight() * density : dh;
        final MediaFitPlacement.Placement p = dw > 0 && dh > 0 && w > 0 && h > 0
                ? MediaFitPlacement.compute(0f, 0f, w, h, natW, natH, framing)
                : null;
        visible = p != null;
        if (p != null) {
            matrix.setScale(p.imageW / dw, p.imageH / dh);
            matrix.postTranslate(p.imageX, p.imageY);
            dstLeft = getPaddingLeft() + p.dstX;
            dstTop = getPaddingTop() + p.dstY;
            dstRight = dstLeft + p.dstW;
            dstBottom = dstTop + p.dstH;
            setImageMatrix(matrix);
        }
        invalidate();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (!visible) return;
        final int save = canvas.save();
        try {
            canvas.clipRect(dstLeft + getScrollX(), dstTop + getScrollY(), dstRight + getScrollX(), dstBottom + getScrollY());
            final Drawable d = getDrawable();
            final BitmapDrawable bd = d instanceof BitmapDrawable ? (BitmapDrawable) d : null;
            final Bitmap bmp = bd != null ? bd.getBitmap() : null;
            if (!canvas.isHardwareAccelerated() && NvBitmapDecoder.isHardwareBitmap(bmp)) {
                if (softwareSource != bmp || softwareFallback == null || softwareFallback.isRecycled()) {
                    softwareSource = bmp;
                    softwareFallback = NvBitmapDecoder.ensureSoftwareBitmap(bmp);
                }
                if (softwareFallback == null || NvBitmapDecoder.isHardwareBitmap(softwareFallback)) {
                    // Never fall through to super.onDraw(canvas) with a hardware bitmap on a software canvas;
                    // leaving `softwareFallback == null` allows recovery on subsequent frames if copy succeeds.
                    return;
                }
                final Paint srcPaint = bd.getPaint();
                softwarePaint.setFilterBitmap(srcPaint != null && srcPaint.isFilterBitmap());
                // ImageView.setImageAlpha already applies image alpha to the drawable's alpha.
                softwarePaint.setAlpha(d.getAlpha());
                softwarePaint.setColorFilter(getColorFilter() != null ? getColorFilter()
                        : (srcPaint != null ? srcPaint.getColorFilter() : null));
                // Preserve density scaling between drawable intrinsic size (`dw, dh`) and bitmap pixels.
                final int dw = d.getIntrinsicWidth();
                final int dh = d.getIntrinsicHeight();
                final int bw = softwareFallback.getWidth();
                final int bh = softwareFallback.getHeight();
                softwareMatrix.set(matrix);
                if (dw > 0 && dh > 0 && bw > 0 && bh > 0 && (dw != bw || dh != bh)) {
                    softwareMatrix.preScale((float) dw / (float) bw, (float) dh / (float) bh);
                }
                canvas.translate(getPaddingLeft(), getPaddingTop());
                canvas.drawBitmap(softwareFallback, softwareMatrix, softwarePaint);
                return;
            }
            super.onDraw(canvas);
        } finally {
            canvas.restoreToCount(save);
        }
    }
}
