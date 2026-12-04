package dev.nve.modules.gauge;

import android.graphics.Canvas;
import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.gauge.generated.NveGaugeTables;
import java.util.HashMap;
import java.util.Map;
import java.util.Objects;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.gauge}: prepares
 * {@code nve.gauge} rows table-major (with inherited {@code Typography} color fallback) and paints
 * circular/linear gauges via {@link GaugeCanvasPainter} inside {@code NveAndroidPaintView}.
 */
public final class NveGaugeAndroidComponent implements NveAndroidPaintComponent {
    private static final class Entry {
        float fraction;
        boolean circular;
        String valueText = "";
        boolean hasTint;
        int tintRgba;
        int inheritedColorRgba;
        int boundPass;
    }

    private final GaugeCanvasPainter painter = new GaugeCanvasPainter();
    private final Map<Integer, Entry> entries = new HashMap<>();
    private int pass;

    @Override
    public Key64 tableKey() {
        return NveGaugeTables.Gauge.KEY;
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
                if (bindRow(entry, table, r, scene, idx, reused == null)) {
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
            syncNode(table.dirtyOwner(k), table, scene, invalidateNode);
        }
        final int slot = table.slot();
        for (int k = 0; k < scene.dirtyCount(); k++) {
            final int idx = scene.dirtyIndex(k);
            if (scene.hasTable(idx, slot)) {
                syncNode(scene.nodeId(idx), table, scene, invalidateNode);
            }
        }
        final TableReader typo = scene.findTable(NveTables.Typography.KEY);
        if (typo != null && (typo.dirtyCount() > 0 || typo.detachedCount() > 0)) {
            for (Integer nodeId : new java.util.ArrayList<>(entries.keySet())) {
                syncNode(nodeId, table, scene, invalidateNode);
            }
        }
    }

    private void syncNode(int nodeId, TableReader table, SceneReader scene, IntConsumer invalidateNode) {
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
        if (bindRow(entry, table, row, scene, idx, created)) {
            invalidateNode.accept(nodeId);
        }
    }

    private static boolean bindRow(
            Entry entry, TableReader table, int row, SceneReader scene, int nodeIndex, boolean force) {
        final float frac = GaugeModel.normalize(
                table.f32(row, NveGaugeTables.Gauge.VALUE),
                table.f32(row, NveGaugeTables.Gauge.MIN),
                table.f32(row, NveGaugeTables.Gauge.MAX));
        final boolean circular = GaugeModel.Style.fromWire(table.u32(row, NveGaugeTables.Gauge.STYLE)).isCircular();
        final String valueText = scene.text(table, row, NveGaugeTables.Gauge.VALUE_TEXT);
        final boolean hasTint = table.isPresent(row, NveGaugeTables.Gauge.TINT);
        final int tintRgba = hasTint ? table.color(row, NveGaugeTables.Gauge.TINT) : 0;
        final int inheritedColor = GaugeCanvasPainter.resolveInheritedColor(scene, nodeIndex);

        final boolean changed = force
                || Float.floatToRawIntBits(entry.fraction) != Float.floatToRawIntBits(frac)
                || entry.circular != circular
                || !Objects.equals(entry.valueText, valueText)
                || entry.hasTint != hasTint
                || (hasTint && entry.tintRgba != tintRgba)
                || entry.inheritedColorRgba != inheritedColor;
        if (changed) {
            entry.fraction = frac;
            entry.circular = circular;
            entry.valueText = valueText;
            entry.hasTint = hasTint;
            entry.tintRgba = tintRgba;
            entry.inheritedColorRgba = inheritedColor;
        }
        return changed;
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = entries.get(nodeId);
        if (entry == null) return;
        painter.draw(
                canvas,
                widthPx,
                heightPx,
                density,
                entry.fraction,
                entry.circular,
                entry.valueText,
                entry.hasTint,
                entry.tintRgba,
                entry.inheritedColorRgba);
    }
}
