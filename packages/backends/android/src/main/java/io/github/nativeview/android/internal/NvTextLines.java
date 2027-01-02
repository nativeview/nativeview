package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.text.Layout;
import android.widget.TextView;

import io.github.nativeview.host.DecorationStroke;
import io.github.nativeview.host.generated.NvTables.Values.TextDecoration;
import io.github.nativeview.host.generated.NvTables.Values.TextDecorationStyle;

/** Draws the lines of text that the paint flags and spans of Android have no form for. */
final class NvTextLines {
    private static final int[] LINES = {TextDecoration.UNDERLINE, TextDecoration.OVERLINE, TextDecoration.LINE_THROUGH};

    /** The lines of one run; see {@link DecorationStroke#place} for the values. */
    static final class Span {
        final int lines, style, argb, shiftPx;
        final float thickness, offset, scale, sizePx;
        /** {@link #lines} behind the glyphs. Those over the background of a run lie over its glyphs too. */
        final int behind;

        Span(int lines, int style, int argb, float thickness, float offset, float scale, float sizePx, int shiftPx,
                boolean filled) {
            this.lines = lines; this.style = style; this.argb = argb; this.shiftPx = shiftPx;
            this.thickness = thickness; this.offset = offset; this.scale = scale; this.sizePx = sizePx;
            behind = filled ? 0 : lines & ~TextDecoration.LINE_THROUGH;
        }
    }

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path wave = new Path();
    private final DecorationStroke stroke = new DecorationStroke();
    private DashPathEffect dotted, dashed;
    private float effectThickness = -1f;

    void draw(Canvas canvas, TextView view, Layout layout, int start, int end, Span span, boolean behind) {
        final int lines = behind ? span.behind : span.lines & ~span.behind;
        if (lines == 0 || (span.argb >>> 24) == 0 || start < 0 || end <= start) return;
        paint.setColor(span.argb);
        final int left = view.getTotalPaddingLeft(), above = view.getTotalPaddingTop();
        for (int line = layout.getLineForOffset(start), last = layout.getLineForOffset(end - 1); line <= last; line++) {
            final boolean rtl = layout.getParagraphDirection(line) == Layout.DIR_RIGHT_TO_LEFT;
            final float lineLeft = layout.getLineLeft(line), lineRight = layout.getLineRight(line);
            final float from = start <= layout.getLineStart(line) ? (rtl ? lineRight : lineLeft) : layout.getPrimaryHorizontal(start);
            final float to = end >= layout.getLineVisibleEnd(line) ? (rtl ? lineLeft : lineRight) : layout.getPrimaryHorizontal(end);
            if (from == to) continue;
            final float baseline = layout.getLineBaseline(line);
            for (int kind : LINES) {
                if ((lines & kind) == 0) continue;
                stroke.place(kind, span.style, span.thickness, span.offset, span.scale, span.sizePx,
                        layout.getLineTop(line) - baseline, layout.getLineBottom(line) - baseline);
                rule(canvas, Math.min(from, to) + left, Math.max(from, to) + left,
                        baseline + above + span.shiftPx + stroke.center, span.style);
            }
        }
    }

    private void rule(Canvas canvas, float x0, float x1, float y, int style) {
        final float thick = stroke.thickness;
        if (style == TextDecorationStyle.SOLID || style == TextDecorationStyle.DOUBLE) {
            paint.setStyle(Paint.Style.FILL);
            paint.setPathEffect(null);
            if (style == TextDecorationStyle.SOLID) {
                crisp(canvas, x0, x1, y, thick);
            } else {
                crisp(canvas, x0, x1, y - stroke.pitch * 0.5f, thick);
                crisp(canvas, x0, x1, y + stroke.pitch * 0.5f, thick);
            }
            return;
        }
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(thick);
        if (style == TextDecorationStyle.WAVY) {
            paint.setPathEffect(null);
            wave.rewind();
            wave.moveTo(x0, y);
            float sign = 1f;
            for (float x = x0; x < x1; sign = -sign) {
                final float next = Math.min(x + stroke.waveHalf, x1);
                wave.quadTo((x + next) * 0.5f, y + sign * stroke.waveAmplitude, next, y);
                x = next;
            }
            canvas.drawPath(wave, paint);
            return;
        }
        if (effectThickness != thick) {
            dotted = new DashPathEffect(new float[]{thick, thick * 1.6f}, 0f);
            dashed = new DashPathEffect(new float[]{thick * 4f, thick * 2f}, 0f);
            effectThickness = thick;
        }
        paint.setPathEffect(style == TextDecorationStyle.DOTTED ? dotted : dashed);
        canvas.drawLine(x0, y, x1, y, paint);
    }

    /** A rule on whole rows of pixels. */
    private void crisp(Canvas canvas, float x0, float x1, float center, float thick) {
        final float height = Math.max(1f, Math.round(thick)), top = Math.round(center - thick * 0.5f);
        canvas.drawRect(x0, top, x1, top + height, paint);
    }
}
