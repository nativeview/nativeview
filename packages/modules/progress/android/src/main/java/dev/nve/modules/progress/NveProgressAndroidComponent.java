package dev.nve.modules.progress;

import android.graphics.Canvas;
import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.progress.generated.NveProgressTables;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Map;
import java.util.Objects;
import java.util.function.IntConsumer;
import java.util.function.LongSupplier;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.progress}: prepares
 * {@code nve.progress} rows table-major and paints determinate, {@code countsDown}, indeterminate,
 * and timer-interval progress bars through {@link ProgressCanvasPainter}.
 */
public final class NveProgressAndroidComponent implements NveAndroidPaintComponent {
    private static final class Entry {
        float value;
        float total;
        boolean indeterminate;
        boolean countsDown;
        long timerStartS;
        long timerEndS;
        boolean hasTint;
        int tintRgba;
        int inheritedColorRgba;
        int boundPass;
    }

    private final LongSupplier nowEpochSeconds;
    private final ProgressCanvasPainter painter = new ProgressCanvasPainter();
    private final Map<Integer, Entry> entries = new HashMap<>();
    private int pass;

    /** Creates a component reading the system wall clock for timer-interval progress bars. */
    public NveProgressAndroidComponent() {
        this(() -> Math.floorDiv(System.currentTimeMillis(), 1000L));
    }

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    public NveProgressAndroidComponent(LongSupplier nowEpochSeconds) {
        this.nowEpochSeconds = Objects.requireNonNull(nowEpochSeconds, "nowEpochSeconds");
    }

    /** Creates a component pinned to {@code epochSeconds} for deterministic tests and snapshots. */
    public static NveProgressAndroidComponent withFixedNow(long epochSeconds) {
        return new NveProgressAndroidComponent(() -> epochSeconds);
    }

    @Override
    public Key64 tableKey() {
        return NveProgressTables.Progress.KEY;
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
            for (Integer nodeId : new ArrayList<>(entries.keySet())) {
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
        final float value = table.f32(row, NveProgressTables.Progress.VALUE);
        final float total = table.f32(row, NveProgressTables.Progress.TOTAL);
        final boolean indeterminate = table.bool(row, NveProgressTables.Progress.INDETERMINATE);
        final boolean countsDown = table.bool(row, NveProgressTables.Progress.COUNTS_DOWN);
        final long startS = table.i64(row, NveProgressTables.Progress.TIMER_START_S);
        final long endS = table.i64(row, NveProgressTables.Progress.TIMER_END_S);
        final boolean hasTint = table.isPresent(row, NveProgressTables.Progress.TINT);
        final int tintRgba = hasTint ? table.color(row, NveProgressTables.Progress.TINT) : 0;
        final int inheritedColor = ProgressCanvasPainter.resolveInheritedColor(scene, nodeIndex);

        final boolean changed = force
                || Float.floatToRawIntBits(entry.value) != Float.floatToRawIntBits(value)
                || Float.floatToRawIntBits(entry.total) != Float.floatToRawIntBits(total)
                || entry.indeterminate != indeterminate
                || entry.countsDown != countsDown
                || entry.timerStartS != startS
                || entry.timerEndS != endS
                || entry.hasTint != hasTint
                || (hasTint && entry.tintRgba != tintRgba)
                || entry.inheritedColorRgba != inheritedColor;
        if (changed) {
            entry.value = value;
            entry.total = total;
            entry.indeterminate = indeterminate;
            entry.countsDown = countsDown;
            entry.timerStartS = startS;
            entry.timerEndS = endS;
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
        final Float frac = ProgressModel.computeFraction(
                entry.value,
                entry.total,
                entry.indeterminate,
                entry.countsDown,
                entry.timerStartS,
                entry.timerEndS,
                nowEpochSeconds.getAsLong());
        painter.draw(
                canvas,
                widthPx,
                heightPx,
                density,
                frac,
                entry.hasTint,
                entry.tintRgba,
                entry.inheritedColorRgba);
    }
}
