package dev.nve.modules.canvas;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;

import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.Rgba;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.modules.canvas.generated.NveCanvasTables;

import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.canvas}: prepares
 * {@code nve.res.draw_list} payloads table-major from {@link NveCanvasTables} into per-node
 * reusable direct buffers (zero steady-state allocations once warm) and streams validated ops onto
 * {@link Canvas} inside the shared container-capable {@code NveAndroidPaintView}.
 */
public final class NveCanvasAndroidComponent implements NveAndroidPaintComponent, DrawList.Sink {
    private static final class Entry {
        int resourceId;
        ByteBuffer drawList;
        ByteBuffer retainedBuffer;
        int boundPass;
    }

    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path polyPath = new Path();
    private final RectF scratchRect = new RectF();
    private final Map<Integer, Entry> entries = new HashMap<>();
    private final Map<Integer, List<Integer>> byResource = new HashMap<>();

    private int pass;
    private Canvas activeCanvas;
    private int activeWidth;
    private int activeHeight;
    private float activeDensity = 1f;
    private boolean polyDrawn;

    public NveCanvasAndroidComponent() {
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        strokePaint.setStrokeJoin(Paint.Join.ROUND);
    }

    @Override
    public Key64 tableKey() {
        return NveCanvasTables.Canvas.KEY;
    }

    @Override
    public NvePaintLayer paintLayer() {
        return NvePaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        entries.clear();
        byResource.clear();
        pass = 0;
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        if (++pass == 0) {
            pass = 1;
            for (Entry e : entries.values()) e.boundPass = 0;
        }
        if (fullSync) {
            final int rows = table.rowCount();
            final Map<Integer, Entry> prev = new HashMap<>(entries);
            entries.clear();
            byResource.clear();
            for (int r = 0; r < rows; r++) {
                final int nodeId = table.isSparse() ? table.owner(r) : scene.nodeId(r);
                if (nodeId == 0) continue;
                final Entry reused = prev.get(nodeId);
                final Entry entry = reused != null ? reused : new Entry();
                entry.resourceId = 0;
                entries.put(nodeId, entry);
                if (bindRow(entry, nodeId, table, r, scene, host, true)) {
                    invalidateNode.accept(nodeId);
                }
            }
            return;
        }
        for (int k = 0; k < scene.removedCount(); k++) dropNode(scene.removedId(k));
        for (int k = 0; k < table.detachedCount(); k++) dropNode(table.detachedOwner(k));
        final int tableDirty = table.dirtyCount();
        if (tableDirty > 0) {
            for (int k = 0; k < tableDirty; k++) {
                syncNode(table.dirtyOwner(k), table, scene, host, false, invalidateNode);
            }
        } else {
            final int slot = table.slot();
            for (int k = 0; k < scene.dirtyCount(); k++) {
                final int idx = scene.dirtyIndex(k);
                if (scene.hasTable(idx, slot)) {
                    syncNode(scene.nodeId(idx), table, scene, host, false, invalidateNode);
                }
            }
        }
        for (int k = 0; k < scene.dirtyResourceCount(); k++) {
            final int resId = scene.dirtyResource(k);
            final List<Integer> users = byResource.get(resId);
            if (users == null) continue;
            for (int u = 0; u < users.size(); u++) {
                final int nodeId = users.get(u);
                final Entry entry = entries.get(nodeId);
                if (entry == null || entry.boundPass == pass) continue;
                syncNode(nodeId, table, scene, host, true, invalidateNode);
            }
        }
    }

    private void syncNode(
            int nodeId,
            TableReader table,
            SceneReader scene,
            FrameHost host,
            boolean forceResource,
            IntConsumer invalidateNode) {
        final int idx = scene.resolve(nodeId);
        if (idx <= 0 || scene.isInline(idx)) {
            dropNode(nodeId);
            return;
        }
        final int row = scene.rowOf(table, idx);
        if (row < 0) {
            dropNode(nodeId);
            return;
        }
        Entry entry = entries.get(nodeId);
        final boolean created = entry == null;
        if (created) {
            entry = new Entry();
            entries.put(nodeId, entry);
        }
        if (bindRow(entry, nodeId, table, row, scene, host, forceResource || created)) {
            invalidateNode.accept(nodeId);
        }
    }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            FrameHost host,
            boolean forceResource) {
        final int resId = table.u32(row, NveCanvasTables.Canvas.DRAW_LIST);
        if (resId == entry.resourceId && !forceResource && !scene.isResourceDirty(resId)) {
            return false;
        }
        indexResource(entry, nodeId, resId);
        entry.boundPass = pass;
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

    private void dropNode(int nodeId) {
        final Entry removed = entries.remove(nodeId);
        if (removed != null) indexResource(removed, nodeId, 0);
    }

    private void indexResource(Entry entry, int nodeId, int nextResId) {
        if (entry.resourceId == nextResId) return;
        if (entry.resourceId != 0) {
            final List<Integer> users = byResource.get(entry.resourceId);
            if (users != null && users.remove(Integer.valueOf(nodeId)) && users.isEmpty()) {
                byResource.remove(entry.resourceId);
            }
        }
        entry.resourceId = nextResId;
        if (nextResId != 0) {
            byResource.computeIfAbsent(nextResId, k -> new ArrayList<>(1)).add(nodeId);
        }
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = entries.get(nodeId);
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
        polyDrawn = pointCount >= 2 && width > 0.0f && visible(rgba);
        if (!polyDrawn) return;
        polyPath.rewind();
        strokePaint.setColor(Rgba.toArgb(rgba));
        strokePaint.setStrokeWidth(width * activeDensity);
    }

    @Override
    public void onStrokePolylinePoint(int index, float x, float y) {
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
