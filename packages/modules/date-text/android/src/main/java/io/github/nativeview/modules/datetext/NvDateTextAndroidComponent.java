package io.github.nativeview.modules.datetext;

import android.graphics.Canvas;
import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.TablePaintCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.datetext.generated.NvDateTextTables;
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

    private final LiveSecondTicker ticker;
    private final DateTextCanvasPainter painter = new DateTextCanvasPainter();
    private final SceneSemantics.TextStyle scratchStyle = new SceneSemantics.TextStyle();
    private final TablePaintCache<Entry> cache =
            new TablePaintCache<>(Entry::new, this::bindRow, true, false, this::onDrop);

    private TableReader currentTypo;

    /** Creates a component reading the system wall clock with a coalesced 1 Hz live repaint driver. */
    public NvDateTextAndroidComponent() {
        this(System::currentTimeMillis, true);
    }

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    public NvDateTextAndroidComponent(LongSupplier nowEpochSeconds) {
        this(toMillis(nowEpochSeconds), false);
    }

    private NvDateTextAndroidComponent(LongSupplier nowEpochMillis, boolean liveClock) {
        this.ticker = new LiveSecondTicker(nowEpochMillis, liveClock);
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

    boolean isTickScheduledForTest() { return ticker.isScheduled(); }

    int liveNodeCountForTest() { return ticker.liveNodeCount(); }

    @Override
    public Key64 tableKey() { return NvDateTextTables.DateText.KEY; }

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
        final NvDateTextTables.DateText.Row decoded = NvDateTextTables.DateText.Row.decode(table, row);
        final long startS = decoded.startEpochS;
        final long targetS = decoded.targetEpochS;
        final DateTextModel.Mode mode = DateTextModel.Mode.fromWire(decoded.mode);
        final String fallback = decoded.fallbackLen > 0
                ? scene.text(table, row, NvDateTextTables.DateText.FALLBACK)
                : "";

        ticker.setLive(nodeId, DateTextModel.isTimeVarying(startS, targetS, mode, fallback));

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
                ticker.nowEpochSeconds(),
                entry.colorRgba,
                entry.fontSizeDp,
                entry.fontWeight,
                entry.italic,
                entry.textAlign,
                entry.letterSpacingDp);
    }
}
