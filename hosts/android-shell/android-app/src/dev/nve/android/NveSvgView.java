package dev.nve.android;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.view.View;

import dev.nve.host.SvgPicture;

import java.nio.ByteBuffer;
import java.util.Arrays;

/**
 * {@code nve.svg} view: paints {@code nve.res.svg_picture} bytes through the shared
 * {@link SvgPicture} driver onto {@code android.graphics.Path} ({@code setFillType} for even-odd /
 * non-zero) and {@code Canvas.drawPath}, scaled into the view (uniform {@code xMidYMid meet}).
 *
 * <p>Bytes are copied out of the frame (its buffer dies at release) and a redraw is scheduled only
 * when the bytes or the tint change.
 */
public final class NveSvgView extends View implements SvgPicture.PathCanvas {
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    private byte[] picture;
    private boolean hasTint;
    private int tintRgba;
    private Canvas canvas;

    public NveSvgView(Context context) {
        super(context);
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        strokePaint.setStrokeJoin(Paint.Join.ROUND);
        setWillNotDraw(false);
    }

    /** Copies picture {@code src} (its remaining bytes; {@code null} clears the view). */
    public void setPicture(ByteBuffer src) {
        final byte[] next = src == null ? null : new byte[src.remaining()];
        if (next != null) src.duplicate().get(next);
        if (Arrays.equals(next, picture)) return;
        picture = next;
        invalidate();
    }

    public void setTint(boolean enabled, int rgba) {
        if (hasTint == enabled && (!enabled || tintRgba == rgba)) return;
        hasTint = enabled;
        tintRgba = rgba;
        if (picture != null) invalidate();
    }

    @Override
    protected void onDraw(Canvas c) {
        super.onDraw(c);
        if (picture == null) return;
        canvas = c;
        final int saved = c.save();
        try {
            SvgPicture.draw(picture, getWidth(), getHeight(), hasTint, tintRgba, this);
        } finally {
            c.restoreToCount(saved);
            path.rewind();
            canvas = null;
        }
    }

    @Override
    public void transform(float scale, float translateX, float translateY) {
        canvas.clipRect(0f, 0f, getWidth(), getHeight());
        canvas.translate(translateX, translateY);
        canvas.scale(scale, scale);
    }

    @Override public void moveTo(float x, float y) { path.moveTo(x, y); }
    @Override public void lineTo(float x, float y) { path.lineTo(x, y); }
    @Override public void quadTo(float cx, float cy, float x, float y) { path.quadTo(cx, cy, x, y); }
    @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {
        path.cubicTo(c1x, c1y, c2x, c2y, x, y);
    }
    @Override public void close() { path.close(); }
    @Override public void reset() { path.rewind(); }

    @Override
    public void paint(boolean fill, int fillArgb, boolean evenOdd, boolean stroke, int strokeArgb, float strokeWidth) {
        if (fill) {
            path.setFillType(evenOdd ? Path.FillType.EVEN_ODD : Path.FillType.WINDING);
            fillPaint.setColor(fillArgb);
            canvas.drawPath(path, fillPaint);
        }
        if (stroke) {
            strokePaint.setColor(strokeArgb);
            strokePaint.setStrokeWidth(strokeWidth);
            canvas.drawPath(path, strokePaint);
        }
        path.rewind();
    }
}
