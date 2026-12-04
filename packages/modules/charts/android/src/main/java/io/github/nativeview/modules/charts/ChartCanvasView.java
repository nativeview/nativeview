package io.github.nativeview.modules.charts;

import android.content.Context;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.util.DisplayMetrics;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

/**
 * Zero-AndroidX Android {@link View} and reusable {@link Canvas} chart renderer supporting all 7
 * {@link ChartModel.Kind} visualizations with density-scaled typography and zero steady-state
 * per-frame allocations in {@link #onDraw(Canvas)}.
 *
 * <p>Can be mounted directly in classic Android view hierarchies or called via
 * {@link #drawChart(Canvas, ChartModel, float, float)} /
 * {@link #drawChart(Canvas, ChartModel, float, float, float)} inside a Jetpack Compose {@code Canvas}.
 */
public final class ChartCanvasView extends View {
    /** Listener invoked when the user taps a selectable treemap tile or heatmap cell. */
    @FunctionalInterface
    public interface OnSelectListener {
        void onSelect(ChartModel.Selection selection);
    }

    private ChartModel model;
    private OnSelectListener onSelectListener;
    private float touchDownX = Float.NaN;
    private float touchDownY = Float.NaN;
    private boolean trackingTap;
    private boolean tapCancelled;
    private final ChartRenderCache.DrawScratch scratch = new ChartRenderCache.DrawScratch();
    private ChartRenderCache cachedLayout;

    public ChartCanvasView(Context context) {
        super(context);
    }

    public void setModel(ChartModel model) {
        this.model = model;
        if (this.cachedLayout != null && (model == null || this.cachedLayout.spec != model.spec)) {
            this.cachedLayout = null;
        }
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

    public void setOnSelectListener(OnSelectListener listener) {
        this.onSelectListener = listener;
    }

    public OnSelectListener getOnSelectListener() {
        return onSelectListener;
    }

    @Override
    public boolean performClick() {
        return super.performClick();
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        final OnSelectListener listener = onSelectListener;
        final ChartModel m = model;
        if (event == null || listener == null || m == null) {
            return super.onTouchEvent(event);
        }
        final ChartModel.Kind kind = m.spec.kind;
        if (kind != ChartModel.Kind.TREEMAP && kind != ChartModel.Kind.HEATMAP) {
            return super.onTouchEvent(event);
        }
        final int w = getWidth();
        final int h = getHeight();
        if (w <= 0 || h <= 0) {
            return super.onTouchEvent(event);
        }
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                touchDownX = event.getX();
                touchDownY = event.getY();
                trackingTap = true;
                tapCancelled = false;
                return true;
            case MotionEvent.ACTION_MOVE:
                if (trackingTap && !tapCancelled) {
                    final float slop = resolveTouchSlop();
                    final float dx = event.getX() - touchDownX;
                    final float dy = event.getY() - touchDownY;
                    if (dx * dx + dy * dy > slop * slop) {
                        tapCancelled = true;
                    }
                }
                return true;
            case MotionEvent.ACTION_CANCEL:
                trackingTap = false;
                tapCancelled = true;
                return true;
            case MotionEvent.ACTION_UP: {
                final boolean wasTracking = trackingTap;
                final boolean cancelled = tapCancelled;
                trackingTap = false;
                tapCancelled = false;
                if (wasTracking && !cancelled) {
                    final ChartModel.Selection hit = ChartLayout.hitTestChart(
                            m.spec, w, h, event.getX(), event.getY(), resolveDensity());
                    if (hit != null) {
                        performClick();
                        listener.onSelect(hit);
                        return true;
                    }
                }
                return super.onTouchEvent(event);
            }
            default:
                return super.onTouchEvent(event);
        }
    }

    private float resolveTouchSlop() {
        final Context ctx = getContext();
        if (ctx != null) {
            final int slop = ViewConfiguration.get(ctx).getScaledTouchSlop();
            if (slop > 0) return slop;
        }
        return 8f * resolveDensity();
    }

    private float resolveDensity() {
        final Resources res = getResources();
        if (res == null) return 1f;
        final DisplayMetrics dm = res.getDisplayMetrics();
        return (dm != null && Float.isFinite(dm.density) && dm.density > 0f) ? dm.density : 1f;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        final int w = getWidth();
        final int h = getHeight();
        if (model == null || w <= 0 || h <= 0) return;
        final float d = resolveDensity();
        if (cachedLayout == null
                || cachedLayout.spec != model.spec
                || cachedLayout.width != w
                || cachedLayout.height != h
                || cachedLayout.density != d) {
            cachedLayout = ChartRenderCache.compute(model.spec, w, h, d);
        }
        render(canvas, cachedLayout, model.palette, model.selected, scratch);
    }

    /** Renders {@code model} into {@code canvas} within {@code (0, 0, width, height)} at 1x density. */
    public static void drawChart(Canvas canvas, ChartModel model, float width, float height) {
        drawChart(canvas, model, width, height, 1f);
    }

    /** Renders {@code model} into {@code canvas} within {@code (0, 0, width, height)} at {@code density}. */
    public static void drawChart(Canvas canvas, ChartModel model, float width, float height, float density) {
        if (canvas == null || model == null || width <= 0f || height <= 0f) return;
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        render(
                canvas,
                ChartRenderCache.compute(model.spec, width, height, d),
                model.palette,
                model.selected,
                new ChartRenderCache.DrawScratch());
    }

    static void render(
            Canvas canvas,
            ChartRenderCache layout,
            ChartModel.Palette pal,
            ChartModel.Selection selected,
            ChartRenderCache.DrawScratch s) {
        final ChartModel.Spec spec = layout.spec;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        textPaint.setTextSize(11f * d);
        textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));

        // Background
        paint.setPathEffect(null);
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(pal.colorArgb(ChartModel.ColorSlot.BG));
        canvas.drawRect(0f, 0f, layout.width, layout.height, paint);

        if (layout.hasLegend) {
            drawLegend(canvas, layout, pal, s);
        }

        switch (spec.kind) {
            case BAR:
            case STACKED_BAR:
                drawBars(canvas, layout, pal, s);
                break;
            case LINE:
            case AREA:
            case SPARKLINE:
                drawLineArea(canvas, layout, pal, s);
                break;
            case TREEMAP:
                drawTreemap(canvas, layout, pal, selected, s);
                break;
            case HEATMAP:
                drawHeatmap(canvas, layout, pal, selected, s);
                break;
            default:
                break;
        }
    }

    private static int scaleAlpha(int argb, float alphaScale) {
        final int a = Math.max(0, Math.min(255, Math.round(((argb >>> 24) & 0xFF) * alphaScale)));
        return (argb & 0x00FF_FFFF) | (a << 24);
    }

    private static void drawLegend(Canvas canvas, ChartRenderCache layout, ChartModel.Palette pal, ChartRenderCache.DrawScratch s) {
        final ChartModel.Spec spec = layout.spec;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        final float ly = 14f * d;
        final float swatch = 8f * d;
        final float r = 2f * d;
        float cx = layout.plot.x;

        canvas.save();
        canvas.clipRect(layout.plot.x, 0f, Math.max(layout.plot.x, layout.width - 8f * d), layout.plot.y);
        paint.setStyle(Paint.Style.FILL);
        paint.setPathEffect(null);
        textPaint.setTextSize(11f * d);
        textPaint.setTextAlign(Paint.Align.LEFT);
        textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));

        final int n = spec.series.size();
        for (int i = 0; i < n; i++) {
            final String name = layout.legendLabels[i];
            if (name.isEmpty()) continue;
            final ChartModel.Series series = spec.series.get(i);
            paint.setColor(pal.colorArgb(series.colorSlot));
            s.rectF.set(cx, ly - swatch * 0.5f, cx + swatch, ly + swatch * 0.5f);
            canvas.drawRoundRect(s.rectF, r, r, paint);
            cx += 12f * d;
            canvas.drawText(name, cx, ly + 4f * d, textPaint);
            cx += textPaint.measureText(name) + 14f * d;
        }
        canvas.restore();
    }

    private static void drawAxesAndGrid(Canvas canvas, ChartRenderCache layout, ChartModel.Palette pal, ChartRenderCache.DrawScratch s) {
        final ChartModel.Spec spec = layout.spec;
        if (spec.kind == ChartModel.Kind.SPARKLINE) return;
        final ChartLayout.Rect plot = layout.plot;
        final ChartLayout.Axis axis = layout.axis;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        final boolean horizBars = layout.horizBars;

        paint.setPathEffect(null);
        if (spec.showGrid) {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(1f * d);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.GRID));
            final int tc = axis.ticks.size();
            for (int i = 0; i < tc; i++) {
                final ChartLayout.AxisTick t = axis.ticks.get(i);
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
            paint.setStrokeWidth(1f * d);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.AXIS));
            canvas.drawLine(plot.x, plot.bottom(), plot.right(), plot.bottom(), paint);
            canvas.drawLine(plot.x, plot.y, plot.x, plot.bottom(), paint);

            textPaint.setTextSize(10f * d);
            textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
            final int tc = axis.ticks.size();
            for (int i = 0; i < tc; i++) {
                final ChartLayout.AxisTick t = axis.ticks.get(i);
                if (horizBars) {
                    textPaint.setTextAlign(Paint.Align.CENTER);
                    canvas.drawText(t.label, plot.x + t.position * plot.w, plot.bottom() + 14f * d, textPaint);
                } else {
                    textPaint.setTextAlign(Paint.Align.RIGHT);
                    final float y = plot.bottom() - t.position * plot.h;
                    canvas.drawText(t.label, plot.x - 6f * d, y + 3.5f * d, textPaint);
                }
            }
            if (horizBars && layout.horizBarLabels.length > 0) {
                final int cats = Math.max(1, layout.categories);
                final float slotH = plot.h / cats;
                textPaint.setTextSize(11f * d);
                textPaint.setTextAlign(Paint.Align.RIGHT);
                canvas.save();
                canvas.clipRect(0f, plot.y, Math.max(0f, plot.x - 2f * d), plot.bottom());
                for (int ci = 0; ci < layout.horizBarLabels.length; ci++) {
                    final String lbl = layout.horizBarLabels[ci];
                    if (lbl.isEmpty()) continue;
                    final float cy = plot.y + (ci + 0.5f) * slotH + 3.5f * d;
                    canvas.drawText(lbl, plot.x - 6f * d, cy, textPaint);
                }
                canvas.restore();
            } else if (!horizBars && !spec.xLabels.isEmpty()) {
                textPaint.setTextSize(10f * d);
                textPaint.setTextAlign(Paint.Align.CENTER);
                final int n = spec.xLabels.size();
                final boolean isBar = spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR;
                for (int k = 0; k < layout.xTickIndices.length; k++) {
                    final int i = layout.xTickIndices[k];
                    if (i < 0 || i >= n) continue;
                    final String lbl = spec.xLabels.get(i);
                    if (lbl.isEmpty()) continue;
                    final float x = isBar
                            ? plot.x + (i + 0.5f) * (plot.w / n)
                            : ChartLayout.lineXAt(i, n, plot);
                    canvas.drawText(lbl, x, plot.bottom() + 14f * d, textPaint);
                }
            }
        }
    }

    private static float mapCategoryAxis(ChartModel.Spec spec, int cats, float value) {
        if (cats <= 0 || !Float.isFinite(value)) return 0f;
        final float raw;
        if (spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR) {
            raw = (value + 0.5f) / cats;
        } else {
            raw = cats <= 1 ? 0.5f : (value / (cats - 1f));
        }
        return Math.max(0f, Math.min(1f, raw));
    }

    private static void drawReferenceLines(Canvas canvas, ChartRenderCache layout, ChartModel.Palette pal, ChartRenderCache.DrawScratch s) {
        final ChartModel.Spec spec = layout.spec;
        if (spec.referenceLines.isEmpty()) return;
        final ChartLayout.Rect plot = layout.plot;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        final DashPathEffect dash = s.dashEffect(d);
        final boolean horizBars = layout.horizBars;

        textPaint.setTextSize(10f * d);
        final int rc = spec.referenceLines.size();
        for (int i = 0; i < rc; i++) {
            final ChartModel.ReferenceLine ref = spec.referenceLines.get(i);
            if (!Float.isFinite(ref.value)) continue;
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(1.5f * d);
            paint.setColor(pal.colorArgb(ref.colorSlot));
            paint.setPathEffect(ref.dashed ? dash : null);

            final boolean drawVertical;
            final float frac;
            if (ref.axis == ChartModel.AXIS_X) {
                if (layout.categories <= 0) continue;
                frac = mapCategoryAxis(spec, layout.categories, ref.value);
                drawVertical = !horizBars;
            } else {
                if (spec.yScale == ChartModel.AxisScale.LOG10 && ref.value <= 0f) continue;
                frac = layout.axis.map(ref.value);
                drawVertical = horizBars;
            }

            if (drawVertical) {
                final float x = plot.x + frac * plot.w;
                canvas.drawLine(x, plot.y, x, plot.bottom(), paint);
                if (!ref.label.isEmpty()) {
                    textPaint.setColor(pal.colorArgb(ref.colorSlot));
                    textPaint.setTextAlign(Paint.Align.LEFT);
                    canvas.drawText(ref.label, x + 4f * d, plot.y + 12f * d, textPaint);
                }
            } else {
                final float y = (ref.axis == ChartModel.AXIS_X)
                        ? plot.y + frac * plot.h
                        : plot.bottom() - frac * plot.h;
                canvas.drawLine(plot.x, y, plot.right(), y, paint);
                if (!ref.label.isEmpty()) {
                    textPaint.setColor(pal.colorArgb(ref.colorSlot));
                    textPaint.setTextAlign(Paint.Align.RIGHT);
                    canvas.drawText(ref.label, plot.right() - 4f * d, y - 4f * d, textPaint);
                }
            }
        }
        paint.setPathEffect(null);
    }

    private static void drawBars(Canvas canvas, ChartRenderCache layout, ChartModel.Palette pal, ChartRenderCache.DrawScratch s) {
        drawAxesAndGrid(canvas, layout, pal, s);
        final float r = 2f * layout.density;
        final Paint paint = s.paint;
        paint.setStyle(Paint.Style.FILL);
        paint.setPathEffect(null);
        final int bc = layout.bars.size();
        for (int i = 0; i < bc; i++) {
            final ChartLayout.BarRect b = layout.bars.get(i);
            paint.setColor(pal.colorArgb(b.colorSlot));
            s.rectF.set(b.rect.x, b.rect.y, b.rect.right(), b.rect.bottom());
            canvas.drawRoundRect(s.rectF, r, r, paint);
        }
        drawReferenceLines(canvas, layout, pal, s);
    }

    private static void drawLineArea(Canvas canvas, ChartRenderCache layout, ChartModel.Palette pal, ChartRenderCache.DrawScratch s) {
        final ChartModel.Spec spec = layout.spec;
        drawAxesAndGrid(canvas, layout, pal, s);
        final ChartLayout.Rect plot = layout.plot;
        final ChartLayout.Axis axis = layout.axis;
        final float d = layout.density;
        final boolean isLog = spec.yScale == ChartModel.AxisScale.LOG10;
        final Paint paint = s.paint;
        final DashPathEffect dash = s.dashEffect(d);
        final Path linePath = s.linePath;
        final Path areaPath = s.areaPath;

        final int sc = spec.series.size();
        for (int si = 0; si < sc; si++) {
            final ChartModel.Series series = spec.series.get(si);
            final int pCount = series.points.size();
            if (pCount == 0) continue;
            final int count = Math.max(layout.categories, pCount);
            linePath.reset();
            areaPath.reset();
            int plotted = 0;
            float firstX = plot.x, firstY = plot.bottom(), lastX = plot.x;
            for (int i = 0; i < pCount; i++) {
                final float y = series.points.get(i).y;
                if (!Float.isFinite(y) || (isLog && y <= 0f)) continue;
                final float px = ChartLayout.lineXAt(i, count, plot);
                final float py = plot.bottom() - axis.map(y) * plot.h;
                if (plotted == 0) {
                    linePath.moveTo(px, py);
                    areaPath.moveTo(px, plot.bottom());
                    areaPath.lineTo(px, py);
                    firstX = px;
                    firstY = py;
                } else {
                    linePath.lineTo(px, py);
                    areaPath.lineTo(px, py);
                }
                lastX = px;
                plotted++;
            }
            if (plotted == 0) continue;
            final int argb = pal.colorArgb(series.colorSlot);
            if (plotted == 1) {
                paint.setStyle(Paint.Style.FILL);
                paint.setPathEffect(null);
                paint.setColor(argb);
                canvas.drawCircle(firstX, firstY, 3f * d, paint);
                continue;
            }
            if (spec.kind == ChartModel.Kind.AREA || series.areaFill) {
                areaPath.lineTo(lastX, plot.bottom());
                areaPath.lineTo(firstX, plot.bottom());
                areaPath.close();
                paint.setStyle(Paint.Style.FILL);
                paint.setPathEffect(null);
                paint.setColor((argb & 0x00FF_FFFF) | 0x3800_0000);
                canvas.drawPath(areaPath, paint);
            }
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth((spec.kind == ChartModel.Kind.SPARKLINE ? 1.75f : 2f) * d);
            paint.setColor(argb);
            paint.setPathEffect(series.dashed ? dash : null);
            canvas.drawPath(linePath, paint);
        }
        paint.setPathEffect(null);
        if (spec.kind != ChartModel.Kind.SPARKLINE) {
            drawReferenceLines(canvas, layout, pal, s);
        }
    }

    private static void drawTreemap(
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
            canvas.drawRoundRect(s.rectF, 4f * d, 4f * d, paint);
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
        final float tileRadius = 3f * d;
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
                paint.setColor((argb & 0x00FF_FFFF) | 0x6100_0000);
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

    private static void drawHeatmap(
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
        final float r = 3f * d;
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
}
