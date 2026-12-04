package dev.nve.modules.datetext;

import android.graphics.Canvas;
import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.datetext.generated.NveDateTextTables;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Map;
import java.util.Objects;
import java.util.function.IntConsumer;
import java.util.function.LongSupplier;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.date_text}: prepares
 * {@code nve.date_text} rows table-major (with inherited {@code Typography}) and paints all 6
 * {@link DateTextModel.Mode}s via {@link DateTextCanvasPainter}.
 */
public final class NveDateTextAndroidComponent implements NveAndroidPaintComponent {
    private static final class Entry {
        long startEpochS;
        long targetEpochS;
        DateTextModel.Mode mode = DateTextModel.Mode.TIMER;
        String fallback = "";
        int colorRgba;
        float fontSizeDp;
        int fontWeight;
        boolean italic;
        int textAlign;
        int boundPass;
    }

    private final LongSupplier nowEpochSeconds;
    private final DateTextCanvasPainter painter = new DateTextCanvasPainter();
    private final Map<Integer, Entry> entries = new HashMap<>();
    private int pass;

    /** Creates a component reading the system wall clock at paint time. */
    public NveDateTextAndroidComponent() {
        this(() -> Math.floorDiv(System.currentTimeMillis(), 1000L));
    }

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    public NveDateTextAndroidComponent(LongSupplier nowEpochSeconds) {
        this.nowEpochSeconds = Objects.requireNonNull(nowEpochSeconds, "nowEpochSeconds");
    }

    /** Creates a component pinned to {@code epochSeconds} for deterministic tests and snapshots. */
    public static NveDateTextAndroidComponent withFixedNow(long epochSeconds) {
        return new NveDateTextAndroidComponent(() -> epochSeconds);
    }

    @Override
    public Key64 tableKey() {
        return NveDateTextTables.DateText.KEY;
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
        final long startS = table.i64(row, NveDateTextTables.DateText.START_EPOCH_S);
        final long targetS = table.i64(row, NveDateTextTables.DateText.TARGET_EPOCH_S);
        final DateTextModel.Mode mode =
                DateTextModel.Mode.fromWire(table.u32(row, NveDateTextTables.DateText.MODE));
        final String fallback = scene.text(table, row, NveDateTextTables.DateText.FALLBACK);
        final DateTextCanvasPainter.ResolvedTypography typo =
                DateTextCanvasPainter.resolveTypography(scene, nodeIndex);

        final boolean changed = force
                || entry.startEpochS != startS
                || entry.targetEpochS != targetS
                || entry.mode != mode
                || !Objects.equals(entry.fallback, fallback)
                || entry.colorRgba != typo.colorRgba
                || Float.floatToRawIntBits(entry.fontSizeDp) != Float.floatToRawIntBits(typo.fontSizeDp)
                || entry.fontWeight != typo.fontWeight
                || entry.italic != typo.italic
                || entry.textAlign != typo.textAlign;
        if (changed) {
            entry.startEpochS = startS;
            entry.targetEpochS = targetS;
            entry.mode = mode;
            entry.fallback = fallback;
            entry.colorRgba = typo.colorRgba;
            entry.fontSizeDp = typo.fontSizeDp;
            entry.fontWeight = typo.fontWeight;
            entry.italic = typo.italic;
            entry.textAlign = typo.textAlign;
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
                entry.startEpochS,
                entry.targetEpochS,
                entry.mode,
                entry.fallback,
                nowEpochSeconds.getAsLong(),
                entry.colorRgba,
                entry.fontSizeDp,
                entry.fontWeight,
                entry.italic,
                entry.textAlign);
    }
}
