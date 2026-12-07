package io.github.nativeview.modules.canvas;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;

import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.ResourcePaintTableCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.canvas.generated.NvCanvasTables;

import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.canvas}: prepares
 * {@code nv.res.draw_list} payloads table-major from {@link NvCanvasTables} into per-node
 * reusable direct buffers (zero steady-state allocations once warm) and streams validated ops onto
 * {@link Canvas} inside the shared container-capable {@code NvAndroidPaintView}.
 */
public final class NvCanvasAndroidComponent implements NvAndroidPaintComponent, DrawList.Sink {
    private static final class Entry extends ResourcePaintTableCache.Entry {
        ByteBuffer drawList;
        ByteBuffer retainedBuffer;
    }

    private final Paint fillPaint = NvAndroidPaintComponent.newFillPaint();
    private final Paint strokePaint = NvAndroidPaintComponent.newStrokePaint();
    private final Path polyPath = new Path();
    private final RectF scratchRect = new RectF();
    private final ResourcePaintTableCache<Entry> cache = new ResourcePaintTableCache<>(Entry::new, this::bindRow);

    private Canvas activeCanvas;
    private int activeWidth;
    private int activeHeight;
    private float activeDensity = 1f;
    private boolean polyDrawn;
    private boolean polySingleDot;
    private float polyDotRadius;

    public NvCanvasAndroidComponent() {}

    @Override
    public Key64 tableKey() {
        return NvCanvasTables.Canvas.KEY;
    }

    @Override
    public NvPaintLayer paintLayer() {
        return NvPaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        cache.clear();
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        cache.prepareBatch(scene, table, host, fullSync, invalidateNode);
    }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            FrameHost host,
            boolean forceResource) {
        final int resId = table.u32(row, NvCanvasTables.Canvas.DRAW_LIST);
        if (resId == entry.resourceId() && !forceResource && !scene.isResourceDirty(resId)) {
            return false;
        }
        cache.indexResource(entry, nodeId, resId);
        final ByteBuffer src = resId == 0 ? null : host.resource(resId);
        if (src == null || !host.resourceKind().equals(DrawList.KIND)) {
            final boolean had = entry.drawList != null;
            entry.drawList = null;
            return had;
        }
        return copyAndValidate(entry, src);
    }

    private static boolean copyAndValidate(Entry entry, ByteBuffer src) {
        final int length = src.remaining();
        if (length < DrawList.HEADER_SIZE || (length & 3) != 0) {
            final boolean had = entry.drawList != null;
            entry.drawList = null;
            return had;
        }
        if (entry.retainedBuffer == null || entry.retainedBuffer.capacity() < length) {
            final int alloc = Math.max(length, entry.retainedBuffer != null ? entry.retainedBuffer.capacity() << 1 : 256);
            entry.retainedBuffer = ByteBuffer.allocateDirect(alloc).order(ByteOrder.LITTLE_ENDIAN);
        }
        ((Buffer) entry.retainedBuffer).clear();
        entry.retainedBuffer.put(src.duplicate());
        if (DrawList.validate(entry.retainedBuffer, 0, length) != null) {
            final boolean had = entry.drawList != null;
            entry.drawList = null;
            return had;
        }
        entry.drawList = entry.retainedBuffer;
        return true;
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = cache.get(nodeId);
        if (entry == null || entry.drawList == null) return;
        stream(canvas, widthPx, heightPx, density, entry.drawList);
    }

    /** Validates and paints {@code src} directly onto {@code canvas}; returns {@code null} on success. */
    public DrawList.Error draw(Canvas canvas, int widthPx, int heightPx, float density, ByteBuffer src) {
        if (src == null) return DrawList.Error.TRUNCATED;
        final int pos = src.position();
        final int len = src.remaining();
        final DrawList.Error err = DrawList.validate(src, pos, len);
        if (err != null) return err;
        stream(canvas, widthPx, heightPx, density, src, pos);
        return null;
    }

    private void stream(Canvas c, int widthPx, int heightPx, float density, ByteBuffer validated) {
        stream(c, widthPx, heightPx, density, validated, 0);
    }

    private void stream(Canvas c, int widthPx, int heightPx, float density, ByteBuffer validated, int offset) {
        activeCanvas = c;
        activeWidth = widthPx;
        activeHeight = heightPx;
        activeDensity = Float.isFinite(density) && density > 0f ? density : 1f;
        try {
            DrawList.streamValidated(validated, offset, this);
        } finally {
            activeCanvas = null;
        }
    }

    private static boolean visible(int rgba) {
        return rgba >>> 24 != 0;
    }

    private void rect(float x, float y, float w, float h) {
        final float s = activeDensity;
        scratchRect.set(x * s, y * s, (x + Math.max(0.0f, w)) * s, (y + Math.max(0.0f, h)) * s);
    }

    @Override
    public void onClear(int rgba) {
        if (!visible(rgba)) return;
        fillPaint.setColor(Rgba.toArgb(rgba));
        activeCanvas.drawRect(0.0f, 0.0f, activeWidth, activeHeight, fillPaint);
    }

    @Override
    public void onFillRect(float x, float y, float w, float h, int rgba) {
        if (w <= 0.0f || h <= 0.0f || !visible(rgba)) return;
        fillPaint.setColor(Rgba.toArgb(rgba));
        rect(x, y, w, h);
        activeCanvas.drawRect(scratchRect, fillPaint);
    }

    @Override
    public void onFillRoundedRect(float x, float y, float w, float h, float radius, int rgba) {
        if (w <= 0.0f || h <= 0.0f || !visible(rgba)) return;
        fillPaint.setColor(Rgba.toArgb(rgba));
        final float r = Math.max(0.0f, radius) * activeDensity;
        rect(x, y, w, h);
        activeCanvas.drawRoundRect(scratchRect, r, r, fillPaint);
    }

    @Override
    public void onFillCircle(float cx, float cy, float radius, int rgba) {
        if (radius <= 0.0f || !visible(rgba)) return;
        fillPaint.setColor(Rgba.toArgb(rgba));
        activeCanvas.drawCircle(cx * activeDensity, cy * activeDensity, radius * activeDensity, fillPaint);
    }

    @Override
    public void onStrokeLine(float x0, float y0, float x1, float y1, float width, int rgba) {
        if (width <= 0.0f || !visible(rgba)) return;
        strokePaint.setColor(Rgba.toArgb(rgba));
        strokePaint.setStrokeWidth(width * activeDensity);
        activeCanvas.drawLine(
                x0 * activeDensity, y0 * activeDensity, x1 * activeDensity, y1 * activeDensity, strokePaint);
    }

    @Override
    public void onStrokePolylineStart(int pointCount, float width, int rgba) {
        final boolean vis = width > 0.0f && visible(rgba);
        polySingleDot = pointCount == 1 && vis;
        polyDrawn = pointCount >= 2 && vis;
        if (polySingleDot) {
            fillPaint.setColor(Rgba.toArgb(rgba));
            polyDotRadius = Math.max(width * 0.5f, 0.5f) * activeDensity;
            return;
        }
        if (!polyDrawn) return;
        polyPath.rewind();
        strokePaint.setColor(Rgba.toArgb(rgba));
        strokePaint.setStrokeWidth(width * activeDensity);
    }

    @Override
    public void onStrokePolylinePoint(int index, float x, float y) {
        if (polySingleDot) {
            if (index == 0) {
                activeCanvas.drawCircle(x * activeDensity, y * activeDensity, polyDotRadius, fillPaint);
            }
            return;
        }
        if (!polyDrawn) return;
        if (index == 0) {
            polyPath.moveTo(x * activeDensity, y * activeDensity);
        } else {
            polyPath.lineTo(x * activeDensity, y * activeDensity);
        }
    }

    @Override
    public void onStrokePolylineEnd() {
        if (polyDrawn) activeCanvas.drawPath(polyPath, strokePaint);
        polyDrawn = false;
        polySingleDot = false;
    }

    @Override
    public void onClipRect(float x, float y, float w, float h) {
        activeCanvas.save();
        rect(x, y, w, h);
        activeCanvas.clipRect(scratchRect);
    }

    @Override
    public void onRestoreClip() {
        activeCanvas.restore();
    }
}
