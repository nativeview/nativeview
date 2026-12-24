package io.github.nativeview.modules.charts;

import android.content.Context;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.util.DisplayMetrics;
import android.view.GestureDetector;
import android.view.MotionEvent;
import android.view.View;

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
    private final GestureDetector tapDetector;
    private boolean touchActive;
    private final ChartRenderCache.DrawScratch scratch = new ChartRenderCache.DrawScratch();
    private ChartRenderCache cachedLayout;

    public ChartCanvasView(Context context) {
        super(context);
        tapDetector = new GestureDetector(context, new GestureDetector.SimpleOnGestureListener() {
            @Override
            public boolean onDown(MotionEvent e) {
                return true;
            }

            @Override
            public boolean onSingleTapUp(MotionEvent e) {
                final OnSelectListener listener = onSelectListener;
                final ChartModel m = model;
                final int w = getWidth();
                final int h = getHeight();
                if (listener == null || m == null || w <= 0 || h <= 0) {
                    return false;
                }
                final ChartModel.Selection hit = ChartLayout.hitTestChart(
                        m.spec, w, h, e.getX(), e.getY(), resolveDensity());
                if (hit == null) {
                    return false;
                }
                performClick();
                listener.onSelect(hit);
                return true;
            }
        });
        tapDetector.setIsLongpressEnabled(false);
    }

    private void cancelActiveTouch() {
        if (!touchActive) {
            return;
        }
        touchActive = false;
        final MotionEvent cancel = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_CANCEL, 0f, 0f, 0);
        try {
            tapDetector.onTouchEvent(cancel);
        } finally {
            cancel.recycle();
        }
    }

    public void setModel(ChartModel model) {
        final ChartModel.Kind prevKind = this.model != null ? this.model.spec.kind : null;
        final ChartModel.Kind nextKind = model != null ? model.spec.kind : null;
        if (nextKind == null || nextKind != prevKind) {
            cancelActiveTouch();
        }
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

    @Override
    protected void onDetachedFromWindow() {
        cancelActiveTouch();
        super.onDetachedFromWindow();
    }

    public ChartModel getModel() {
        return model;
    }

    /** Convenience standalone setter using {@link ChartModel.Palette#DEFAULT_DARK}. */
    public void setSpec(ChartModel.Spec spec) {
        setSpec(spec, ChartModel.Palette.DEFAULT_DARK, null);
    }

    /** Convenience standalone setter taking a decoded spec and palette. */
    public void setSpec(ChartModel.Spec spec, ChartModel.Palette palette) {
        setSpec(spec, palette, null);
    }

    /** Convenience standalone setter taking a decoded spec, palette, and optional selection. */
    public void setSpec(
            ChartModel.Spec spec, ChartModel.Palette palette, ChartModel.Selection selected) {
        if (spec == null) {
            setModel(null);
            return;
        }
        final ChartModel.Palette resolved = palette != null ? palette : ChartModel.Palette.DEFAULT_DARK;
        setModel(new ChartModel(spec, resolved, "", "", selected));
    }

    /** Convenience standalone setter decoding flat binary {@code ChartSpec} bytes. */
    public void setSpecBytes(byte[] specBytes) {
        setSpecBytes(specBytes, ChartModel.Palette.DEFAULT_DARK);
    }

    /** Convenience standalone setter decoding flat binary {@code ChartSpec} bytes with a palette. */
    public void setSpecBytes(byte[] specBytes, ChartModel.Palette palette) {
        final ChartModel.Spec decoded =
                (specBytes == null || specBytes.length == 0) ? null : ChartModel.Spec.decode(specBytes);
        setSpec(decoded, palette, null);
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
        if (event == null) {
            return super.onTouchEvent(null);
        }
        final int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_CANCEL) {
            final boolean wasActive = touchActive;
            touchActive = false;
            if (wasActive) {
                tapDetector.onTouchEvent(event);
                return true;
            }
            return super.onTouchEvent(event);
        }
        final OnSelectListener listener = onSelectListener;
        final ChartModel m = model;
        if (listener == null || m == null) {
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
        if (action == MotionEvent.ACTION_DOWN) {
            touchActive = true;
        } else if (!touchActive) {
            return super.onTouchEvent(event);
        }
        final boolean handled = tapDetector.onTouchEvent(event);
        if (action == MotionEvent.ACTION_UP) {
            touchActive = false;
        }
        if (handled || action == MotionEvent.ACTION_MOVE) {
            return true;
        }
        return super.onTouchEvent(event);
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

        // Background (rounded rect matching Skia, SVG, C++, Apple, SwiftUI, and Flutter)
        paint.setPathEffect(null);
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(pal.colorArgb(ChartModel.ColorSlot.BG));
        final float bgRadius = Math.min(6f * d, Math.min(layout.width, layout.height) * 0.5f);
        s.rectF.set(0f, 0f, layout.width, layout.height);
        canvas.drawRoundRect(s.rectF, bgRadius, bgRadius, paint);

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
                ChartMatrixDrawer.drawTreemap(canvas, layout, pal, selected, s);
                break;
            case HEATMAP:
                ChartMatrixDrawer.drawHeatmap(canvas, layout, pal, selected, s);
                break;
            default:
                break;
        }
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
        final float maxRadius = 3f * layout.density;
        final Paint paint = s.paint;
        paint.setStyle(Paint.Style.FILL);
        paint.setPathEffect(null);
        final int bc = layout.bars.size();
        for (int i = 0; i < bc; i++) {
            final ChartLayout.BarRect b = layout.bars.get(i);
            final float r = Math.min(Math.min(b.rect.w, b.rect.h), maxRadius);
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
                paint.setColor(ChartMatrixDrawer.scaleAlpha(argb, 0.16f));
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
}
