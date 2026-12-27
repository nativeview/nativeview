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
import java.util.Iterator;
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
        DateTextModel.RelativeStyle relativeStyle = DateTextModel.RelativeStyle.COMPACT;
        String fallback = "";
        String timeZone = "";
        String locale = "";
        int colorRgba;
        float fontSizeDp;
        int fontWeight;
        boolean italic;
        int textAlign;
        float letterSpacingDp;
    }

    private final LongSupplier nowEpochMillis;
    private final boolean liveClock;
    private final HashSet<Integer> liveNodes = new HashSet<>();
    private final Runnable tickRunnable = this::onTick;
    private IntConsumer lastInvalidate;
    private Handler mainHandler;
    private boolean tickScheduled;
    private final DateTextCanvasPainter painter = new DateTextCanvasPainter();
    private final SceneSemantics.TextStyle scratchStyle = new SceneSemantics.TextStyle();
    private final TablePaintCache<Entry> cache =
            new TablePaintCache<>(Entry::new, this::bindRow, true, false, this::onDrop);

    private TableReader currentTypo;

    /** Creates a component reading the system wall clock with an adaptive main-looper repaint driver. */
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

    /** Test hook: live adaptive repaint driver driven by an injectable epoch-milliseconds clock. */
    static NvDateTextAndroidComponent withLiveMillisClockForTest(LongSupplier nowEpochMillis) {
        return new NvDateTextAndroidComponent(nowEpochMillis, true);
    }

    private static LongSupplier toMillis(LongSupplier nowEpochSeconds) {
        Objects.requireNonNull(nowEpochSeconds, "nowEpochSeconds");
        return () -> nowEpochSeconds.getAsLong() * 1000L;
    }

    private long nowEpochSeconds() { return Math.floorDiv(nowEpochMillis.getAsLong(), 1000L); }

    boolean isTickScheduledForTest() { return tickScheduled; }

    int liveNodeCountForTest() { return liveNodes.size(); }

    @Override
    public Key64 tableKey() { return NvDateTextTables.DateText.KEY; }

    @Override
    public NvPaintLayer paintLayer() { return NvPaintLayer.BEFORE_BORDERS; }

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
        rescheduleTick();
    }

    private void onDrop(int nodeId, Entry entry) { liveNodes.remove(nodeId); }

    private void cancelTick() {
        if (tickScheduled && mainHandler != null) mainHandler.removeCallbacks(tickRunnable);
        tickScheduled = false;
    }

    private long computeMinDelayMs(long nowMs) {
        long minDelay = Long.MAX_VALUE;
        for (Iterator<Integer> it = liveNodes.iterator(); it.hasNext(); ) {
            final Entry e = cache.get(it.next());
            if (e == null) { it.remove(); continue; }
            final long d = DateTextModel.nextChangeDelayMs(
                    e.startEpochS, e.targetEpochS, e.mode, e.relativeStyle, e.timeZone, e.fallback, nowMs);
            if (d < 0L) {
                it.remove();
            } else if (d < minDelay) {
                minDelay = d;
            }
        }
        return minDelay == Long.MAX_VALUE ? -1L : Math.max(16L, Math.min(minDelay, 86_400_000L));
    }

    private void rescheduleTick() {
        cancelTick();
        if (!liveClock || liveNodes.isEmpty() || lastInvalidate == null) return;
        final long delayMs = computeMinDelayMs(nowEpochMillis.getAsLong());
        if (delayMs < 0L || liveNodes.isEmpty()) return;
        if (mainHandler == null) {
            final Looper main = Looper.getMainLooper();
            if (main == null) return;
            mainHandler = new Handler(main);
        }
        tickScheduled = true;
        mainHandler.postDelayed(tickRunnable, delayMs);
    }

    private void onTick() {
        tickScheduled = false;
        final IntConsumer invalidate = lastInvalidate;
        if (!liveClock || liveNodes.isEmpty() || invalidate == null) return;
        // Invalidate all currently live rows first so final transitioned states (e.g. `0:00`) paint.
        for (Integer nodeId : liveNodes) invalidate.accept(nodeId);
        rescheduleTick();
    }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            int nodeIndex,
            boolean force) {
        final NvDateTextTables.DateText.Row decoded = NvDateTextTables.DateText.Row.decode(table, row);
        final long startS = decoded.startEpochS;
        final long targetS = decoded.targetEpochS;
        final DateTextModel.Mode mode = DateTextModel.Mode.fromWire(decoded.mode);
        final DateTextModel.RelativeStyle relStyle = DateTextModel.RelativeStyle.fromWire(decoded.relativeStyle);
        final String fallback = decoded.fallbackLen > 0
                ? scene.text(table, row, NvDateTextTables.DateText.FALLBACK)
                : "";
        final String timeZone = decoded.timeZoneLen > 0
                ? scene.text(table, row, NvDateTextTables.DateText.TIME_ZONE)
                : "";
        final String locale = decoded.localeLen > 0
                ? scene.text(table, row, NvDateTextTables.DateText.LOCALE)
                : "";

        final boolean live = liveClock && DateTextModel.nextChangeDelayMs(
                startS, targetS, mode, relStyle, timeZone, fallback, nowEpochMillis.getAsLong()) >= 0L;
        if (live) liveNodes.add(nodeId); else liveNodes.remove(nodeId);

        scratchStyle.resolve(scene, currentTypo, nodeIndex);
        final float fontSizeDp = scratchStyle.hasFontSize ? scratchStyle.fontSize : 0f;

        final boolean changed = force
                || entry.startEpochS != startS
                || entry.targetEpochS != targetS
                || entry.mode != mode
                || entry.relativeStyle != relStyle
                || !Objects.equals(entry.fallback, fallback)
                || !Objects.equals(entry.timeZone, timeZone)
                || !Objects.equals(entry.locale, locale)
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
            entry.relativeStyle = relStyle;
            entry.fallback = fallback;
            entry.timeZone = timeZone;
            entry.locale = locale;
            entry.colorRgba = scratchStyle.color;
            entry.fontSizeDp = fontSizeDp;
            entry.fontWeight = scratchStyle.fontWeight;
            entry.italic = scratchStyle.italic;
            entry.textAlign = scratchStyle.align;
            entry.letterSpacingDp = scratchStyle.letterSpacing;
        }
        return changed;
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
                entry.relativeStyle,
                entry.timeZone,
                entry.locale,
                entry.fallback,
                nowEpochSeconds(),
                entry.colorRgba,
                entry.fontSizeDp,
                entry.fontWeight,
                entry.italic,
                entry.textAlign,
                entry.letterSpacingDp);
    }
}
