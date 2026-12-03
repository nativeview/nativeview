package dev.nve.modules.svg;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;

import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.modules.svg.generated.NveSvgTables;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.svg}: prepares
 * {@code nve.res.svg_picture} payloads table-major from {@link NveSvgTables} and replays them onto
 * {@code android.graphics.Path} ({@link Path.FillType#EVEN_ODD} / {@link Path.FillType#WINDING})
 * and {@code Canvas.drawPath} inside the shared container-capable {@code NveAndroidPaintView}.
 */
public final class NveSvgAndroidComponent implements NveAndroidPaintComponent, SvgPicture.PathCanvas {
    private static final class Entry {
        int resourceId;
        byte[] picture;
        boolean hasTint;
        int tintRgba;
        int boundPass;
    }

    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    private final Map<Integer, Entry> entries = new HashMap<>();
    private final Map<Integer, List<Integer>> byResource = new HashMap<>();

    private int pass;
    private Canvas activeCanvas;
    private int activeWidth;
    private int activeHeight;

    public NveSvgAndroidComponent() {
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        strokePaint.setStrokeJoin(Paint.Join.ROUND);
    }

    @Override
    public Key64 tableKey() {
        return NveSvgTables.Svg.KEY;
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
                entry.resourceId = 0; // re-index cleanly into byResource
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
        boolean changed = false;
        final boolean hasTint = table.isPresent(row, NveSvgTables.Svg.TINT);
        final int tintRgba = hasTint ? table.color(row, NveSvgTables.Svg.TINT) : 0;
        if (entry.hasTint != hasTint || (hasTint && entry.tintRgba != tintRgba)) {
            entry.hasTint = hasTint;
            entry.tintRgba = tintRgba;
            changed = entry.picture != null;
        }
        final int resId = table.u32(row, NveSvgTables.Svg.PICTURE);
        if (resId != entry.resourceId || forceResource || scene.isResourceDirty(resId)) {
            indexResource(entry, nodeId, resId);
            entry.boundPass = pass;
            final ByteBuffer bytes = resId == 0 ? null : host.resource(resId);
            final ByteBuffer valid = bytes != null && host.resourceKind().equals(SvgPicture.KIND) ? bytes : null;
            final byte[] next = valid == null ? null : new byte[valid.remaining()];
            if (next != null) valid.duplicate().get(next);
            if (!Arrays.equals(next, entry.picture)) {
                entry.picture = next;
                changed = true;
            }
        }
        return changed;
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
        if (entry == null || entry.picture == null) return;
        drawPicture(canvas, widthPx, heightPx, entry.picture, entry.hasTint, entry.tintRgba);
    }

    /** Direct draw helper reusing this component's native {@link Path} and {@link Paint} objects. */
    public boolean drawPicture(Canvas c, int widthPx, int heightPx, byte[] picture, boolean hasTint, int tintRgba) {
        if (picture == null) return false;
        activeCanvas = c;
        activeWidth = widthPx;
        activeHeight = heightPx;
        final int saved = c.save();
        try {
            return SvgPicture.draw(picture, widthPx, heightPx, hasTint, tintRgba, this);
        } finally {
            c.restoreToCount(saved);
            path.rewind();
            activeCanvas = null;
        }
    }

    @Override
    public void transform(float scale, float translateX, float translateY) {
        activeCanvas.clipRect(0f, 0f, activeWidth, activeHeight);
        activeCanvas.translate(translateX, translateY);
        activeCanvas.scale(scale, scale);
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
            activeCanvas.drawPath(path, fillPaint);
        }
        if (stroke) {
            strokePaint.setColor(strokeArgb);
            strokePaint.setStrokeWidth(strokeWidth);
            activeCanvas.drawPath(path, strokePaint);
        }
        path.rewind();
    }
}
