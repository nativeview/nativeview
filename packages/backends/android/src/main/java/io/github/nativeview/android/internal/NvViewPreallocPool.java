package io.github.nativeview.android.internal;

import android.content.Context;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.MessageQueue;
import android.view.Display;
import android.view.View;
import android.view.WindowManager;
import android.widget.ScrollView;
import android.widget.TextView;

import io.github.nativeview.host.IdlePreallocPlanner;
import io.github.nativeview.host.IdlePreallocPlanner.Kind;
import io.github.nativeview.host.IdlePreallocPlanner.PreallocBudget;
import io.github.nativeview.host.IdlePreallocPlanner.ViewPool;
import io.github.nativeview.host.generated.NvAbi;

import java.lang.ref.WeakReference;
import java.util.function.LongSupplier;

/**
 * Thin Android glue over {@link IdlePreallocPlanner.ViewPool} preallocating pristine
 * {@link NvBoxViews.BoxFrameLayout}, {@link NvTextView}, and {@link ScrollView} instances during
 * {@link MessageQueue.IdleHandler} inter-frame slack while avoiding Activity leaks, overrun jank,
 * and cross-thread races.
 */
public final class NvViewPreallocPool {
    public static final long DEFAULT_FRAME_BUDGET_NANOS = 16_666_666L;

    /** Converts a display refresh rate in Hz into a nanosecond frame budget (clamped `[1, 1000]` Hz). */
    public static long targetFrameNanosForRefreshRate(float refreshHz) {
        if (!Float.isFinite(refreshHz) || refreshHz < 1f) return DEFAULT_FRAME_BUDGET_NANOS;
        final double clamped = Math.min(1000.0, refreshHz);
        return Math.max(1_000_000L, (long) (1_000_000_000.0 / clamped));
    }

    /** Resolves the active display's frame budget in nanoseconds (falls back to 60 Hz when unavailable). */
    public static long resolveDisplayFrameBudgetNanos(View view, Context context) {
        Display display = view != null ? view.getDisplay() : null;
        if (display == null && context != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            try { display = context.getDisplay(); } catch (UnsupportedOperationException ignored) {}
        }
        if (display == null && context != null) {
            final WindowManager wm = context.getSystemService(WindowManager.class);
            if (wm != null) display = readLegacyDefaultDisplay(wm);
        }
        return display != null ? targetFrameNanosForRefreshRate(display.getRefreshRate()) : DEFAULT_FRAME_BUDGET_NANOS;
    }

    @SuppressWarnings("deprecation")
    private static Display readLegacyDefaultDisplay(WindowManager wm) { return wm.getDefaultDisplay(); }
    /** Static weak wrapper so global {@code MainLooper} never pins a surface or Activity. */
    private static final class WeakIdleHandler implements MessageQueue.IdleHandler {
        private final WeakReference<NvViewPreallocPool> ref;

        WeakIdleHandler(NvViewPreallocPool pool) { this.ref = new WeakReference<>(pool); }

        @Override
        public boolean queueIdle() {
            final NvViewPreallocPool pool = ref.get();
            return pool != null && pool.onIdle();
        }
    }

    private Context context;
    private final ViewPool<View> pool;
    private final LongSupplier clockNs;
    private final Handler mainHandler;
    private final MessageQueue.IdleHandler idleHandler = new WeakIdleHandler(this);
    private long frameBudgetNs = DEFAULT_FRAME_BUDGET_NANOS;
    private long lastFrameStartNs;
    private long lastFrameEndNs;
    private boolean hasLastFrame;
    private boolean hasLastFrameEnd;
    private boolean attached;
    private boolean idleRegistered;
    private boolean closed;
    private int lastMemoryPressureLevel;
    private int poolHits;
    private int poolMisses;

    public NvViewPreallocPool(Context context) { this(context, PreallocBudget.defaults(), System::nanoTime); }

    public NvViewPreallocPool(Context context, PreallocBudget budget, LongSupplier clockNs) {
        this.context = context;
        this.pool = new ViewPool<>(budget);
        this.clockNs = clockNs != null ? clockNs : System::nanoTime;
        final Looper main = Looper.getMainLooper();
        this.mainHandler = main != null ? new Handler(main) : null;
    }

    public void setFrameBudgetNs(long budgetNs) { if (budgetNs > 0L) frameBudgetNs = budgetNs; }
    public long frameBudgetNs() { return frameBudgetNs; }

    public void onFrameStart() {
        lastFrameStartNs = clockNs.getAsLong();
        hasLastFrame = true;
        hasLastFrameEnd = false;
    }

    public void onFrameEnd() {
        if (hasLastFrame) {
            lastFrameEndNs = clockNs.getAsLong();
            hasLastFrameEnd = true;
        }
    }

    public void onAttach(View view, Context ctx) {
        if (!isMainThread()) { postMain(() -> onAttach(view, ctx)); return; }
        if (closed) return;
        attached = true;
        setFrameBudgetNs(resolveDisplayFrameBudgetNanos(view, ctx));
        if (lastMemoryPressureLevel != NvAbi.MEMORY_PRESSURE_CRITICAL && pool.planner().isPaused()) {
            lastMemoryPressureLevel = 0;
            pool.resume();
        }
        scheduleIfNeeded();
    }

    public void onDetach() {
        if (!isMainThread()) { postMain(this::onDetach); return; }
        attached = false;
        removeIdleHandler();
        pool.drain();
    }

    public void onWindowVisibilityChanged(int visibility) {
        if (!isMainThread()) { postMain(() -> onWindowVisibilityChanged(visibility)); return; }
        if (closed || visibility != View.VISIBLE) return;
        if (lastMemoryPressureLevel != NvAbi.MEMORY_PRESSURE_CRITICAL && pool.planner().isPaused()) {
            resumeAfterMemoryPressure();
        }
    }

    public void onConfigChanged(View view, Context ctx) {
        if (!isMainThread()) { postMain(() -> onConfigChanged(view, ctx)); return; }
        if (closed) return;
        removeIdleHandler();
        pool.drain();
        setFrameBudgetNs(resolveDisplayFrameBudgetNanos(view, ctx));
        scheduleIfNeeded();
    }

    public void scheduleIfNeeded() {
        if (closed || !attached || context == null || idleRegistered || !pool.needsPrealloc()) return;
        final MessageQueue queue = mainQueue();
        if (queue == null) return;
        idleRegistered = true;
        queue.addIdleHandler(idleHandler);
    }

    public int runIdleSlice() {
        assertMainThread("runIdleSlice");
        if (closed || context == null) return 0;
        final long now = clockNs.getAsLong();
        if (hasLastFrameEnd && IdlePreallocPlanner.isInOverrunCooldown(
                now, lastFrameStartNs, lastFrameEndNs, frameBudgetNs)) {
            return 0;
        }
        final long origin = (hasLastFrame && (now - lastFrameStartNs) >= 0L
                && (now - lastFrameStartNs) < frameBudgetNs) ? lastFrameStartNs : now;
        return pool.runIdleSlice(frameBudgetNs, clockNs, this::createPristine, origin);
    }

    public NvBoxViews.BoxFrameLayout acquireBox(Context fallback) {
        assertMainThread("acquireBox");
        final View hit = pool.acquire(Kind.CONTAINER);
        if (hit instanceof NvBoxViews.BoxFrameLayout) { poolHits++; return (NvBoxViews.BoxFrameLayout) hit; }
        poolMisses++;
        return NvBoxViews.newBoxView(context != null ? context : fallback);
    }

    public TextView acquireText(Context fallback) {
        assertMainThread("acquireText");
        final View hit = pool.acquire(Kind.TEXT);
        if (hit instanceof TextView) { poolHits++; return (TextView) hit; }
        poolMisses++;
        return NvViewStyle.createTextView(context != null ? context : fallback);
    }

    public ScrollView acquireScroll(Context fallback) {
        assertMainThread("acquireScroll");
        final View hit = pool.acquire(Kind.SCROLL);
        if (hit instanceof ScrollView) { poolHits++; return (ScrollView) hit; }
        poolMisses++;
        return NvBoxViews.newScrollView(context != null ? context : fallback);
    }

    public int drain() {
        if (!isMainThread()) { postMain(this::drain); return 0; }
        removeIdleHandler();
        return pool.drain();
    }

    public int onMemoryPressure(int level) {
        if (!isMainThread()) { postMain(() -> onMemoryPressure(level)); return 0; }
        lastMemoryPressureLevel = level;
        removeIdleHandler();
        return pool.onTrimMemory();
    }

    public void resumeAfterMemoryPressure() {
        if (!isMainThread()) { postMain(this::resumeAfterMemoryPressure); return; }
        if (closed || context == null) return;
        lastMemoryPressureLevel = 0;
        pool.resume();
        scheduleIfNeeded();
    }

    public void destroy() {
        closed = true;
        attached = false;
        removeIdleHandler();
        pool.onTrimMemory();
        context = null;
    }

    public boolean isClosed() { return closed; }
    public boolean isAttached() { return attached; }
    public int totalPooled() { return pool.totalSize(); }
    public int pooledCount(Kind kind) { return pool.size(kind); }
    public int poolHits() { return poolHits; }
    public int poolMisses() { return poolMisses; }
    public void resetStats() { poolHits = 0; poolMisses = 0; }
    public boolean isIdleRegistered() { return idleRegistered; }
    public boolean hasContext() { return context != null; }
    public IdlePreallocPlanner planner() { return pool.planner(); }

    private boolean onIdle() {
        idleRegistered = false;
        if (closed || !attached || context == null || !pool.needsPrealloc()) return false;
        runIdleSlice();
        if (!closed && attached && context != null && pool.needsPrealloc()) {
            idleRegistered = true;
            return true;
        }
        return false;
    }

    private View createPristine(Kind kind) {
        if (context == null) return null;
        switch (kind) {
            case CONTAINER: return NvBoxViews.newBoxView(context);
            case TEXT: return NvViewStyle.createTextView(context);
            case SCROLL: return NvBoxViews.newScrollView(context);
            default: return null;
        }
    }

    private void removeIdleHandler() {
        if (!idleRegistered) return;
        idleRegistered = false;
        final MessageQueue queue = mainQueue();
        if (queue != null) queue.removeIdleHandler(idleHandler);
    }

    private void postMain(Runnable task) {
        if (mainHandler != null) mainHandler.post(task);
    }

    private static boolean isMainThread() {
        final Looper main = Looper.getMainLooper();
        return main == null || Looper.myLooper() == main;
    }

    private static void assertMainThread(String op) {
        if (!isMainThread()) {
            throw new IllegalStateException("NvViewPreallocPool." + op + " must run on the main thread");
        }
    }

    private static MessageQueue mainQueue() {
        final Looper main = Looper.getMainLooper();
        return main != null ? main.getQueue() : null;
    }
}
