package dev.nve.modules.toggle;

import android.graphics.Canvas;
import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.android.TablePaintCache;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.toggle.generated.NveToggleTables;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.toggle}: prepares
 * {@code nve.toggle} rows table-major (watching child node, {@code Layout}, and {@code TextInput}
 * deltas for visual-child deferral) and paints through {@link ToggleCanvasPainter}.
 */
public final class NveToggleAndroidComponent implements NveAndroidPaintComponent {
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
    private TableReader currentTextInput;

    @Override
    public Key64 tableKey() {
        return NveToggleTables.Toggle.KEY;
    }

    @Override
    public NvePaintLayer paintLayer() {
        return NvePaintLayer.BEFORE_BORDERS;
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
        currentLayout = scene.findTable(NveTables.Layout.KEY);
        currentTextInput = scene.findTable(NveTables.TextInput.KEY);
        try {
            cache.prepareBatch(scene, table, fullSync, invalidateNode);
        } finally {
            currentLayout = null;
            currentTextInput = null;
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
        final boolean checked = table.bool(row, NveToggleTables.Toggle.CHECKED);
        final boolean disabled = table.bool(row, NveToggleTables.Toggle.DISABLED);
        final boolean hasTint = table.isPresent(row, NveToggleTables.Toggle.TINT);
        final int tintRgba = hasTint ? table.color(row, NveToggleTables.Toggle.TINT) : 0;
        final boolean hasVisual =
                ToggleCanvasPainter.hasVisualChildren(scene, nodeIndex, currentLayout, currentTextInput);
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
