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

import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.gpu_surface}: renders
 * the latest {@link Bitmap} or wrapped {@code HardwareBuffer} from {@link GpuSurfaceFrameStore}
 * onto {@link Canvas} with {@code ImageFit::Contain} aspect-fit letterboxing.
 */
public final class NvGpuSurfaceAndroidComponent implements NvAndroidPaintComponent, AutoCloseable {
    private static final class Entry {
        int surfaceId;
        int frameRev;
        int seenPass;
    }

    private final GpuSurfaceFrameStore store;
    private final Map<Integer, Entry> entries = new HashMap<>();
    private final Paint bitmapPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Rect srcRect = new Rect();
    private final RectF dstRect = new RectF();
    private volatile IntConsumer lastInvalidator;
    private final IntConsumer observer = this::onSurfaceUpdated;
    private boolean observerAttached;
    private boolean closed;
    private int syncPass;

    public NvGpuSurfaceAndroidComponent() {
        this(GpuSurfaceFrameStore.shared());
    }

    public NvGpuSurfaceAndroidComponent(GpuSurfaceFrameStore store) {
        this.store = store != null ? store : GpuSurfaceFrameStore.shared();
    }

    @Override
    public Key64 tableKey() {
        return NvGpuCanvasTables.GpuSurface.KEY;
    }

    @Override
    public NvPaintLayer paintLayer() {
        return NvPaintLayer.BEFORE_BORDERS;
    }

    /** Detaches the frame-store observer and drops all bound node entries. */
    public void detach() {
        final boolean shouldRemove;
        synchronized (entries) {
            closed = true;
            entries.clear();
            shouldRemove = observerAttached;
            observerAttached = false;
        }
        lastInvalidator = null;
        if (shouldRemove) {
            store.removeObserver(observer);
        }
    }

    @Override
    public void close() {
        detach();
    }

    @Override
    public void clear() {
        final boolean shouldRemove;
        synchronized (entries) {
            entries.clear();
            shouldRemove = observerAttached;
            observerAttached = false;
        }
        lastInvalidator = null;
        if (shouldRemove) {
            store.removeObserver(observer);
        }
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
        final List<Integer> toInvalidate = new ArrayList<>();
        final boolean shouldAttach;
        final boolean shouldDetach;
        synchronized (entries) {
            if (closed) {
                return;
            }
            if (fullSync) {
                entries.clear();
            }
            if (++syncPass == 0) {
                syncPass = 1;
                for (Entry e : entries.values()) {
                    e.seenPass = 0;
                }
            }
            final int pass = syncPass;
            final boolean sparse = table.isSparse();
            final int count = table.rowCount();
            for (int r = 0; r < count; r++) {
                final int nodeId = sparse ? table.owner(r) : scene.nodeId(r);
                if (nodeId == 0) continue;
                final int idx = sparse ? scene.resolve(nodeId) : r;
                if (idx <= 0 || !scene.isLive(idx) || scene.nodeId(idx) != nodeId || scene.isInline(idx)) {
                    continue;
                }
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
                    toInvalidate.add(nodeId);
                }
                e.seenPass = pass;
            }
            // Prune detached or deleted nodes even when `fullSync == false`.
            if (!fullSync && !entries.isEmpty()) {
                final Iterator<Map.Entry<Integer, Entry>> it = entries.entrySet().iterator();
                while (it.hasNext()) {
                    final Map.Entry<Integer, Entry> me = it.next();
                    if (me.getValue().seenPass != pass) {
                        toInvalidate.add(me.getKey());
                        it.remove();
                    }
                }
            }
            final boolean hasEntries = !entries.isEmpty();
            shouldAttach = hasEntries && !observerAttached;
            shouldDetach = !hasEntries && observerAttached;
            if (shouldAttach) observerAttached = true;
            if (shouldDetach) observerAttached = false;
        }
        if (shouldAttach) {
            store.addObserver(observer);
        } else if (shouldDetach) {
            store.removeObserver(observer);
        }
        if (invalidateNode != null) {
            for (int i = 0; i < toInvalidate.size(); i++) {
                invalidateNode.accept(toInvalidate.get(i));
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

    /** Returns the surface id currently bound to {@code nodeId}, or {@code 0} if unbound. */
    public int surfaceIdFor(int nodeId) {
        synchronized (entries) {
            final Entry e = entries.get(nodeId);
            return e != null ? e.surfaceId : 0;
        }
    }

    private void onSurfaceUpdated(int surfaceId) {
        final IntConsumer inv = lastInvalidator;
        if (inv == null || surfaceId == 0) return;
        final List<Integer> matched = new ArrayList<>();
        synchronized (entries) {
            if (closed) return;
            for (Map.Entry<Integer, Entry> entry : entries.entrySet()) {
                if (entry.getValue().surfaceId == surfaceId) {
                    matched.add(entry.getKey());
                }
            }
        }
        // Invoke invalidation strictly outside `synchronized (entries)` to prevent lock inversion.
        for (int i = 0; i < matched.size(); i++) {
            inv.accept(matched.get(i));
        }
    }
}
