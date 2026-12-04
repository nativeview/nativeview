package io.github.nativeview.modules.datetext;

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
import io.github.nativeview.modules.datetext.generated.NvDateTextTables;
import java.util.HashSet;
import java.util.Objects;
import java.util.function.IntConsumer;
import java.util.function.LongSupplier;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.date_text}: prepares
 * {@code nv.date_text} rows table-major (with inherited {@code Typography}), drives a single
 * coalesced 1 Hz main-looper repaint when live time-varying nodes are active, and paints all 6
 * {@link DateTextModel.Mode}s via {@link DateTextCanvasPainter}.
 */
public final class NvDateTextAndroidComponent implements NvAndroidPaintComponent {
    private static final class Entry extends TablePaintCache.Entry {
        long startEpochS;
        long targetEpochS;
        DateTextModel.Mode mode = DateTextModel.Mode.TIMER;
        String fallback = "";
        int colorRgba;
        float fontSizeDp;
        int fontWeight;
        boolean italic;
        int textAlign;
        float letterSpacingDp;
    }

    private final LongSupplier nowEpochMillis;
    private final boolean liveClock;
    private final DateTextCanvasPainter painter = new DateTextCanvasPainter();
    private final SceneSemantics.TextStyle scratchStyle = new SceneSemantics.TextStyle();
    private final HashSet<Integer> liveNodes = new HashSet<>();
    private final TablePaintCache<Entry> cache =
            new TablePaintCache<>(Entry::new, this::bindRow, true, false, this::onDrop);
    private final Runnable tickRunnable = this::onTick;

    private TableReader currentTypo;
    private IntConsumer lastInvalidate;
    private Handler mainHandler;
    private boolean tickScheduled;

    /** Creates a component reading the system wall clock with a coalesced 1 Hz live repaint driver. */
    public NvDateTextAndroidComponent() {
        this(System::currentTimeMillis, true);
    }

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    public NvDateTextAndroidComponent(LongSupplier nowEpochSeconds) {
        this(toMillis(nowEpochSeconds), false);
    }

    private NvDateTextAndroidComponent(LongSupplier nowEpochMillis, boolean liveClock) {
        this.nowEpochMillis = Objects.requireNonNull(nowEpochMillis, "nowEpochMillis");
        this.liveClock = liveClock;
    }

    /** Creates a component pinned to {@code epochSeconds} for deterministic tests and snapshots. */
    public static NvDateTextAndroidComponent withFixedNow(long epochSeconds) {
        return new NvDateTextAndroidComponent(() -> epochSeconds);
    }

    /** Test hook: live 1 Hz repaint driver driven by an injectable epoch-milliseconds clock. */
    static NvDateTextAndroidComponent withLiveMillisClockForTest(LongSupplier nowEpochMillis) {
        return new NvDateTextAndroidComponent(nowEpochMillis, true);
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
        return NvDateTextTables.DateText.KEY;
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
        final long startS = table.i64(row, NvDateTextTables.DateText.START_EPOCH_S);
        final long targetS = table.i64(row, NvDateTextTables.DateText.TARGET_EPOCH_S);
        final DateTextModel.Mode mode =
                DateTextModel.Mode.fromWire(table.u32(row, NvDateTextTables.DateText.MODE));
        final String fallback = scene.text(table, row, NvDateTextTables.DateText.FALLBACK);

        if (liveClock) {
            if (DateTextModel.isTimeVarying(startS, targetS, mode, fallback)) {
                liveNodes.add(nodeId);
            } else {
                liveNodes.remove(nodeId);
            }
        }

        scratchStyle.resolve(scene, currentTypo, nodeIndex);
        final float fontSizeDp = scratchStyle.hasFontSize ? scratchStyle.fontSize : 0f;

        final boolean changed = force
                || entry.startEpochS != startS
                || entry.targetEpochS != targetS
                || entry.mode != mode
                || !Objects.equals(entry.fallback, fallback)
                || entry.colorRgba != scratchStyle.color
                || Float.floatToRawIntBits(entry.fontSizeDp) != Float.floatToRawIntBits(fontSizeDp)
                || entry.fontWeight != scratchStyle.fontWeight
                || entry.italic != scratchStyle.italic
                || entry.textAlign != scratchStyle.align
                || Float.floatToRawIntBits(entry.letterSpacingDp)
                        != Float.floatToRawIntBits(scratchStyle.letterSpacing);
        if (changed) {
            entry.startEpochS = startS;
            entry.targetEpochS = targetS;
            entry.mode = mode;
            entry.fallback = fallback;
            entry.colorRgba = scratchStyle.color;
            entry.fontSizeDp = fontSizeDp;
            entry.fontWeight = scratchStyle.fontWeight;
            entry.italic = scratchStyle.italic;
            entry.textAlign = scratchStyle.align;
            entry.letterSpacingDp = scratchStyle.letterSpacing;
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
        painter.draw(
                canvas,
                widthPx,
                heightPx,
                density,
                entry.startEpochS,
                entry.targetEpochS,
                entry.mode,
                entry.fallback,
                Math.floorDiv(nowEpochMillis.getAsLong(), 1000L),
                entry.colorRgba,
                entry.fontSizeDp,
                entry.fontWeight,
                entry.italic,
                entry.textAlign,
                entry.letterSpacingDp);
    }
}
