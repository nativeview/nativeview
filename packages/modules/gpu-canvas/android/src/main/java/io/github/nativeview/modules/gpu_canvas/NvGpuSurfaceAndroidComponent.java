package io.github.nativeview.modules.gpu_canvas;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.graphics.RectF;

import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.gpu_canvas.generated.NvGpuCanvasTables;

import java.util.HashMap;
import java.util.Map;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.gpu_surface}: renders
 * the latest {@link Bitmap} or wrapped {@code HardwareBuffer} from {@link GpuSurfaceFrameStore}
 * onto {@link Canvas} with {@code ImageFit::Contain} aspect-fit letterboxing.
 */
public final class NvGpuSurfaceAndroidComponent implements NvAndroidPaintComponent {
    private static final class Entry {
        int surfaceId;
        int frameRev;
    }

    private final GpuSurfaceFrameStore store;
    private final Map<Integer, Entry> entries = new HashMap<>();
    private final Paint bitmapPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Rect srcRect = new Rect();
    private final RectF dstRect = new RectF();
    private volatile IntConsumer lastInvalidator;
    private final IntConsumer observer = this::onSurfaceUpdated;

    public NvGpuSurfaceAndroidComponent() {
        this(GpuSurfaceFrameStore.shared());
    }

    public NvGpuSurfaceAndroidComponent(GpuSurfaceFrameStore store) {
        this.store = store != null ? store : GpuSurfaceFrameStore.shared();
        this.store.addObserver(observer);
    }

    @Override
    public Key64 tableKey() {
        return NvGpuCanvasTables.GpuSurface.KEY;
    }

    @Override
    public NvPaintLayer paintLayer() {
        return NvPaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        synchronized (entries) {
            entries.clear();
        }
        lastInvalidator = null;
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        lastInvalidator = invalidateNode;
        synchronized (entries) {
            if (fullSync) {
                entries.clear();
            }
            final int count = table.rowCount();
            for (int r = 0; r < count; r++) {
                final int nodeId = table.owner(r);
                final int idx = SceneReader.indexOf(nodeId);
                if (idx < 0 || !scene.isLive(idx) || scene.nodeId(idx) != nodeId) continue;
                final int surfaceId = table.u32(r, NvGpuCanvasTables.GpuSurface.SURFACE_ID);
                final int frameRev = table.u32(r, NvGpuCanvasTables.GpuSurface.FRAME_REV);
                Entry e = entries.get(nodeId);
                if (e == null || e.surfaceId != surfaceId || e.frameRev != frameRev) {
                    if (e == null) {
                        e = new Entry();
                        entries.put(nodeId, e);
                    }
                    e.surfaceId = surfaceId;
                    e.frameRev = frameRev;
                    if (invalidateNode != null) {
                        invalidateNode.accept(nodeId);
                    }
                }
            }
        }
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        if (canvas == null || widthPx <= 0 || heightPx <= 0) return;
        final int surfaceId;
        synchronized (entries) {
            final Entry e = entries.get(nodeId);
            if (e == null || e.surfaceId == 0) return;
            surfaceId = e.surfaceId;
        }
        final GpuSurfaceFrameStore.Frame frame = store.latest(surfaceId);
        if (frame == null || frame.bitmap == null || frame.bitmap.isRecycled()) return;

        final Bitmap bmp = frame.bitmap;
        final int bw = bmp.getWidth();
        final int bh = bmp.getHeight();
        if (bw <= 0 || bh <= 0) return;

        // ImageFit::Contain aspect-fit placement centered inside [0, widthPx] x [0, heightPx].
        final float scale = Math.min((float) widthPx / (float) bw, (float) heightPx / (float) bh);
        final float dstW = bw * scale;
        final float dstH = bh * scale;
        final float dstX = ((float) widthPx - dstW) * 0.5f;
        final float dstY = ((float) heightPx - dstH) * 0.5f;

        srcRect.set(0, 0, bw, bh);
        dstRect.set(dstX, dstY, dstX + dstW, dstY + dstH);
        canvas.drawBitmap(bmp, srcRect, dstRect, bitmapPaint);
    }

    private void onSurfaceUpdated(int surfaceId) {
        final IntConsumer inv = lastInvalidator;
        if (inv == null || surfaceId == 0) return;
        synchronized (entries) {
            for (Map.Entry<Integer, Entry> entry : entries.entrySet()) {
                if (entry.getValue().surfaceId == surfaceId) {
                    inv.accept(entry.getKey());
                }
            }
        }
    }
}
