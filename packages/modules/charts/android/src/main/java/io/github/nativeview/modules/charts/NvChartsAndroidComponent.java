package io.github.nativeview.modules.charts;

import android.graphics.Canvas;
import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.ResourcePaintTableCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.charts.generated.NvChartsTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.chart}: prepares
 * {@code nv.res.chart_spec} and {@code nv.res.chart_palette} resources table-major through
 * {@link ResourcePaintTableCache} (with a pruned, pass-deduplicated secondary palette reverse
 * index) and renders all 7 {@link ChartModel.Kind}s via the shared {@link ChartPainter}.
 */
public final class NvChartsAndroidComponent implements NvAndroidPaintComponent {
    private static final class Entry extends ResourcePaintTableCache.Entry {
        byte[] specBytes;
        ChartModel.Spec spec;
        int paletteResourceId;
        long paletteBoundPass;
        byte[] paletteBytes;
        ChartModel.Palette palette = ChartModel.Palette.DEFAULT_DARK;
        String title = "";
        String ariaLabel = "";
        ChartModel.Selection selected;
        ChartModel model;
        final ChartPainter painter = new ChartPainter();
    }

    private final Map<Integer, List<Integer>> byPaletteResource = new HashMap<>();
    private final ResourcePaintTableCache<Entry> cache = new ResourcePaintTableCache<>(Entry::new, this::bindRow);
    private boolean inFullSync;
    private long palettePass;

    @Override
    public Key64 tableKey() {
        return NvChartsTables.Chart.KEY;
    }

    @Override
    public NvPaintLayer paintLayer() {
        return NvPaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        cache.clear();
        byPaletteResource.clear();
        palettePass = 0L;
    }

    int paletteIndexSizeForTest(int paletteResId) {
        final List<Integer> users = byPaletteResource.get(paletteResId);
        return users == null ? 0 : users.size();
    }

    ChartModel modelForTest(int nodeId) {
        final Entry entry = cache.get(nodeId);
        return entry == null ? null : entry.model;
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        palettePass++;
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

        // Secondary reverse index: dirty palette whose spec stayed clean (prune dead entries & skip already-bound).
        for (int k = 0; k < scene.dirtyResourceCount(); k++) {
            final int resId = scene.dirtyResource(k);
            final List<Integer> users = byPaletteResource.get(resId);
            if (users == null) continue;
            for (int u = users.size() - 1; u >= 0; u--) {
                if (u >= users.size()) continue;
                final int nodeId = users.get(u);
                final Entry entry = cache.get(nodeId);
                if (entry == null) {
                    users.remove(u);
                    continue;
                }
                if (entry.paletteBoundPass == palettePass) continue;
                entry.paletteBoundPass = palettePass;
                if (reloadPalette(entry, resId, host)) {
                    rebuildModel(entry);
                    invalidateNode.accept(nodeId);
                }
            }
            if (users.isEmpty()) byPaletteResource.remove(resId);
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

        final int specId = table.u32(row, NvChartsTables.Chart.SPEC);
        if (specId != entry.resourceId() || force || scene.isResourceDirty(specId)) {
            cache.indexResource(entry, nodeId, specId);
            final byte[] nextSpecBytes = copyResource(host, specId, NvChartsTables.Chart.SPEC_RESOURCE_KIND);
            if (!Arrays.equals(nextSpecBytes, entry.specBytes)) {
                entry.specBytes = nextSpecBytes;
                entry.spec = nextSpecBytes == null ? null : ChartModel.Spec.decode(nextSpecBytes);
                changed = true;
            }
        }

        final int paletteId = table.u32(row, NvChartsTables.Chart.PALETTE);
        final boolean paletteChangedId = paletteId != entry.paletteResourceId;
        indexPalette(entry, nodeId, paletteId);
        if (paletteChangedId || force || (paletteId != 0 && scene.isResourceDirty(paletteId))) {
            entry.paletteBoundPass = palettePass;
            if (reloadPalette(entry, paletteId, host)) {
                changed = true;
            }
        }

        final String title = scene.text(table, row, NvChartsTables.Chart.TITLE);
        final String ariaLabel = scene.text(table, row, NvChartsTables.Chart.ARIA_LABEL);
        if (!Objects.equals(entry.title, title) || !Objects.equals(entry.ariaLabel, ariaLabel)) {
            entry.title = title;
            entry.ariaLabel = ariaLabel;
            changed = true;
        }

        final ChartModel.Selection selected = ChartModel.decodeSelection(table, row);
        if (!Objects.equals(entry.selected, selected)) {
            entry.selected = selected;
            changed = true;
        }

        if (changed || (entry.spec != null && entry.model == null) || (entry.spec == null && entry.model != null)) {
            rebuildModel(entry);
            return true;
        }
        return false;
    }

    private boolean reloadPalette(Entry entry, int paletteId, FrameHost host) {
        final byte[] nextPalBytes = copyResource(host, paletteId, NvChartsTables.Chart.PALETTE_RESOURCE_KIND);
        if (Arrays.equals(nextPalBytes, entry.paletteBytes)) return false;
        entry.paletteBytes = nextPalBytes;
        final ChartModel.Palette decoded =
                nextPalBytes == null ? null : ChartModel.Palette.decode(nextPalBytes);
        entry.palette = decoded != null ? decoded : ChartModel.Palette.DEFAULT_DARK;
        return true;
    }

    private static void rebuildModel(Entry entry) {
        if (entry.spec == null) {
            entry.painter.clear();
            entry.model = null;
        } else {
            entry.model = new ChartModel(
                    entry.spec, entry.palette, entry.title, entry.ariaLabel, entry.selected);
        }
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
        if (entry == null || entry.model == null) return;
        entry.painter.draw(canvas, entry.model, widthPx, heightPx, density);
    }
}
