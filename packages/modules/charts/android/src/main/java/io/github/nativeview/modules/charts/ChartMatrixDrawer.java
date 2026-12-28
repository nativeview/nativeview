package io.github.nativeview.modules.charts;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import java.util.List;

/**
 * Package-private treemap and heatmap {@link Canvas} drawing passes for {@link ChartCanvasView}.
 */
final class ChartMatrixDrawer {
    private ChartMatrixDrawer() {}

    static int scaleAlpha(int argb, float alphaScale) {
        final int a = Math.max(0, Math.min(255, Math.round(((argb >>> 24) & 0xFF) * alphaScale)));
        return (argb & 0x00FF_FFFF) | (a << 24);
    }

    static void drawTreemap(
            Canvas canvas,
            ChartRenderCache layout,
            ChartModel.Palette pal,
            ChartModel.Selection selected,
            ChartRenderCache.DrawScratch s) {
        final ChartLayout.Rect plot = layout.plot;
        final ChartLayout.Treemap tm = layout.treemap;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        paint.setPathEffect(null);

        final int gc = tm.groups.size();
        for (int i = 0; i < gc; i++) {
            final ChartLayout.TreemapGroupRect g = tm.groups.get(i);
            final float gx = plot.x + g.normRect.x * plot.w;
            final float gy = plot.y + g.normRect.y * plot.h;
            final float gw = g.normRect.w * plot.w;
            final float gh = g.normRect.h * plot.h;
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.SURFACE));
            s.rectF.set(gx, gy, gx + gw, gy + gh);
            canvas.drawRoundRect(s.rectF, 6f * d, 6f * d, paint);
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(1f * d);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.GRID));
            canvas.drawRoundRect(s.rectF, 6f * d, 6f * d, paint);
            if (g.showHeader) {
                final String hdr = layout.treemapGroupLabels[i];
                if (!hdr.isEmpty()) {
                    canvas.save();
                    canvas.clipRect(s.rectF);
                    textPaint.setTextSize(10f * d);
                    textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                    textPaint.setTextAlign(Paint.Align.LEFT);
                    canvas.drawText(hdr, gx + 6f * d, gy + 14f * d, textPaint);
                    canvas.restore();
                }
            }
        }
        final float hatchStep = 10f * d;
        final float tileRadius = 4f * d;
        final int focusArgb = pal.colorArgb(ChartModel.ColorSlot.FOCUS);
        final int tc = tm.tiles.size();
        for (int i = 0; i < tc; i++) {
            final ChartLayout.TreemapTileRect t = tm.tiles.get(i);
            final float tx = plot.x + t.normRect.x * plot.w;
            final float ty = plot.y + t.normRect.y * plot.h;
            final float tw = t.normRect.w * plot.w;
            final float th = t.normRect.h * plot.h;
            final boolean isSelected = selected != null
                    && selected.groupIdx == t.groupIdx
                    && selected.itemIdx == t.itemIdx;
            final int argb = pal.colorArgb(t.item.colorSlot);
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(scaleAlpha(argb, isSelected ? 0.38f : 0.22f));
            s.rectF.set(tx, ty, tx + tw, ty + th);
            canvas.drawRoundRect(s.rectF, tileRadius, tileRadius, paint);
            if (t.item.hatched && tw > 1f && th > 1f) {
                paint.setStyle(Paint.Style.STROKE);
                paint.setStrokeWidth(1.5f * d);
                paint.setColor(scaleAlpha(argb, 0.38f));
                canvas.save();
                canvas.clipRect(s.rectF);
                for (float off = -th; off < tw + th; off += hatchStep) {
                    canvas.drawLine(tx + off, ty + th, tx + off + th, ty, paint);
                }
                canvas.restore();
            }
            if (tw >= 1f && th >= 1f) {
                paint.setStyle(Paint.Style.STROKE);
                if (isSelected) {
                    paint.setStrokeWidth(2.25f * d);
                    paint.setColor(focusArgb);
                } else {
                    paint.setStrokeWidth(1f * d);
                    paint.setColor(scaleAlpha(argb, 0.75f));
                }
                canvas.drawRoundRect(s.rectF, tileRadius, tileRadius, paint);
            }
            if (t.showLabel) {
                canvas.save();
                canvas.clipRect(s.rectF);
                textPaint.setTextSize(11f * d);
                textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                textPaint.setTextAlign(Paint.Align.LEFT);
                canvas.drawText(layout.treemapTileLabels[i], tx + 4f * d, ty + 14f * d, textPaint);
                if (t.showDetail && !layout.treemapTileDetails[i].isEmpty()) {
                    textPaint.setTextSize(9.5f * d);
                    textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
                    canvas.drawText(layout.treemapTileDetails[i], tx + 4f * d, ty + 27f * d, textPaint);
                }
                canvas.restore();
            }
        }
    }

    static void drawHeatmap(
            Canvas canvas,
            ChartRenderCache layout,
            ChartModel.Palette pal,
            ChartModel.Selection selected,
            ChartRenderCache.DrawScratch s) {
        final ChartLayout.Rect plot = layout.plot;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        paint.setPathEffect(null);

        // Y-axis row labels
        if (layout.heatmapYLabels.length > 0 && layout.hmRows > 0) {
            textPaint.setTextSize(10f * d);
            textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
            textPaint.setTextAlign(Paint.Align.RIGHT);
            canvas.save();
            canvas.clipRect(0f, plot.y, Math.max(0f, plot.x - 2f * d), plot.bottom());
            for (int ri = 0; ri < layout.heatmapYLabels.length; ri++) {
                final String lbl = layout.heatmapYLabels[ri];
                if (lbl.isEmpty()) continue;
                final float cy = plot.y + ri * (layout.hmCellH + layout.hmGap) + layout.hmCellH * 0.5f + 3.5f * d;
                canvas.drawText(lbl, plot.x - 6f * d, cy, textPaint);
            }
            canvas.restore();
        }

        // X-axis column labels
        if (layout.heatmapXLabels.length > 0 && layout.hmCols > 0) {
            textPaint.setTextSize(10f * d);
            textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
            textPaint.setTextAlign(Paint.Align.CENTER);
            for (int k = 0; k < layout.hmXTickIndices.length; k++) {
                final int ci = layout.hmXTickIndices[k];
                if (ci < 0 || ci >= layout.heatmapXLabels.length) continue;
                final String lbl = layout.heatmapXLabels[ci];
                if (lbl.isEmpty()) continue;
                final float cx = plot.x + ci * (layout.hmCellW + layout.hmGap) + layout.hmCellW * 0.5f;
                canvas.drawText(lbl, cx, plot.bottom() + 14f * d, textPaint);
            }
        }

        // Cells + clipped/truncated text
        final float r = 4f * d;
        final int focusArgb = pal.colorArgb(ChartModel.ColorSlot.FOCUS);
        final int cc = layout.heatmap.size();
        for (int i = 0; i < cc; i++) {
            final ChartLayout.HeatmapCellRect c = layout.heatmap.get(i);
            final boolean isSelected = selected != null
                    && selected.groupIdx == c.cell.row
                    && selected.itemIdx == c.cell.col;
            final int argb = pal.colorArgb(c.cell.colorSlot);
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(scaleAlpha(argb, isSelected ? 0.42f : 0.28f));
            s.rectF.set(c.rect.x, c.rect.y, c.rect.right(), c.rect.bottom());
            canvas.drawRoundRect(s.rectF, r, r, paint);
            if (c.rect.w >= 1f && c.rect.h >= 1f) {
                paint.setStyle(Paint.Style.STROKE);
                if (isSelected) {
                    paint.setStrokeWidth(2.25f * d);
                    paint.setColor(focusArgb);
                } else {
                    paint.setStrokeWidth(1f * d);
                    paint.setColor(scaleAlpha(argb, 0.80f));
                }
                canvas.drawRoundRect(s.rectF, r, r, paint);
            }
            final String lbl = layout.heatmapCellLabels[i];
            if (!lbl.isEmpty()) {
                canvas.save();
                canvas.clipRect(s.rectF);
                textPaint.setTextSize(10f * d);
                textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                textPaint.setTextAlign(Paint.Align.CENTER);
                canvas.drawText(lbl, c.rect.x + c.rect.w * 0.5f, c.rect.y + c.rect.h * 0.5f + 3.5f * d, textPaint);
                canvas.restore();
            }
        }
    }

    static void drawPieOrDonut(
            Canvas canvas,
            ChartRenderCache layout,
            ChartModel.Palette pal,
            ChartModel.Selection selected,
            ChartRenderCache.DrawScratch s) {
        final ChartModel.Spec spec = layout.spec;
        if (spec.series.isEmpty()) return;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        final float cx = layout.plot.x + layout.plot.w * 0.5f;
        final float cy = layout.plot.y + layout.plot.h * 0.5f;
        final float rOut = Math.max(1f, Math.min(layout.plot.w, layout.plot.h) * 0.5f - 4f * d);
        final float ratio = Math.max(
                0f,
                Math.min(0.95f, spec.hasPieConfig ? spec.innerRadiusRatio : (spec.kind == ChartModel.Kind.DONUT ? 0.58f : 0f)));
        double tot = 0.0;
        int active = 0;
        final List<ChartModel.DataPoint> pts = spec.series.get(0).points;
        for (int i = 0; i < pts.size(); i++) {
            final float y = pts.get(i).y;
            if (Float.isFinite(y) && y > 0f) {
                tot += y;
                active++;
            }
        }
        final float padDeg = active > 1
                ? Math.min(Math.max(0f, Math.min(45f, spec.paddingAngle)), (360f / active) * 0.45f)
                : 0f;
        float ang = -90f;
        final float rIn = rOut * ratio;
        final int focusArgb = pal.colorArgb(ChartModel.ColorSlot.FOCUS);
        final Path slicePath = s.linePath;
        final RectF innerRect = s.innerRectF;
        innerRect.set(cx - rIn, cy - rIn, cx + rIn, cy + rIn);
        s.rectF.set(cx - rOut, cy - rOut, cx + rOut, cy + rOut);
        paint.setPathEffect(null);
        for (int i = 0; tot > 0.0 && i < pts.size(); i++) {
            final ChartModel.DataPoint pt = pts.get(i);
            if (!Float.isFinite(pt.y) || pt.y <= 0f) continue;
            final float sw = (float) ((pt.y / tot) * 360.0);
            final float hp = Math.min(padDeg * 0.5f, sw * 0.35f);
            final float startDeg = ang + hp;
            final float sweepDeg = Math.max(0f, sw - hp * 2f);
            final boolean isSel = selected != null && selected.groupIdx == 0 && selected.itemIdx == i;
            final int fillArgb = pal.colorArgb(pt.colorSlot != null ? pt.colorSlot : ChartModel.ColorSlot.fromWire(i % 6));
            if (rIn > 0.5f) {
                slicePath.reset();
                if (active == 1 && sweepDeg >= 359.5f) {
                    slicePath.setFillType(Path.FillType.EVEN_ODD);
                    slicePath.addCircle(cx, cy, rOut, Path.Direction.CW);
                    slicePath.addCircle(cx, cy, rIn, Path.Direction.CW);
                } else {
                    slicePath.setFillType(Path.FillType.WINDING);
                    slicePath.arcTo(s.rectF, startDeg, sweepDeg, true);
                    slicePath.arcTo(innerRect, startDeg + sweepDeg, -sweepDeg, false);
                    slicePath.close();
                }
                paint.setStyle(Paint.Style.FILL);
                paint.setColor(fillArgb);
                canvas.drawPath(slicePath, paint);
                if (isSel) {
                    paint.setStyle(Paint.Style.STROKE);
                    paint.setStrokeWidth(2.25f * d);
                    paint.setColor(focusArgb);
                    canvas.drawPath(slicePath, paint);
                }
            } else {
                paint.setStyle(Paint.Style.FILL);
                paint.setColor(fillArgb);
                canvas.drawArc(s.rectF, startDeg, sweepDeg, true, paint);
                if (isSel) {
                    paint.setStyle(Paint.Style.STROKE);
                    paint.setStrokeWidth(2.25f * d);
                    paint.setColor(focusArgb);
                    canvas.drawArc(s.rectF, startDeg, sweepDeg, true, paint);
                }
            }
            ang += sw;
        }
        slicePath.setFillType(Path.FillType.WINDING);
        textPaint.setTextAlign(Paint.Align.CENTER);
        if (!spec.centerMetric.isEmpty()) {
            textPaint.setTextSize(14f * d);
            textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
            final float yOff = spec.centerLabel.isEmpty() ? 5f * d : -1f * d;
            canvas.drawText(spec.centerMetric, cx, cy + yOff, textPaint);
        }
        if (!spec.centerLabel.isEmpty()) {
            textPaint.setTextSize(10f * d);
            textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
            final float yOff = spec.centerMetric.isEmpty() ? 4f * d : 13f * d;
            canvas.drawText(spec.centerLabel, cx, cy + yOff, textPaint);
        }
    }

    static void appendMonotoneCubic(Path linePath, Path areaPath, int plotted, ChartRenderCache.DrawScratch s) {
        final int segs = plotted - 1;
        final float[] xs = s.cubicX, ys = s.cubicY, h = s.cubicH, sl = s.cubicSl, m = s.cubicM;
        for (int i = 0; i < segs; i++) {
            h[i] = xs[i + 1] - xs[i];
            sl[i] = Math.abs(h[i]) > 1e-6f ? (ys[i + 1] - ys[i]) / h[i] : 0f;
        }
        m[0] = sl[0];
        m[plotted - 1] = sl[segs - 1];
        for (int i = 1; i < segs; i++) {
            if (sl[i - 1] == 0f || sl[i] == 0f || (sl[i - 1] > 0f) != (sl[i] > 0f)) {
                m[i] = 0f;
            } else {
                final float w1 = 2f * h[i] + h[i - 1], w2 = h[i] + 2f * h[i - 1];
                final float den = w1 / sl[i - 1] + w2 / sl[i];
                m[i] = Math.abs(den) > 1e-9f ? (w1 + w2) / den : 0f;
            }
        }
        for (int i = 0; i < segs; i++) {
            if (Math.abs(sl[i]) <= 1e-9f) { m[i] = m[i + 1] = 0f; continue; }
            final float a = m[i] / sl[i], b = m[i + 1] / sl[i];
            if (a < 0f || b < 0f) { m[i] = m[i + 1] = 0f; continue; }
            final float sq = a * a + b * b;
            if (sq > 9f) {
                final float t = (float) (3.0 / Math.sqrt(sq));
                m[i] = t * a * sl[i];
                m[i + 1] = t * b * sl[i];
            }
        }
        for (int i = 0; i < segs; i++) {
            final float dx = h[i] / 3f;
            final float c1x = xs[i] + dx, c1y = ys[i] + m[i] * dx;
            final float c2x = xs[i + 1] - dx, c2y = ys[i + 1] - m[i + 1] * dx;
            linePath.cubicTo(c1x, c1y, c2x, c2y, xs[i + 1], ys[i + 1]);
            areaPath.cubicTo(c1x, c1y, c2x, c2y, xs[i + 1], ys[i + 1]);
        }
    }
}
