package io.github.nativeview.modules.svg;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;

import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.ResourcePaintTableCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.svg.generated.NvSvgTables;

import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.svg}: prepares
 * {@code nv.res.svg_picture} payloads table-major from {@link NvSvgTables} and replays them onto
 * {@code android.graphics.Path} ({@link Path.FillType#EVEN_ODD} / {@link Path.FillType#WINDING})
 * and {@code Canvas.drawPath} inside the shared container-capable {@code NvAndroidPaintView}.
 */
public final class NvSvgAndroidComponent implements NvAndroidPaintComponent, SvgPicture.PathCanvas {
    private static final class Entry extends ResourcePaintTableCache.Entry {
        byte[] picture;
        boolean hasTint;
        int tintRgba;
    }

    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    private final ResourcePaintTableCache<Entry> cache = new ResourcePaintTableCache<>(Entry::new, this::bindRow);

    private Canvas activeCanvas;
    private int activeWidth;
    private int activeHeight;

    public NvSvgAndroidComponent() {
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        strokePaint.setStrokeJoin(Paint.Join.ROUND);
    }

    @Override
    public Key64 tableKey() {
        return NvSvgTables.Svg.KEY;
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
        boolean changed = false;
        final boolean hasTint = table.isPresent(row, NvSvgTables.Svg.TINT);
        final int tintRgba = hasTint ? table.color(row, NvSvgTables.Svg.TINT) : 0;
        if (entry.hasTint != hasTint || (hasTint && entry.tintRgba != tintRgba)) {
            entry.hasTint = hasTint;
            entry.tintRgba = tintRgba;
            changed = entry.picture != null;
        }
        final int resId = table.u32(row, NvSvgTables.Svg.PICTURE);
        if (resId != entry.resourceId() || forceResource || scene.isResourceDirty(resId)) {
            cache.indexResource(entry, nodeId, resId);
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

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = cache.get(nodeId);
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
