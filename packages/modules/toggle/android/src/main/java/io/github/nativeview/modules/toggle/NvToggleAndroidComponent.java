package io.github.nativeview.modules.toggle;

import android.graphics.Canvas;
import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.TablePaintCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.toggle}: prepares
 * {@code nv.toggle} rows table-major (watching child node, {@code Layout}, and {@code TextInput}
 * deltas for visual-child deferral) and paints through {@link ToggleCanvasPainter}.
 */
public final class NvToggleAndroidComponent implements NvAndroidPaintComponent {
    private static final class Entry extends TablePaintCache.Entry {
        boolean checked;
        boolean disabled;
        boolean hasTint;
        int tintRgba;
        boolean hasVisualChildren;
    }

    private final ToggleCanvasPainter painter = new ToggleCanvasPainter();
    private final TablePaintCache<Entry> cache = new TablePaintCache<>(Entry::new, this::bindRow, false, true);
    private TableReader currentLayout;

    @Override
    public Key64 tableKey() {
        return NvToggleTables.Toggle.KEY;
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
        currentLayout = scene.findTable(NvTables.Layout.KEY);
        try {
            cache.prepareBatch(scene, table, fullSync, invalidateNode);
        } finally {
            currentLayout = null;
        }
    }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            int nodeIndex,
            boolean force) {
        final boolean checked = table.bool(row, NvToggleTables.Toggle.CHECKED);
        final boolean disabled = table.bool(row, NvToggleTables.Toggle.DISABLED);
        final boolean hasTint = table.isPresent(row, NvToggleTables.Toggle.TINT);
        final int tintRgba = hasTint ? table.color(row, NvToggleTables.Toggle.TINT) : 0;
        final boolean hasVisual =
                ToggleCanvasPainter.hasVisualChildren(scene, nodeIndex, currentLayout);
        final boolean changed = force
                || entry.checked != checked
                || entry.disabled != disabled
                || entry.hasTint != hasTint
                || (hasTint && entry.tintRgba != tintRgba)
                || entry.hasVisualChildren != hasVisual;
        if (changed) {
            entry.checked = checked;
            entry.disabled = disabled;
            entry.hasTint = hasTint;
            entry.tintRgba = tintRgba;
            entry.hasVisualChildren = hasVisual;
        }
        return changed;
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = cache.get(nodeId);
        if (entry == null || entry.hasVisualChildren) return;
        painter.draw(
                canvas,
                widthPx,
                heightPx,
                density,
                entry.checked,
                entry.disabled,
                entry.hasTint,
                entry.tintRgba);
    }
}
