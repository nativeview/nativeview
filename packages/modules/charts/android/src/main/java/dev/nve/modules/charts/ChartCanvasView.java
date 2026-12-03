package dev.nve.modules.charts;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.view.View;
import java.util.List;

/**
 * Zero-AndroidX Android {@link View} and reusable {@link Canvas} chart renderer supporting all 7
 * {@link ChartModel.Kind} visualizations.
 *
 * <p>Can be mounted directly in classic Android view hierarchies or called via
 * {@link #drawChart(Canvas, ChartModel, float, float)} inside a Jetpack Compose {@code Canvas}
 * {@code drawIntoCanvas { drawChart(it.nativeCanvas, model, size.width, size.height) }}.
 */
public final class ChartCanvasView extends View {
    private ChartModel model;

    public ChartCanvasView(Context context) {
        super(context);
    }

    public void setModel(ChartModel model) {
        this.model = model;
        if (model != null) {
            final String desc = !model.ariaLabel.isEmpty()
                    ? model.ariaLabel
                    : (!model.title.isEmpty() ? model.title : model.spec.kind.name() + " chart");
            setContentDescription(desc);
        } else {
            setContentDescription(null);
        }
        invalidate();
    }

    public ChartModel getModel() {
        return model;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        if (model != null && getWidth() > 0 && getHeight() > 0) {
            drawChart(canvas, model, getWidth(), getHeight());
        }
    }

    /** Renders {@code model} into {@code canvas} within {@code (0, 0, width, height)}. */
    public static void drawChart(Canvas canvas, ChartModel model, float width, float height) {
        if (canvas == null || model == null || width <= 0f || height <= 0f) return;
        final ChartModel.Spec spec = model.spec;
        final ChartModel.Palette pal = model.palette;
        final ChartLayout.Rect plot = ChartLayout.computePlotRect(spec, width, height);

        final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        textPaint.setTextSize(11f);
        textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));

        // Background
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(pal.colorArgb(ChartModel.ColorSlot.BG));
        canvas.drawRect(0f, 0f, width, height, paint);

        switch (spec.kind) {
            case BAR:
            case STACKED_BAR:
                drawBars(canvas, spec, pal, plot, paint, textPaint);
                break;
            case LINE:
            case AREA:
            case SPARKLINE:
                drawLineArea(canvas, spec, pal, plot, paint, textPaint);
                break;
            case TREEMAP:
                drawTreemap(canvas, spec, pal, plot, paint, textPaint);
                break;
            case HEATMAP:
                drawHeatmap(canvas, spec, pal, plot, paint, textPaint);
                break;
        }
    }

    private static void drawAxesAndGrid(
            Canvas canvas, ChartModel.Spec spec, ChartModel.Palette pal,
            ChartLayout.Rect plot, ChartLayout.Axis axis, Paint paint, Paint textPaint) {
        if (spec.kind == ChartModel.Kind.SPARKLINE) return;
        final boolean horizBars = spec.horizontal && (spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR);
        if (spec.showGrid) {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(1f);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.GRID));
            for (ChartLayout.AxisTick t : axis.ticks) {
                if (horizBars) {
                    final float x = plot.x + t.position * plot.w;
                    canvas.drawLine(x, plot.y, x, plot.bottom(), paint);
                } else {
                    final float y = plot.bottom() - t.position * plot.h;
                    canvas.drawLine(plot.x, y, plot.right(), y, paint);
                }
            }
        }
        if (spec.showAxes) {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(1f);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.AXIS));
            canvas.drawLine(plot.x, plot.bottom(), plot.right(), plot.bottom(), paint);
            canvas.drawLine(plot.x, plot.y, plot.x, plot.bottom(), paint);

            textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
            textPaint.setTextAlign(Paint.Align.RIGHT);
            for (ChartLayout.AxisTick t : axis.ticks) {
                if (horizBars) {
                    textPaint.setTextAlign(Paint.Align.CENTER);
                    canvas.drawText(t.label, plot.x + t.position * plot.w, plot.bottom() + 14f, textPaint);
                } else {
                    final float y = plot.bottom() - t.position * plot.h;
                    canvas.drawText(t.label, plot.x - 6f, y + 4f, textPaint);
                }
            }
            if (!horizBars && !spec.xLabels.isEmpty()) {
                textPaint.setTextAlign(Paint.Align.CENTER);
                final int n = spec.xLabels.size();
                for (int i = 0; i < n; i++) {
                    final float x = (spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR)
                            ? plot.x + (i + 0.5f) * (plot.w / n)
                            : ChartLayout.lineXAt(i, n, plot);
                    canvas.drawText(spec.xLabels.get(i), x, plot.bottom() + 14f, textPaint);
                }
            }
        }
    }

    private static void drawReferenceLines(
            Canvas canvas, ChartModel.Spec spec, ChartModel.Palette pal,
            ChartLayout.Rect plot, ChartLayout.Axis axis, Paint paint, Paint textPaint) {
        final DashPathEffect dash = new DashPathEffect(new float[] {6f, 4f}, 0f);
        for (ChartModel.ReferenceLine ref : spec.referenceLines) {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(1.5f);
            paint.setColor(pal.colorArgb(ref.colorSlot));
            paint.setPathEffect(ref.dashed ? dash : null);
            final float frac = axis.map(ref.value);
            if (spec.horizontal || ref.axis == ChartModel.AXIS_X) {
                final float x = plot.x + frac * plot.w;
                canvas.drawLine(x, plot.y, x, plot.bottom(), paint);
                if (!ref.label.isEmpty()) {
                    textPaint.setColor(pal.colorArgb(ref.colorSlot));
                    textPaint.setTextAlign(Paint.Align.LEFT);
                    canvas.drawText(ref.label, x + 4f, plot.y + 12f, textPaint);
                }
            } else {
                final float y = plot.bottom() - frac * plot.h;
                canvas.drawLine(plot.x, y, plot.right(), y, paint);
                if (!ref.label.isEmpty()) {
                    textPaint.setColor(pal.colorArgb(ref.colorSlot));
                    textPaint.setTextAlign(Paint.Align.RIGHT);
                    canvas.drawText(ref.label, plot.right() - 4f, y - 4f, textPaint);
                }
            }
        }
        paint.setPathEffect(null);
    }

    private static void drawBars(
            Canvas canvas, ChartModel.Spec spec, ChartModel.Palette pal,
            ChartLayout.Rect plot, Paint paint, Paint textPaint) {
        final ChartLayout.Axis axis = ChartLayout.computeValueAxis(spec, 5);
        drawAxesAndGrid(canvas, spec, pal, plot, axis, paint, textPaint);
        final List<ChartLayout.BarRect> bars = ChartLayout.computeBars(spec, plot, axis);
        final RectF rf = new RectF();
        paint.setStyle(Paint.Style.FILL);
        for (ChartLayout.BarRect b : bars) {
            paint.setColor(pal.colorArgb(b.colorSlot));
            rf.set(b.rect.x, b.rect.y, b.rect.right(), b.rect.bottom());
            canvas.drawRoundRect(rf, 2f, 2f, paint);
        }
        drawReferenceLines(canvas, spec, pal, plot, axis, paint, textPaint);
    }

    private static void drawLineArea(
            Canvas canvas, ChartModel.Spec spec, ChartModel.Palette pal,
            ChartLayout.Rect plot, Paint paint, Paint textPaint) {
        final ChartLayout.Axis axis = ChartLayout.computeValueAxis(spec, 5);
        drawAxesAndGrid(canvas, spec, pal, plot, axis, paint, textPaint);
        final int cats = ChartLayout.categoryCount(spec);
        final DashPathEffect dash = new DashPathEffect(new float[] {6f, 4f}, 0f);
        final Path linePath = new Path();
        final Path areaPath = new Path();

        for (ChartModel.Series s : spec.series) {
            if (s.points.isEmpty()) continue;
            final int count = Math.max(cats, s.points.size());
            linePath.reset();
            areaPath.reset();
            boolean first = true;
            float firstX = plot.x, lastX = plot.x;
            for (int i = 0; i < s.points.size(); i++) {
                final float y = s.points.get(i).y;
                if (!Float.isFinite(y)) continue;
                final float px = ChartLayout.lineXAt(i, count, plot);
                final float py = plot.bottom() - axis.map(y) * plot.h;
                if (first) {
                    linePath.moveTo(px, py);
                    areaPath.moveTo(px, plot.bottom());
                    areaPath.lineTo(px, py);
                    firstX = px;
                    first = false;
                } else {
                    linePath.lineTo(px, py);
                    areaPath.lineTo(px, py);
                }
                lastX = px;
            }
            if (first) continue;
            final int argb = pal.colorArgb(s.colorSlot);
            if (spec.kind == ChartModel.Kind.AREA || s.areaFill) {
                areaPath.lineTo(lastX, plot.bottom());
                areaPath.lineTo(firstX, plot.bottom());
                areaPath.close();
                paint.setStyle(Paint.Style.FILL);
                paint.setPathEffect(null);
                paint.setColor((argb & 0x00FF_FFFF) | 0x3800_0000);
                canvas.drawPath(areaPath, paint);
            }
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(spec.kind == ChartModel.Kind.SPARKLINE ? 1.75f : 2f);
            paint.setColor(argb);
            paint.setPathEffect(s.dashed ? dash : null);
            canvas.drawPath(linePath, paint);
        }
        paint.setPathEffect(null);
        if (spec.kind != ChartModel.Kind.SPARKLINE) {
            drawReferenceLines(canvas, spec, pal, plot, axis, paint, textPaint);
        }
    }

    private static void drawTreemap(
            Canvas canvas, ChartModel.Spec spec, ChartModel.Palette pal,
            ChartLayout.Rect plot, Paint paint, Paint textPaint) {
        final ChartLayout.Treemap tm = ChartLayout.computeTreemap(spec, plot.w, plot.h);
        final RectF rf = new RectF();
        for (ChartLayout.TreemapGroupRect g : tm.groups) {
            final float gx = plot.x + g.normRect.x * plot.w;
            final float gy = plot.y + g.normRect.y * plot.h;
            final float gw = g.normRect.w * plot.w;
            final float gh = g.normRect.h * plot.h;
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.SURFACE));
            rf.set(gx, gy, gx + gw, gy + gh);
            canvas.drawRoundRect(rf, 4f, 4f, paint);
            if (g.showHeader) {
                textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                textPaint.setTextAlign(Paint.Align.LEFT);
                canvas.drawText(g.group.label, gx + 6f, gy + 14f, textPaint);
            }
        }
        for (ChartLayout.TreemapTileRect t : tm.tiles) {
            final float tx = plot.x + t.normRect.x * plot.w;
            final float ty = plot.y + t.normRect.y * plot.h;
            final float tw = t.normRect.w * plot.w;
            final float th = t.normRect.h * plot.h;
            final int argb = pal.colorArgb(t.item.colorSlot);
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(t.item.hatched ? ((argb & 0x00FF_FFFF) | 0x7300_0000) : argb);
            rf.set(tx, ty, tx + tw, ty + th);
            canvas.drawRoundRect(rf, 3f, 3f, paint);
            if (t.showLabel) {
                textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                textPaint.setTextAlign(Paint.Align.LEFT);
                canvas.drawText(t.item.label, tx + 4f, ty + 14f, textPaint);
                if (t.showDetail) {
                    textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
                    canvas.drawText(t.item.detail, tx + 4f, ty + 27f, textPaint);
                }
            }
        }
    }

    private static void drawHeatmap(
            Canvas canvas, ChartModel.Spec spec, ChartModel.Palette pal,
            ChartLayout.Rect plot, Paint paint, Paint textPaint) {
        final List<ChartLayout.HeatmapCellRect> cells = ChartLayout.computeHeatmap(spec, plot);
        final RectF rf = new RectF();
        for (ChartLayout.HeatmapCellRect c : cells) {
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(pal.colorArgb(c.cell.colorSlot));
            rf.set(c.rect.x, c.rect.y, c.rect.right(), c.rect.bottom());
            canvas.drawRoundRect(rf, 3f, 3f, paint);
            if (!c.cell.label.isEmpty()) {
                textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                textPaint.setTextAlign(Paint.Align.CENTER);
                canvas.drawText(c.cell.label, c.rect.x + c.rect.w * 0.5f, c.rect.y + c.rect.h * 0.5f + 4f, textPaint);
            }
        }
    }
}
