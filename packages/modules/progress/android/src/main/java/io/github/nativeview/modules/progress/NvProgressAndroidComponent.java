package io.github.nativeview.modules.progress;

import android.graphics.Canvas;
import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.TablePaintCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.progress.generated.NvProgressTables;
import java.util.Objects;
import java.util.function.IntConsumer;
import java.util.function.LongSupplier;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.progress}: prepares
 * {@code nv.progress} rows table-major, drives a single coalesced 1 Hz main-looper repaint when
 * live timer-interval bars are active, and paints through {@link ProgressCanvasPainter}.
 */
public final class NvProgressAndroidComponent implements NvAndroidPaintComponent {
    private static final class Entry extends TablePaintCache.Entry {
        float value;
        float total;
        boolean indeterminate;
        boolean countsDown;
        long timerStartS;
        long timerEndS;
        boolean hasTint;
        int tintRgba;
        int inheritedColorRgba;
    }

    private final LiveSecondTicker ticker;
    private final ProgressCanvasPainter painter = new ProgressCanvasPainter();
    private final TablePaintCache<Entry> cache =
            new TablePaintCache<>(Entry::new, this::bindRow, true, false, this::onDrop);

    private TableReader currentTypo;

    /** Creates a component reading the system wall clock with a coalesced 1 Hz live repaint driver. */
    public NvProgressAndroidComponent() {
        this(System::currentTimeMillis, true);
    }

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    public NvProgressAndroidComponent(LongSupplier nowEpochSeconds) {
        this(toMillis(nowEpochSeconds), false);
    }

    private NvProgressAndroidComponent(LongSupplier nowEpochMillis, boolean liveClock) {
        this.ticker = new LiveSecondTicker(nowEpochMillis, liveClock);
    }

    /** Creates a component pinned to {@code epochSeconds} for deterministic tests and snapshots. */
    public static NvProgressAndroidComponent withFixedNow(long epochSeconds) {
        return new NvProgressAndroidComponent(() -> epochSeconds);
    }

    /** Test hook: live 1 Hz repaint driver driven by an injectable epoch-milliseconds clock. */
    static NvProgressAndroidComponent withLiveMillisClockForTest(LongSupplier nowEpochMillis) {
        return new NvProgressAndroidComponent(nowEpochMillis, true);
    }

    private static LongSupplier toMillis(LongSupplier nowEpochSeconds) {
        Objects.requireNonNull(nowEpochSeconds, "nowEpochSeconds");
        return () -> nowEpochSeconds.getAsLong() * 1000L;
    }

    boolean isTickScheduledForTest() { return ticker.isScheduled(); }

    int liveNodeCountForTest() { return ticker.liveNodeCount(); }

    @Override
    public Key64 tableKey() { return NvProgressTables.Progress.KEY; }

    @Override
    public NvPaintLayer paintLayer() { return NvPaintLayer.BEFORE_BORDERS; }

    @Override
    public void clear() {
        cache.clear();
        ticker.clear();
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        ticker.prepareWithTypography(cache, scene, table, fullSync, invalidateNode, typo -> currentTypo = typo);
    }

    private void onDrop(int nodeId, Entry entry) { ticker.remove(nodeId); }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            int nodeIndex,
            boolean force) {
        final float value = table.f32(row, NvProgressTables.Progress.VALUE);
        final float total = table.f32(row, NvProgressTables.Progress.TOTAL);
        final boolean indeterminate = table.bool(row, NvProgressTables.Progress.INDETERMINATE);
        final boolean countsDown = table.bool(row, NvProgressTables.Progress.COUNTS_DOWN);
        final long startS = table.i64(row, NvProgressTables.Progress.TIMER_START_S);
        final long endS = table.i64(row, NvProgressTables.Progress.TIMER_END_S);
        final boolean hasTint = table.isPresent(row, NvProgressTables.Progress.TINT);
        final int tintRgba = hasTint ? table.color(row, NvProgressTables.Progress.TINT) : 0;
        final int inheritedColor = SceneSemantics.resolveInheritedColor(scene, currentTypo, nodeIndex);

        ticker.setLive(nodeId, ProgressModel.isTimeVarying(indeterminate, startS, endS));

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
        final Entry entry = cache.get(nodeId);
        if (entry == null) return;
        final float frac = ProgressModel.computeFractionOrNaN(
                entry.value,
                entry.total,
                entry.indeterminate,
                entry.countsDown,
                entry.timerStartS,
                entry.timerEndS,
                ticker.nowEpochSeconds());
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
