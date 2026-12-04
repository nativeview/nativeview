package dev.nve.modules.toggle;

import android.graphics.Canvas;
import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.toggle.generated.NveToggleTables;
import java.util.HashMap;
import java.util.Map;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.toggle}: prepares
 * {@code nve.toggle} rows table-major and paints the capsule track + circular thumb through
 * {@link ToggleCanvasPainter} inside the shared {@code NveAndroidPaintView}.
 */
public final class NveToggleAndroidComponent implements NveAndroidPaintComponent {
    private static final class Entry {
        boolean checked;
        boolean disabled;
        boolean hasTint;
        int tintRgba;
        boolean hasVisualChildren;
        int boundPass;
    }

    private final ToggleCanvasPainter painter = new ToggleCanvasPainter();
    private final Map<Integer, Entry> entries = new HashMap<>();
    private int pass;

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
        entries.clear();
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
        final TableReader layoutTable = scene.findTable(NveTables.Layout.KEY);
        final TableReader textInputTable = scene.findTable(NveTables.TextInput.KEY);

        if (fullSync) {
            final Map<Integer, Entry> prev = new HashMap<>(entries);
            entries.clear();
            for (int r = 0; r < table.rowCount(); r++) {
                final int nodeId = table.isSparse() ? table.owner(r) : scene.nodeId(r);
                if (nodeId == 0) continue;
                final int idx = table.isSparse() ? scene.resolve(nodeId) : r;
                if (idx <= 0 || scene.isInline(idx)) continue;
                final Entry reused = prev.get(nodeId);
                final Entry entry = reused != null ? reused : new Entry();
                entry.boundPass = pass;
                entries.put(nodeId, entry);
                if (bindRow(entry, table, r, scene, idx, layoutTable, textInputTable, reused == null)) {
                    invalidateNode.accept(nodeId);
                }
            }
            return;
        }

        for (int k = 0; k < scene.removedCount(); k++) {
            entries.remove(scene.removedId(k));
        }
        for (int k = 0; k < table.detachedCount(); k++) {
            final int nodeId = table.detachedOwner(k);
            if (entries.remove(nodeId) != null) invalidateNode.accept(nodeId);
        }
        for (int k = 0; k < table.dirtyCount(); k++) {
            syncNode(table.dirtyOwner(k), table, scene, layoutTable, textInputTable, invalidateNode);
        }
        final int slot = table.slot();
        for (int k = 0; k < scene.dirtyCount(); k++) {
            final int idx = scene.dirtyIndex(k);
            if (scene.hasTable(idx, slot)) {
                syncNode(scene.nodeId(idx), table, scene, layoutTable, textInputTable, invalidateNode);
            }
            final int parentId = scene.parent(idx);
            if (parentId != 0) {
                final int parentIdx = scene.resolve(parentId);
                if (parentIdx > 0 && scene.hasTable(parentIdx, slot)) {
                    syncNode(parentId, table, scene, layoutTable, textInputTable, invalidateNode);
                }
            }
        }
    }

    private void syncNode(
            int nodeId,
            TableReader table,
            SceneReader scene,
            TableReader layoutTable,
            TableReader textInputTable,
            IntConsumer invalidateNode) {
        final int idx = scene.resolve(nodeId);
        final int row = (idx > 0 && !scene.isInline(idx)) ? scene.rowOf(table, idx) : -1;
        if (row < 0) {
            if (entries.remove(nodeId) != null) invalidateNode.accept(nodeId);
            return;
        }
        Entry entry = entries.get(nodeId);
        if (entry != null && entry.boundPass == pass) return;
        final boolean created = entry == null;
        if (created) {
            entry = new Entry();
            entries.put(nodeId, entry);
        }
        entry.boundPass = pass;
        if (bindRow(entry, table, row, scene, idx, layoutTable, textInputTable, created)) {
            invalidateNode.accept(nodeId);
        }
    }

    private static boolean bindRow(
            Entry entry,
            TableReader table,
            int row,
            SceneReader scene,
            int nodeIndex,
            TableReader layoutTable,
            TableReader textInputTable,
            boolean force) {
        final boolean checked = table.bool(row, NveToggleTables.Toggle.CHECKED);
        final boolean disabled = table.bool(row, NveToggleTables.Toggle.DISABLED);
        final boolean hasTint = table.isPresent(row, NveToggleTables.Toggle.TINT);
        final int tintRgba = hasTint ? table.color(row, NveToggleTables.Toggle.TINT) : 0;
        final boolean hasVisual = ToggleCanvasPainter.hasVisualChildren(scene, nodeIndex, layoutTable, textInputTable);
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
        final Entry entry = entries.get(nodeId);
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
