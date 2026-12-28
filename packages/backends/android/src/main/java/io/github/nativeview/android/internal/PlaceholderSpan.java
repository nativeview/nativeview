package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.text.StaticLayout;
import android.text.style.ReplacementSpan;
import io.github.nativeview.host.ParagraphRuns;
import io.github.nativeview.host.ParagraphView;

/**
 * Invisible inline placeholder span reserving exact `(width, height)` for an embedded widget box
 * (`Display::InlineBlock` / `Display::InlineFlex`, `NV_TEXT_RUN_FLAG_PLACEHOLDER`) inside a
 * wrapping Android {@link android.text.StaticLayout} / {@link NvTextView}.
 */
final class PlaceholderSpan extends ReplacementSpan {
    static final int TEXT_RUN_FLAG_PLACEHOLDER = 1;

    private final int widthPx;
    private final int ascentPx;
    private final int descentPx;

    PlaceholderSpan(float widthDp, float heightDp, int verticalAlign, float density, float fontScale) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final float w = Float.isFinite(widthDp) && widthDp > 0f ? widthDp * d : 0f;
        final float h = Float.isFinite(heightDp) && heightDp > 0f ? heightDp * d : 0f;
        this.widthPx = (int) Math.ceil(w);
        final int totalH = (int) Math.ceil(h);
        final int asc = ascentForAlign(totalH, verticalAlign);
        this.ascentPx = -asc;
        this.descentPx = Math.max(0, totalH - asc);
    }

    static int ascentForAlign(int totalH, int verticalAlign) {
        switch (verticalAlign) {
            case 2: return Math.round(totalH * 0.65f);              // Middle
            case 3: case 4: case 7: return Math.round(totalH * 0.80f); // Bottom / Sub / TextBottom
            case 1: case 5: case 6: return Math.round(totalH * 0.85f); // Top / Super / TextTop
            default: return totalH;                                 // Baseline
        }
    }

    /**
     * Extracts paragraph-content-local placeholder boxes (dp) from {@code layout} so Android Views
     * widget placement matches the painted {@code PlaceholderSpan} holes across wrapped lines and RTL.
     */
    static int extractLayoutPlaceholders(
            ParagraphView v, StaticLayout layout, float density, int[] outNodeIds, float[] outRects) {
        if (layout == null || outNodeIds == null || outRects == null) return 0;
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final int cap = Math.min(outNodeIds.length, outRects.length / 4);
        final int textLen = layout.getText().length();
        final int maxLines = v.maxLines();
        final int visibleLines = maxLines > 0 ? Math.min(maxLines, layout.getLineCount()) : layout.getLineCount();
        final int visibleEnd = visibleLines > 0 ? layout.getLineEnd(visibleLines - 1) : 0;
        final int limit = Math.min(textLen, visibleEnd);
        int u16 = 0;
        int written = 0;
        final int runCount = v.runCount();
        for (int k = 0; k < runCount && written < cap; k++) {
            final boolean isPh = (v.runFlags(k) & TEXT_RUN_FLAG_PLACEHOLDER) != 0;
            final int runLen = isPh ? 1 : v.runText(k).length();
            if (isPh && u16 < limit) {
                final int line = layout.getLineForOffset(u16);
                final float pw = Float.isFinite(v.runFontSize(k)) && v.runFontSize(k) > 0f ? v.runFontSize(k) : 0f;
                final float ph = Float.isFinite(v.runLineHeight(k)) && v.runLineHeight(k) > 0f ? v.runLineHeight(k) : 0f;
                final float prim = layout.getPrimaryHorizontal(u16);
                final boolean rtl = layout.isRtlCharAt(u16);
                final float xPx = rtl ? (prim - pw * d) : prim;
                final int asc = ascentForAlign((int) Math.ceil(ph * d), v.runLineHeightUnit(k));
                final float yPx = layout.getLineBaseline(line) - asc;
                outNodeIds[written] = v.runNodeId(k);
                final int base = written * 4;
                outRects[base] = xPx / d;
                outRects[base + 1] = yPx / d;
                outRects[base + 2] = pw;
                outRects[base + 3] = ph;
                written++;
            }
            u16 += runLen;
        }
        return written;
    }

    /** First non-placeholder run index in {@code v}, or {@code -1} when every run is a placeholder. */
    static int firstTextRunIndex(ParagraphView v) {
        for (int k = 0, n = v.runCount(); k < n; k++) {
            if ((v.runFlags(k) & TEXT_RUN_FLAG_PLACEHOLDER) == 0) return k;
        }
        return -1;
    }

    /** First non-placeholder run index in {@code p}, or {@code -1} when every run is a placeholder. */
    static int firstTextRunIndex(ParagraphRuns p) {
        for (int k = 0, n = p.size(); k < n; k++) {
            if ((p.flags[k] & TEXT_RUN_FLAG_PLACEHOLDER) == 0) return k;
        }
        return -1;
    }

    @Override
    public int getSize(Paint paint, CharSequence text, int start, int end, Paint.FontMetricsInt fm) {
        if (fm != null) {
            if (ascentPx < fm.ascent) fm.ascent = ascentPx;
            if (ascentPx < fm.top) fm.top = ascentPx;
            if (descentPx > fm.descent) fm.descent = descentPx;
            if (descentPx > fm.bottom) fm.bottom = descentPx;
        }
        return widthPx;
    }

    @Override
    public void draw(Canvas canvas, CharSequence text, int start, int end, float x, int top, int y, int bottom, Paint paint) {
        // Embedded widget child view renders at its laid-out box coordinates; never draw U+FFFC.
    }
}
