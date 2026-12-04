package dev.nve.modules.charts;

import android.graphics.Canvas;
import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.android.ResourcePaintTableCache;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.modules.charts.generated.NveChartsTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.chart}: prepares
 * {@code nve.res.chart_spec} and {@code nve.res.chart_palette} resources table-major through
 * {@link ResourcePaintTableCache} (with secondary palette reverse index for dirty palette
 * re-binds) and renders all 7 {@link ChartModel.Kind}s via {@link ChartCanvasView#render} with
 * zero steady-state allocations.
 */
public final class NveChartsAndroidComponent implements NveAndroidPaintComponent {
    private static final class Entry extends ResourcePaintTableCache.Entry {
        byte[] specBytes;
        ChartModel.Spec spec;
        int paletteResourceId;
        byte[] paletteBytes;
        ChartModel.Palette palette = ChartModel.Palette.DEFAULT_DARK;
        String title = "";
        String ariaLabel = "";
        ChartModel model;
        ChartRenderCache layoutCache;
    }

    private final ChartRenderCache.DrawScratch scratch = new ChartRenderCache.DrawScratch();
    private final Map<Integer, List<Integer>> byPaletteResource = new HashMap<>();
    private final ResourcePaintTableCache<Entry> cache = new ResourcePaintTableCache<>(Entry::new, this::bindRow);
    private boolean inFullSync;

    @Override
    public Key64 tableKey() {
        return NveChartsTables.Chart.KEY;
    }

    @Override
    public NvePaintLayer paintLayer() {
        return NvePaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        cache.clear();
        byPaletteResource.clear();
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        if (fullSync) {
            byPaletteResource.clear();
            inFullSync = true;
            try {
                cache.prepareBatch(scene, table, host, true, invalidateNode);
            } finally {
                inFullSync = false;
            }
            return;
        }

        for (int k = 0; k < scene.removedCount(); k++) {
            final int id = scene.removedId(k);
            final Entry e = cache.get(id);
            if (e != null) indexPalette(e, id, 0);
        }
        for (int k = 0; k < table.detachedCount(); k++) {
            final int id = table.detachedOwner(k);
            final Entry e = cache.get(id);
            if (e != null) indexPalette(e, id, 0);
        }

        cache.prepareBatch(scene, table, host, false, invalidateNode);

        // Secondary reverse index: a dirty palette resource whose spec resource stayed clean.
        for (int k = 0; k < scene.dirtyResourceCount(); k++) {
            final int resId = scene.dirtyResource(k);
            final List<Integer> users = byPaletteResource.get(resId);
            if (users == null) continue;
            for (int u = users.size() - 1; u >= 0; u--) {
                if (u >= users.size()) continue;
                final int nodeId = users.get(u);
                final Entry entry = cache.get(nodeId);
                if (entry == null) continue;
                if (reloadPalette(entry, resId, host)) {
                    rebuildModel(entry);
                    invalidateNode.accept(nodeId);
                }
            }
        }
    }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            FrameHost host,
            boolean force) {
        if (inFullSync) {
            entry.paletteResourceId = 0;
        }
        boolean changed = false;

        final int specId = table.u32(row, NveChartsTables.Chart.SPEC);
        if (specId != entry.resourceId() || force || scene.isResourceDirty(specId)) {
            cache.indexResource(entry, nodeId, specId);
            final byte[] nextSpecBytes = copyResource(host, specId, NveChartsTables.Chart.SPEC_RESOURCE_KIND);
            if (!Arrays.equals(nextSpecBytes, entry.specBytes)) {
                entry.specBytes = nextSpecBytes;
                entry.spec = nextSpecBytes == null ? null : ChartModel.Spec.decode(nextSpecBytes);
                changed = true;
            }
        }

        final int paletteId = table.u32(row, NveChartsTables.Chart.PALETTE);
        final boolean paletteChangedId = paletteId != entry.paletteResourceId;
        indexPalette(entry, nodeId, paletteId);
        if (paletteChangedId || force || (paletteId != 0 && scene.isResourceDirty(paletteId))) {
            if (reloadPalette(entry, paletteId, host)) {
                changed = true;
            }
        }

        final String title = scene.text(table, row, NveChartsTables.Chart.TITLE);
        final String ariaLabel = scene.text(table, row, NveChartsTables.Chart.ARIA_LABEL);
        if (!Objects.equals(entry.title, title) || !Objects.equals(entry.ariaLabel, ariaLabel)) {
            entry.title = title;
            entry.ariaLabel = ariaLabel;
            changed = true;
        }

        if (changed || (entry.spec != null && entry.model == null) || (entry.spec == null && entry.model != null)) {
            rebuildModel(entry);
            return true;
        }
        return false;
    }

    private boolean reloadPalette(Entry entry, int paletteId, FrameHost host) {
        final byte[] nextPalBytes = copyResource(host, paletteId, NveChartsTables.Chart.PALETTE_RESOURCE_KIND);
        if (Arrays.equals(nextPalBytes, entry.paletteBytes)) return false;
        entry.paletteBytes = nextPalBytes;
        final ChartModel.Palette decoded =
                nextPalBytes == null ? null : ChartModel.Palette.decode(nextPalBytes);
        entry.palette = decoded != null ? decoded : ChartModel.Palette.DEFAULT_DARK;
        return true;
    }

    private static void rebuildModel(Entry entry) {
        entry.layoutCache = null;
        entry.model = entry.spec == null
                ? null
                : new ChartModel(entry.spec, entry.palette, entry.title, entry.ariaLabel);
    }

    private static byte[] copyResource(FrameHost host, int resId, Key64 expectedKind) {
        if (resId == 0) return null;
        final ByteBuffer buf = host.resource(resId);
        if (buf == null || !expectedKind.equals(host.resourceKind())) return null;
        final byte[] out = new byte[buf.remaining()];
        buf.duplicate().get(out);
        return out;
    }

    private void indexPalette(Entry entry, int nodeId, int nextPalId) {
        if (entry.paletteResourceId == nextPalId) return;
        if (entry.paletteResourceId != 0) {
            final List<Integer> users = byPaletteResource.get(entry.paletteResourceId);
            if (users != null && users.remove(Integer.valueOf(nodeId)) && users.isEmpty()) {
                byPaletteResource.remove(entry.paletteResourceId);
            }
        }
        entry.paletteResourceId = nextPalId;
        if (nextPalId != 0) {
            byPaletteResource.computeIfAbsent(nextPalId, k -> new ArrayList<>(1)).add(nodeId);
        }
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = cache.get(nodeId);
        if (entry == null || entry.model == null || widthPx <= 0 || heightPx <= 0) return;
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        if (entry.layoutCache == null
                || entry.layoutCache.model != entry.model
                || entry.layoutCache.width != widthPx
                || entry.layoutCache.height != heightPx
                || entry.layoutCache.density != d) {
            entry.layoutCache = ChartRenderCache.compute(entry.model, widthPx, heightPx, d);
        }
        final int saved = canvas.save();
        try {
            canvas.clipRect(0f, 0f, widthPx, heightPx);
            ChartCanvasView.render(canvas, entry.layoutCache, scratch);
        } finally {
            canvas.restoreToCount(saved);
        }
    }
}
