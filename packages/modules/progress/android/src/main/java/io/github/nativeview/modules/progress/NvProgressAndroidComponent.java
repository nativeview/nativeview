package io.github.nativeview.modules.progress;

import android.graphics.Canvas;
import android.os.Handler;
import android.os.Looper;
import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.TablePaintCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.progress.generated.NvProgressTables;
import java.util.HashSet;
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

    private final LongSupplier nowEpochMillis;
    private final boolean liveClock;
    private final ProgressCanvasPainter painter = new ProgressCanvasPainter();
    private final HashSet<Integer> liveNodes = new HashSet<>();
    private final TablePaintCache<Entry> cache =
            new TablePaintCache<>(Entry::new, this::bindRow, true, false, this::onDrop);
    private final Runnable tickRunnable = this::onTick;

    private TableReader currentTypo;
    private IntConsumer lastInvalidate;
    private Handler mainHandler;
    private boolean tickScheduled;

    /** Creates a component reading the system wall clock with a coalesced 1 Hz live repaint driver. */
    public NvProgressAndroidComponent() {
        this(System::currentTimeMillis, true);
    }

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    public NvProgressAndroidComponent(LongSupplier nowEpochSeconds) {
        this(toMillis(nowEpochSeconds), false);
    }

    private NvProgressAndroidComponent(LongSupplier nowEpochMillis, boolean liveClock) {
        this.nowEpochMillis = Objects.requireNonNull(nowEpochMillis, "nowEpochMillis");
        this.liveClock = liveClock;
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

    boolean isTickScheduledForTest() {
        return tickScheduled;
    }

    int liveNodeCountForTest() {
        return liveNodes.size();
    }

    @Override
    public Key64 tableKey() {
        return NvProgressTables.Progress.KEY;
    }

    @Override
    public NvPaintLayer paintLayer() {
        return NvPaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        cache.clear();
        liveNodes.clear();
        cancelTick();
        lastInvalidate = null;
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        lastInvalidate = invalidateNode;
        currentTypo = scene.findTable(NvTables.Typography.KEY);
        try {
            cache.prepareBatch(scene, table, fullSync, invalidateNode);
        } finally {
            currentTypo = null;
        }
        if (liveClock && !liveNodes.isEmpty()) {
            ensureTickScheduled();
        } else {
            cancelTick();
        }
    }

    private void onDrop(int nodeId, Entry entry) {
        liveNodes.remove(nodeId);
    }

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

        if (liveClock) {
            if (ProgressModel.isTimeVarying(indeterminate, startS, endS)) {
                liveNodes.add(nodeId);
            } else {
                liveNodes.remove(nodeId);
            }
        }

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

    private void ensureTickScheduled() {
        if (tickScheduled || !liveClock || liveNodes.isEmpty() || lastInvalidate == null) return;
        if (mainHandler == null) {
            final Looper main = Looper.getMainLooper();
            if (main == null) return;
            mainHandler = new Handler(main);
        }
        final long nowMs = nowEpochMillis.getAsLong();
        long delayMs = 1000L - Math.floorMod(nowMs, 1000L);
        if (delayMs <= 0L || delayMs > 1000L) delayMs = 1000L;
        tickScheduled = true;
        mainHandler.postDelayed(tickRunnable, delayMs);
    }

    private void onTick() {
        tickScheduled = false;
        final IntConsumer invalidate = lastInvalidate;
        if (!liveClock || liveNodes.isEmpty() || invalidate == null) return;
        for (Integer nodeId : liveNodes) {
            invalidate.accept(nodeId);
        }
        ensureTickScheduled();
    }

    private void cancelTick() {
        if (tickScheduled && mainHandler != null) {
            mainHandler.removeCallbacks(tickRunnable);
        }
        tickScheduled = false;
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
                Math.floorDiv(nowEpochMillis.getAsLong(), 1000L));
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
