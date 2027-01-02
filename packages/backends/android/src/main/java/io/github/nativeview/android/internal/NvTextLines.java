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
        int lines, style, argb, shiftPx, bgArgb, behind;
        float thickness, offset, scale, sizePx;

        Span() {}

        Span(int lines, int style, int argb, float thickness, float offset, float scale, float sizePx, int shiftPx,
                int bgArgb) {
            set(lines, style, argb, thickness, offset, scale, sizePx, shiftPx, bgArgb);
        }

        void set(int lines, int style, int argb, float thickness, float offset, float scale, float sizePx, int shiftPx,
                int bgArgb) {
            this.lines = lines; this.style = style; this.argb = argb; this.shiftPx = shiftPx;
            this.thickness = thickness; this.offset = offset; this.scale = scale; this.sizePx = sizePx;
            this.bgArgb = bgArgb;
            this.behind = lines & ~TextDecoration.LINE_THROUGH;
        }
    }

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path wave = new Path();
    private final DecorationStroke stroke = new DecorationStroke();
    private final DecorationStroke.Intervals intervals = new DecorationStroke.Intervals();
    private DashPathEffect dotted, dashed;
    private float effectThickness = -1f;

    /** Collects sorted, merged visual X intervals for logical {@code [start, end)} on {@code line}. */
    private void collectVisualIntervals(Layout layout, int line, int start, int end) {
        intervals.clear();
        final int lineStart = layout.getLineStart(line);
        final int lineVisEnd = layout.getLineVisibleEnd(line);
        final int segStart = Math.max(start, lineStart);
        final int segEnd = Math.min(end, lineVisEnd);
        if (segEnd <= segStart) return;
        if (segStart == lineStart && segEnd == lineVisEnd) {
            intervals.add(layout.getLineLeft(line), layout.getLineRight(line));
            return;
        }
        final boolean paraRtl = layout.getParagraphDirection(line) == Layout.DIR_RIGHT_TO_LEFT;
        final int lineEnd = layout.getLineEnd(line);
        for (int a = segStart; a < segEnd; ) {
            final boolean runRtl = layout.isRtlCharAt(a);
            int b = a + 1;
            while (b < segEnd && layout.isRtlCharAt(b) == runRtl) b++;
            final boolean sameAsPara = (runRtl == paraRtl);
            final float xA = sameAsPara ? layout.getPrimaryHorizontal(a) : layout.getSecondaryHorizontal(a);
            final float xB;
            if (sameAsPara) {
                xB = (b == lineEnd) ? (paraRtl ? layout.getLineLeft(line) : layout.getLineRight(line))
                        : layout.getPrimaryHorizontal(b);
            } else {
                xB = layout.getSecondaryHorizontal(b);
            }
            intervals.add(xA, xB);
            a = b;
        }
        intervals.sortAndMerge(0.5f);
    }

    /** Paints deferred inline run backgrounds strictly before behind-glyph lines. */
    void drawBackground(Canvas canvas, TextView view, Layout layout, int start, int end, Span span) {
        if ((span.bgArgb >>> 24) == 0 || start < 0 || end <= start) return;
        paint.setStyle(Paint.Style.FILL);
        paint.setPathEffect(null);
        paint.setColor(span.bgArgb);
        final int left = view.getTotalPaddingLeft(), above = view.getTotalPaddingTop();
        for (int line = layout.getLineForOffset(start), last = layout.getLineForOffset(end - 1); line <= last; line++) {
            collectVisualIntervals(layout, line, start, end);
            final int count = intervals.size();
            if (count == 0) continue;
            final float top = layout.getLineTop(line) + above, bottom = layout.getLineBottom(line) + above;
            for (int i = 0; i < count; i++) {
                canvas.drawRect(intervals.start(i) + left, top, intervals.end(i) + left, bottom, paint);
            }
        }
    }

    void draw(Canvas canvas, TextView view, Layout layout, int start, int end, Span span, boolean behind) {
        final int lines = behind ? span.behind : (span.lines & TextDecoration.LINE_THROUGH);
        if (lines == 0 || (span.argb >>> 24) == 0 || start < 0 || end <= start) return;
        paint.setColor(span.argb);
        final int left = view.getTotalPaddingLeft(), above = view.getTotalPaddingTop();
        for (int line = layout.getLineForOffset(start), last = layout.getLineForOffset(end - 1); line <= last; line++) {
            collectVisualIntervals(layout, line, start, end);
            final int count = intervals.size();
            if (count == 0) continue;
            final float baseline = layout.getLineBaseline(line);
            final float top = layout.getLineTop(line) - baseline, bottom = layout.getLineBottom(line) - baseline;
            for (int kind : LINES) {
                if ((lines & kind) == 0) continue;
                stroke.place(kind, span.style, span.thickness, span.offset, span.scale, span.sizePx, top, bottom);
                final float y = baseline + above + span.shiftPx + stroke.center;
                for (int i = 0; i < count; i++) {
                    rule(canvas, intervals.start(i) + left, intervals.end(i) + left, y, span.style);
                }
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
