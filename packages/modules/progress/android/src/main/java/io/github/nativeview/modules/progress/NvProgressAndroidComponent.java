package io.github.nativeview.modules.progress;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ProgressBar;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.progress.generated.NvProgressTables;

import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.Map;
import java.util.Objects;
import java.util.function.LongSupplier;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.progress}: mounts a
 * real horizontal {@link android.widget.ProgressBar} (subtag {@code 0}) when standalone or a
 * child-hosting {@link FrameLayout} (subtag {@code 1}) when visual children exist, evaluates
 * determinate, {@code countsDown}, indeterminate, and live 1 Hz timer-interval progress via
 * {@link ProgressModel}, and tints {@code progressTintList}/{@code indeterminateTintList}/
 * {@code progressBackgroundTintList} from {@code tint} or inherited {@code nv.typography} color.
 */
public final class NvProgressAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_PROGRESS_BAR = 0;
    static final int SUBTAG_CONTAINER = 1;
    static final int MAX_STEPS = 1000;

    private final LongSupplier nowEpochMillis;
    private final boolean liveClock;
    private final Map<Integer, NodeState> states = new HashMap<>();
    private final HashSet<Integer> liveNodes = new HashSet<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private final Runnable tickRunnable = this::onTick;
    private Handler mainHandler;
    private boolean tickScheduled;
    private int reconcileDepth;

    /** Creates a component reading the system wall clock with a coalesced 1 Hz live update driver. */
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

    /** Test hook: live 1 Hz update driver driven by an injectable epoch-milliseconds clock. */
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

    private long nowEpochSeconds() {
        return Math.floorDiv(nowEpochMillis.getAsLong(), 1000L);
    }

    @Override
    public Key64 tableKey() {
        return NvProgressTables.Progress.KEY;
    }

    @Override
    public boolean hasLeafMeasurer() {
        return true;
    }

    @Override
    public boolean measureLeaf(
            Context context,
            float density,
            float fontScale,
            NativeRuntime.TextMeasurer textMeasurer,
            LeafMeasure.Input in,
            float[] outWh) {
        return LeafMeasure.clampedBox(in, 120f, 8f, 0f, outWh);
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return ProgressCanvasPainter.hasVisualChildren(scene, nodeIndex, layout)
                ? SUBTAG_CONTAINER
                : SUBTAG_PROGRESS_BAR;
    }

    @Override
    public ViewGroup childContainer(View view) {
        return view instanceof FrameLayout ? (FrameLayout) view : null;
    }

    @Override
    public boolean watchesTypography() {
        return true;
    }

    @Override
    public boolean watchesChildren() {
        return true;
    }

    @Override
    public boolean ownsVisualStyle() {
        return true;
    }

    @Override
    public boolean ownsVisualStyle(int subtag) {
        return subtag == SUBTAG_PROGRESS_BAR;
    }

    @Override
    public void onReconcileStart() {
        reconcileDepth++;
    }

    @Override
    public void onReconcileEnd() {
        if (reconcileDepth > 0) reconcileDepth--;
    }

    @Override
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final float d = sanitizeDensity(density);
        final View view;
        final ProgressBar bar;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            bar = null;
        } else {
            bar = new ProgressBar(context, null, android.R.attr.progressBarStyleHorizontal);
            bar.setMax(MAX_STEPS);
            view = bar;
        }

        final NodeState state = new NodeState(view, bar, subtag, host, d);
        states.put(nodeId, state);

        view.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || state.host == null) return;
            if (hasFocus && v.isEnabled()) {
                state.host.send(r -> r.focus(nodeId, nowUs()));
            } else if (!hasFocus) {
                state.host.send(r -> r.blur(nodeId, nowUs()));
            }
        });

        if (bar != null) {
            state.layoutListener = (v, left, top, right, bottom, ol, ot, or, ob) -> {
                final int wPx = right - left;
                final int hPx = bottom - top;
                if (wPx == (or - ol) && hPx == (ob - ot)) return;
                if (wPx > 0 && hPx > 0 && state.density > 0f) {
                    state.widthDp = wPx / state.density;
                    state.heightDp = hPx / state.density;
                    applyGeometryClamp(state);
                }
            };
            bar.addOnLayoutChangeListener(state.layoutListener);
            state.attachListener = new View.OnAttachStateChangeListener() {
                @Override
                public void onViewAttachedToWindow(View v) {
                    if (liveClock
                            && ProgressModel.isTimeVarying(
                                    state.indeterminate, state.timerStartS, state.timerEndS)
                            && nowEpochSeconds() < state.timerEndS
                            && v.getVisibility() == View.VISIBLE) {
                        liveNodes.add(nodeId);
                        ensureTickScheduled();
                    }
                }

                @Override
                public void onViewDetachedFromWindow(View v) {
                    liveNodes.remove(nodeId);
                    if (liveNodes.isEmpty()) cancelTick();
                }
            };
            bar.addOnAttachStateChangeListener(state.attachListener);
        }

        applyRow(state, nodeId, scene, table, host, d);
        return view;
    }

    @Override
    public void sync(
            View view,
            int nodeId,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean full) {
        final NodeState state = states.get(nodeId);
        if (state == null || state.view != view) return;
        applyRow(state, nodeId, scene, table, host, sanitizeDensity(density));
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState state = states.remove(nodeId);
        liveNodes.remove(nodeId);
        if (liveNodes.isEmpty()) cancelTick();
        if (state != null) {
            state.detach();
        } else if (view != null) {
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }

    @Override
    public void clear() {
        for (NodeState state : states.values()) {
            state.detach();
        }
        states.clear();
        liveNodes.clear();
        cancelTick();
    }

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density) {
        st.host = host;
        st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;

        tables.bind(scene);
        st.widthDp = Math.max(0f, SceneSemantics.finite(scene.width(nodeIndex), 0f));
        st.heightDp = Math.max(0f, SceneSemantics.finite(scene.height(nodeIndex), 0f));

        final float value = table.f32(row, NvProgressTables.Progress.VALUE);
        final float total = table.f32(row, NvProgressTables.Progress.TOTAL);
        final boolean indeterminate = table.bool(row, NvProgressTables.Progress.INDETERMINATE);
        final boolean countsDown = table.bool(row, NvProgressTables.Progress.COUNTS_DOWN);
        final long startS = table.i64(row, NvProgressTables.Progress.TIMER_START_S);
        final long endS = table.i64(row, NvProgressTables.Progress.TIMER_END_S);
        final boolean hasTint = table.isPresent(row, NvProgressTables.Progress.TINT);
        final int tintRgba = hasTint ? table.color(row, NvProgressTables.Progress.TINT) : 0;
        final int inheritedColor = SceneSemantics.resolveInheritedColor(scene, tables.typography, nodeIndex);

        st.value = value;
        st.total = total;
        st.indeterminate = indeterminate;
        st.countsDown = countsDown;
        st.timerStartS = startS;
        st.timerEndS = endS;

        final boolean enabled = !SceneSemantics.disabled(scene, tables, nodeIndex);
        applyFocusable(st.view, enabled && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || st.progressBar == null) {
            liveNodes.remove(nodeId);
            if (liveNodes.isEmpty()) cancelTick();
            return;
        }

        final long nowS = nowEpochSeconds();
        final boolean hidden = SceneSemantics.displayNone(scene, nodeIndex)
                || SceneSemantics.effectiveVisibilityHidden(scene, tables, nodeIndex)
                || st.progressBar.getVisibility() != View.VISIBLE;
        final boolean isLive = liveClock
                && ProgressModel.isTimeVarying(indeterminate, startS, endS)
                && nowS < endS
                && !hidden;
        if (isLive) {
            liveNodes.add(nodeId);
            ensureTickScheduled();
        } else {
            liveNodes.remove(nodeId);
            if (liveNodes.isEmpty()) cancelTick();
        }

        int visBg = 0;
        int visBorderColor = 0;
        float visBorderWidth = 0f;
        float visRadius = 0f;
        float visOpacity = 1f;
        if (tables.visual != null) {
            final int vr = scene.rowOf(tables.visual, nodeIndex);
            if (vr >= 0) {
                visBg = tables.visual.color(vr, NvTables.Visual.BACKGROUND);
                visBorderColor = tables.visual.color(vr, NvTables.Visual.BORDER_COLOR);
                visBorderWidth = Math.max(
                        0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_WIDTH), 0f));
                visRadius = Math.max(
                        0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_RADIUS), 0f));
                final float rawOp = Math.max(
                        0f,
                        Math.min(
                                1f,
                                SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f)));
                if (rawOp < 1f) {
                    visOpacity = rawOp;
                }
            }
        }

        final ProgressBar bar = st.progressBar;
        if (bar.getMax() != MAX_STEPS) {
            bar.setMax(MAX_STEPS);
        }
        applyProgressValue(st, nowS);

        final int fgRgba = hasTint ? tintRgba : inheritedColor;
        final int fgArgb = Rgba.toArgb(fgRgba);
        final int bgArgb;
        if (Rgba.a(visBg) > 0) {
            bgArgb = Rgba.toArgb(visBg);
        } else {
            final int bgAlpha = Math.max(24, ((fgRgba >>> 24) * 51 + 127) / 255);
            bgArgb = (bgAlpha << 24) | (fgArgb & 0x00FF_FFFF);
        }
        if (!st.tintStyled || st.lastFgArgb != fgArgb) {
            final ColorStateList fgList = ColorStateList.valueOf(fgArgb);
            bar.setProgressTintList(fgList);
            bar.setIndeterminateTintList(fgList);
            st.lastFgArgb = fgArgb;
        }
        if (!st.tintStyled || st.lastBgArgb != bgArgb) {
            bar.setProgressBackgroundTintList(ColorStateList.valueOf(bgArgb));
            st.lastBgArgb = bgArgb;
        }
        st.tintStyled = true;

        if (bar.getAlpha() != visOpacity) {
            bar.setAlpha(visOpacity);
        }

        final boolean hasBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        st.resolvedRadiusDp = visRadius;
        if (hasBorder) {
            final int borderArgb = Rgba.toArgb(visBorderColor);
            final int strokePx = Math.max(1, Math.round(visBorderWidth * density));
            final GradientDrawable bg = st.background;
            if (!st.bgStyled || st.lastStrokePx != strokePx || st.lastBorderArgb != borderArgb) {
                bg.setColor(Color.TRANSPARENT);
                bg.setStroke(strokePx, borderArgb);
                st.lastStrokePx = strokePx;
                st.lastBorderArgb = borderArgb;
            }
            st.bgStyled = true;
            if (bar.getBackground() != bg) {
                bar.setBackground(bg);
            }
            applyGeometryClamp(st);
        } else if (st.bgStyled) {
            bar.setBackground(null);
            st.bgStyled = false;
            st.lastRadiusBits = -1;
        }
    }

    private static void applyProgressValue(NodeState st, long epochSeconds) {
        final ProgressBar bar = st.progressBar;
        if (bar == null) return;
        if (bar.isIndeterminate() != st.indeterminate) {
            bar.setIndeterminate(st.indeterminate);
        }
        if (!st.indeterminate) {
            final float frac = ProgressModel.computeFractionOrNaN(
                    st.value,
                    st.total,
                    false,
                    st.countsDown,
                    st.timerStartS,
                    st.timerEndS,
                    epochSeconds);
            final int step = Float.isNaN(frac)
                    ? 0
                    : Math.max(0, Math.min(MAX_STEPS, Math.round(frac * MAX_STEPS)));
            if (bar.getProgress() != step) {
                bar.setProgress(step);
            }
        }
    }

    private void ensureTickScheduled() {
        if (tickScheduled || !liveClock || liveNodes.isEmpty()) return;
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
        final long nowS = nowEpochSeconds();
        final Iterator<Integer> it = liveNodes.iterator();
        while (it.hasNext()) {
            final Integer nodeId = it.next();
            final NodeState st = states.get(nodeId);
            if (st == null || st.progressBar == null || st.progressBar.getVisibility() != View.VISIBLE) {
                it.remove();
                continue;
            }
            applyProgressValue(st, nowS);
            if (!ProgressModel.isTimeVarying(st.indeterminate, st.timerStartS, st.timerEndS)
                    || nowS >= st.timerEndS) {
                it.remove();
            }
        }
        if (!liveNodes.isEmpty()) {
            ensureTickScheduled();
        }
    }

    private void cancelTick() {
        if (tickScheduled && mainHandler != null) {
            mainHandler.removeCallbacks(tickRunnable);
        }
        tickScheduled = false;
    }

    private static void applyGeometryClamp(NodeState st) {
        if (st.progressBar == null || !st.bgStyled) return;
        final float maxRadiusDp = (st.widthDp > 0f && st.heightDp > 0f)
                ? Math.min(st.widthDp, st.heightDp) * 0.5f
                : st.resolvedRadiusDp;
        final float radiusPx = Math.min(st.resolvedRadiusDp, maxRadiusDp) * st.density;
        final int radiusBits = Float.floatToRawIntBits(radiusPx);
        if (st.lastRadiusBits != radiusBits) {
            st.background.setCornerRadius(radiusPx);
            st.lastRadiusBits = radiusBits;
        }
    }

    private static void applyFocusable(View view, boolean focusable) {
        if (Build.VERSION.SDK_INT >= 26) {
            final int mode = focusable ? View.FOCUSABLE : View.NOT_FOCUSABLE;
            if (view.getFocusable() != mode) view.setFocusable(mode);
        } else if (view.isFocusable() != focusable) {
            view.setFocusable(focusable);
        }
        if (view.isFocusableInTouchMode()) {
            view.setFocusableInTouchMode(false);
        }
    }

    private static float sanitizeDensity(float density) {
        return Float.isFinite(density) && density > 0f ? density : 1f;
    }

    private static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    private static final class NodeState {
        final View view;
        final ProgressBar progressBar;
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        View.OnLayoutChangeListener layoutListener;
        View.OnAttachStateChangeListener attachListener;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedRadiusDp;
        float value;
        float total;
        boolean indeterminate;
        boolean countsDown;
        long timerStartS;
        long timerEndS;
        boolean tintStyled;
        boolean bgStyled;
        int lastFgArgb;
        int lastBgArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits = -1;

        NodeState(View view, ProgressBar progressBar, int subtag, FrameHost host, float density) {
            this.view = view;
            this.progressBar = progressBar;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void detach() {
            if (progressBar != null) {
                if (layoutListener != null) {
                    progressBar.removeOnLayoutChangeListener(layoutListener);
                    layoutListener = null;
                }
                if (attachListener != null) {
                    progressBar.removeOnAttachStateChangeListener(attachListener);
                    attachListener = null;
                }
            }
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }
}
