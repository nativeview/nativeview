package io.github.nativeview.android;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.os.Handler;
import android.os.Looper;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;

import java.util.HashSet;
import java.util.Iterator;
import java.util.Objects;
import java.util.function.Consumer;
import java.util.function.IntConsumer;
import java.util.function.LongSupplier;

/**
 * Table-major custom-paint component hosted inside a shared, container-capable
 * {@link NvAndroidPaintView}.
 *
 * <p>Instances live inside capability modules (e.g. {@code packages/modules/svg/android},
 * {@code packages/modules/canvas/android}) and are registered into
 * {@link NvAndroidComponentRegistry} without editing {@code packages/backends/android}.
 */
public interface NvAndroidPaintComponent extends NvAndroidComponent {
    /** Current OS preference, including transitions without scene changes. */
    default void setReducedMotion(boolean reduced) {}

    /** Which layer this component paints in (default {@link NvPaintLayer#BEFORE_BORDERS}). */
    default NvPaintLayer paintLayer() { return NvPaintLayer.BEFORE_BORDERS; }

    /** Table-major frame preparation invoked once per frame while this component's table is active. */
    void prepareBatch(SceneReader scene, TableReader table, FrameHost host, float density, boolean fullSync, IntConsumer invalidateNode);

    /** Paints {@code nodeId} into {@code canvas} at {@code (widthPx, heightPx)} and {@code density}. */
    void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density);

    /** Creates an anti-aliased fill {@link Paint} for custom paint components. */
    static Paint newFillPaint() {
        final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        p.setStyle(Paint.Style.FILL);
        return p;
    }

    /** Creates an anti-aliased round-cap/round-join stroke {@link Paint} for custom paint components. */
    static Paint newStrokePaint() {
        final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        p.setStyle(Paint.Style.STROKE);
        p.setStrokeCap(Paint.Cap.ROUND);
        p.setStrokeJoin(Paint.Join.ROUND);
        return p;
    }

    /** Coalesced 1 Hz main-looper repaint driver shared by live time-varying components. */
    final class LiveSecondTicker {
        /** Per-node 1 Hz tick handler; returning {@code false} removes the node from the live set. */
        @FunctionalInterface
        public interface NodeTickHandler {
            boolean onSecondTick(int nodeId, long nowEpochSeconds);
        }

        private final LongSupplier nowEpochMillis;
        private final boolean liveClock;
        private final NodeTickHandler onNodeTick;
        private final HashSet<Integer> liveNodes = new HashSet<>();
        private final Runnable tickRunnable = this::onTick;
        private IntConsumer lastInvalidate;
        private Handler mainHandler;
        private boolean tickScheduled;

        public LiveSecondTicker(LongSupplier nowEpochMillis, boolean liveClock) {
            this(nowEpochMillis, liveClock, null);
        }

        public LiveSecondTicker(LongSupplier nowEpochMillis, boolean liveClock, NodeTickHandler onNodeTick) {
            this.nowEpochMillis = Objects.requireNonNull(nowEpochMillis, "nowEpochMillis");
            this.liveClock = liveClock;
            this.onNodeTick = onNodeTick;
        }

        public long nowEpochSeconds() { return Math.floorDiv(nowEpochMillis.getAsLong(), 1000L); }
        public boolean isScheduled() { return tickScheduled; }
        public int liveNodeCount() { return liveNodes.size(); }

        public void setLive(int nodeId, boolean live) {
            if (!liveClock) return;
            if (live) liveNodes.add(nodeId); else liveNodes.remove(nodeId);
        }

        /** Updates {@code nodeId}'s live membership and schedules/cancels the 1 Hz tick immediately. */
        public void setLiveAndSync(int nodeId, boolean live) {
            if (live && liveClock) { liveNodes.add(nodeId); ensureTickScheduled(); }
            else { liveNodes.remove(nodeId); if (liveNodes.isEmpty()) cancelTick(); }
        }

        public void remove(int nodeId) { liveNodes.remove(nodeId); }

        public void clear() {
            liveNodes.clear();
            cancelTick();
            lastInvalidate = null;
        }

        public void prepareWithTypography(
                TablePaintCache<?> cache,
                SceneReader scene,
                TableReader table,
                boolean fullSync,
                IntConsumer invalidateNode,
                Consumer<TableReader> setTypo) {
            lastInvalidate = invalidateNode;
            setTypo.accept(scene.findTable(NvTables.Typography.KEY));
            try {
                cache.prepareBatch(scene, table, fullSync, invalidateNode);
            } finally {
                setTypo.accept(null);
            }
            if (liveClock && !liveNodes.isEmpty()) ensureTickScheduled(); else cancelTick();
        }

        private void ensureTickScheduled() {
            if (tickScheduled || !liveClock || liveNodes.isEmpty() || (onNodeTick == null && lastInvalidate == null)) return;
            if (mainHandler == null) {
                final Looper main = Looper.getMainLooper();
                if (main == null) return;
                mainHandler = new Handler(main);
            }
            long delayMs = 1000L - Math.floorMod(nowEpochMillis.getAsLong(), 1000L);
            if (delayMs <= 0L || delayMs > 1000L) delayMs = 1000L;
            tickScheduled = true;
            mainHandler.postDelayed(tickRunnable, delayMs);
        }

        private void onTick() {
            tickScheduled = false;
            if (!liveClock || liveNodes.isEmpty()) return;
            if (onNodeTick != null) {
                final long nowS = nowEpochSeconds();
                final Iterator<Integer> it = liveNodes.iterator();
                while (it.hasNext()) { if (!onNodeTick.onSecondTick(it.next(), nowS)) it.remove(); }
                if (!liveNodes.isEmpty()) ensureTickScheduled();
                return;
            }
            final IntConsumer invalidate = lastInvalidate;
            if (invalidate == null) return;
            for (Integer nodeId : liveNodes) invalidate.accept(nodeId);
            ensureTickScheduled();
        }

        private void cancelTick() {
            if (tickScheduled && mainHandler != null) mainHandler.removeCallbacks(tickRunnable);
            tickScheduled = false;
        }
    }
}
