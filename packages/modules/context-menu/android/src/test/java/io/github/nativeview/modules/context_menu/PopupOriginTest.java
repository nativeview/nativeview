package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.Binder;
import android.os.IBinder;
import android.os.Looper;
import android.view.Display;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ListView;

import io.github.nativeview.android.ControlAppearance;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;

/** Robolectric unit tests for PopupLists pre-API 29 async WMS origin tracking and RTL relayouts. */
@RunWith(RobolectricTestRunner.class)
public final class PopupOriginTest {
    static final class AsyncWmHarness {
        final Context ctx;
        final WindowManager realWm;
        final FrameLayout panelRoot;
        final View panelAnchor;
        final int[] hostOrigin;
        final int[] panelOrigin;
        final int[] probeOrigin;
        boolean panelLags, probeLags, delayProbeLayout, failProbeAdd, failNextMenuAdd;
        final boolean async;
        final Map<View, int[]> committed = new IdentityHashMap<>();
        final Map<View, Deque<int[]>> queued = new IdentityHashMap<>();
        final List<View> added = new ArrayList<>();
        final List<View> activeProbes = new ArrayList<>();
        WindowManager.LayoutParams lastProbeLp;
        int lastRootType = WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL;
        final PopupLists popupLists;
        int updateCalls, probeAddAttempts;

        AsyncWmHarness(int frameW, int frameH, int originX, int originY, boolean async, boolean subWindowAnchor) {
            FrameLayout activityRoot = ControlAppearance.attachedRoot();
            this.ctx = activityRoot.getContext();
            this.realWm = ctx.getSystemService(WindowManager.class);
            this.hostOrigin = new int[]{originX, originY};
            this.panelOrigin = new int[]{originX, originY};
            this.probeOrigin = new int[]{originX, originY};
            this.async = async;
            final IBinder subToken = subWindowAnchor ? new Binder() : null;
            this.panelRoot = new FrameLayout(ctx) {
                @Override public void getWindowVisibleDisplayFrame(Rect outRect) {
                    outRect.set(0, 0, frameW, frameH);
                }
                @Override public void getLocationOnScreen(int[] out) {
                    ViewGroup.LayoutParams raw = getLayoutParams();
                    int lx = raw instanceof WindowManager.LayoutParams ? ((WindowManager.LayoutParams) raw).x : 0;
                    int ly = raw instanceof WindowManager.LayoutParams ? ((WindowManager.LayoutParams) raw).y : 0;
                    out[0] = (panelLags ? panelOrigin[0] : hostOrigin[0]) + lx;
                    out[1] = (panelLags ? panelOrigin[1] : hostOrigin[1]) + ly;
                }
                @Override public IBinder getApplicationWindowToken() {
                    return subToken != null ? subToken : super.getApplicationWindowToken();
                }
            };
            this.panelAnchor = new View(ctx) {
                @Override public IBinder getApplicationWindowToken() {
                    return subToken != null ? subToken : super.getApplicationWindowToken();
                }
            };
            panelRoot.addView(panelAnchor, new FrameLayout.LayoutParams(48, 48));
            int type = subWindowAnchor
                    ? WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL
                    : WindowManager.LayoutParams.TYPE_APPLICATION;
            realWm.addView(panelRoot, new WindowManager.LayoutParams(120, 100, type, 0, PixelFormat.TRANSLUCENT));
            added.add(panelRoot);

            WindowManager fakeWm = new WindowManager() {
                @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
                @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
                @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
                @Override public void removeView(View view) {
                    activeProbes.remove(view);
                    realWm.removeView(view);
                }
                @Override public void removeViewImmediate(View view) {
                    activeProbes.remove(view);
                    realWm.removeViewImmediate(view);
                }
                @Override public void addView(View view, ViewGroup.LayoutParams params) {
                    WindowManager.LayoutParams w = (WindowManager.LayoutParams) params;
                    if (!(view instanceof FrameLayout)) {
                        probeAddAttempts++;
                        if (failProbeAdd) throw new WindowManager.BadTokenException("simulated bad token");
                        assertEquals("originProbe x must be 0", 0, w.x);
                        assertEquals("originProbe y must be 0", 0, w.y);
                        assertEquals("originProbe gravity must be TOP|LEFT", Gravity.TOP | Gravity.LEFT, w.gravity);
                        int reqFlags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                                | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                                | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS;
                        assertEquals("originProbe flags", reqFlags, w.flags & reqFlags);
                        assertTrue("originProbe token must be non-null", w.token != null);
                        assertEquals("originProbe type must match root", lastRootType, w.type);
                        lastProbeLp = w;
                        activeProbes.add(view);
                        realWm.addView(view, params);
                        if (!delayProbeLayout) view.layout(0, 0, w.width, w.height);
                        return;
                    }
                    if (failNextMenuAdd) {
                        failNextMenuAdd = false;
                        throw new WindowManager.BadTokenException("simulated menu add failure");
                    }
                    lastRootType = w.type;
                    committed.put(view, new int[]{w.x, w.y});
                    realWm.addView(view, params);
                }
                @Override public void updateViewLayout(View view, ViewGroup.LayoutParams params) {
                    if (++updateCalls > 20) {
                        throw new AssertionError("updateViewLayout oscillated > 20 times");
                    }
                    WindowManager.LayoutParams w = (WindowManager.LayoutParams) params;
                    if (async) {
                        queued.computeIfAbsent(view, k -> new ArrayDeque<>()).addLast(new int[]{w.x, w.y});
                    } else {
                        committed.put(view, new int[]{w.x, w.y});
                        realWm.updateViewLayout(view, params);
                    }
                }
            };
            Context wmCtx = new ContextWrapper(ctx) {
                @Override public Object getSystemService(String name) {
                    return WINDOW_SERVICE.equals(name) ? fakeWm : super.getSystemService(name);
                }
            };
            this.popupLists = new PopupLists(wmCtx) {
                @Override View createOriginProbe() {
                    return new View(getBaseContext()) {
                        @Override public boolean isAttachedToWindow() {
                            return super.isAttachedToWindow() || (isLaidOut() && activeProbes.contains(this));
                        }
                        @Override public void getLocationOnScreen(int[] out) {
                            WindowManager.LayoutParams w = (WindowManager.LayoutParams) getLayoutParams();
                            int[] src = probeLags ? probeOrigin : hostOrigin;
                            out[0] = src[0] + (w != null ? w.x : 0);
                            out[1] = src[1] + (w != null ? w.y : 0);
                        }
                    };
                }
            };
        }

        FrameLayout addMenu(int initX, int initY, int initW, int rowW, boolean layOut) {
            final IBinder subToken = panelAnchor.getApplicationWindowToken();
            FrameLayout decor = new FrameLayout(ctx) {
                @Override public void getLocationOnScreen(int[] out) {
                    int[] pos = committed.get(this);
                    out[0] = hostOrigin[0] + (pos != null ? pos[0] : 0);
                    out[1] = hostOrigin[1] + (pos != null ? pos[1] : 0);
                }
                @Override public void getWindowVisibleDisplayFrame(Rect outRect) {
                    outRect.set(-100000, -100000, 100000, 100000);
                }
                @Override public IBinder getApplicationWindowToken() {
                    return subToken != null ? subToken : super.getApplicationWindowToken();
                }
            };
            ListView list = new ListView(ctx) {
                @Override public IBinder getApplicationWindowToken() {
                    return subToken != null ? subToken : super.getApplicationWindowToken();
                }
            };
            list.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 1; }
                @Override public Object getItem(int pos) { return "Wide"; }
                @Override public long getItemId(int pos) { return pos; }
                @Override public View getView(int pos, View convertView, ViewGroup parent) {
                    return new View(ctx) {
                        @Override protected void onMeasure(int wSpec, int hSpec) { setMeasuredDimension(rowW, 48); }
                    };
                }
            });
            decor.addView(list, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                    initW, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL,
                    WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS, PixelFormat.TRANSLUCENT);
            lp.token = subToken;
            lp.x = initX;
            lp.y = initY;
            popupLists.addView(decor, lp);
            added.add(decor);
            if (layOut) layoutMenu(decor, initW, 120);
            return decor;
        }

        void layoutMenu(FrameLayout decor, int w, int h) {
            decor.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, w, h);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }

        void commitAsync() {
            for (Map.Entry<View, Deque<int[]>> e : queued.entrySet()) {
                Deque<int[]> q = e.getValue();
                if (!q.isEmpty()) committed.put(e.getKey(), q.pollLast());
                q.clear();
            }
            queued.clear();
        }

        void commitOne(View view) {
            Deque<int[]> q = queued.get(view);
            if (q != null && !q.isEmpty()) committed.put(view, q.pollFirst());
        }

        void close() {
            for (int i = added.size() - 1; i >= 0; i--) {
                View v = added.get(i);
                if (v == panelRoot) realWm.removeView(v);
                else popupLists.removeView(v);
            }
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            assertTrue("zero leaked originProbes on close, remaining=" + activeProbes.size(), activeProbes.isEmpty());
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29SubWindowOriginSurvivesClampResetAndHostMove() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, false, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 360, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();

            // First layout without remeasure (anchor == null) must NOT read (-100000..100000).
            h.popupLists.onGlobalLayout();
            assertEquals("initial static clamp should fit [0, 360]", -60, lp.x);
            assertEquals("initial screen right", 360, h.hostOrigin[0] + lp.x + lp.width);

            // Bind sub-window anchor and verify PopupWindow resetting lp.x=100 does not corrupt origin.
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("clamped after remeasure", -60, lp.x);
            lp.x = 100;
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("updateViewLayout clamp-reset must preserve origin=100", -60, lp.x);
            assertEquals("screen right after updateViewLayout reset", 360, h.hostOrigin[0] + lp.x + lp.width);

            // Move host window right while clamped (origin 100 -> 260): origin must not stay frozen at 100.
            h.hostOrigin[0] = 260;
            h.popupLists.onGlobalLayout();
            assertEquals("host move while clamped must update origin to 260", -220, lp.x);
            assertEquals("screen right after host move", 360, h.hostOrigin[0] + lp.x + lp.width);

            // Move host back left so naturalX=100 fits inside [0, 360]: L0 restores naturalX.
            h.hostOrigin[0] = -80;
            h.popupLists.onGlobalLayout();
            assertEquals("returning host left restores naturalX=100", 100, lp.x);
            assertEquals("screen left restored", 20, h.hostOrigin[0] + lp.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29AsyncWmsConvergesWithoutOscillation() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 360, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("frame 1 clamped lp.x", -60, lp.x);

            // Same-frame dispatchOnPreDraw fires BEFORE async WMS commits.
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("same-frame preDraw must not corrupt lp.x", -60, lp.x);
            h.commitAsync();

            for (int frame = 2; frame <= 6; frame++) {
                decor.getViewTreeObserver().dispatchOnPreDraw();
                h.commitAsync();
                int[] pos = new int[2];
                decor.getLocationOnScreen(pos);
                assertEquals("frame " + frame + " lp.x", -60, lp.x);
                assertEquals("frame " + frame + " screen right", 360, pos[0] + lp.width);
            }
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29UpdateBeforeFirstLayoutNeverOverflowsOrigin() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 360, false);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            // PopupWindow adjusts lp.x before first layout completes (!list.isLaidOut()).
            lp.x = 120;
            h.popupLists.updateViewLayout(decor, lp);
            // Intentionally lay out BEFORE async commit updates loc (the exact P1-2 / P2-1 trigger).
            h.layoutMenu(decor, 160, 120);
            h.popupLists.onGlobalLayout();
            assertEquals("Frame 1 must calibrate from addView appliedX=100 -> lp.x=-60", -60, lp.x);
            h.commitAsync();
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitAsync();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("post-commit screen right fits 360", 360, pos[0] + lp.width);
            assertEquals("post-commit lp.x stays -60", -60, lp.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29RootListSwapPreservesOriginDuringUncommittedChildUpdate() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h.addMenu(20, 40, 120, 180, true);
            FrameLayout l1 = h.addMenu(200, 40, 120, 180, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            // Frame 1 clamps L0 -> -100, L1 -> 80 (both async; L1 still on screen at 100+200=300).
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("L1 queued at 80", 80, lp1.x);

            // Detach L0 BEFORE L1's async commit lands: rootList swaps to L1 without corrupting origin=100.
            h.realWm.removeView(l0);
            h.added.remove(l0);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            assertEquals("L0 detached leaving L1 as sole root", 1, h.popupLists.lists.size());
            assertEquals("promoted L1 must keep lp1.x=80 before commit (origin=100 preserved)", 80, lp1.x);
            h.commitAsync();
            l1.getViewTreeObserver().dispatchOnPreDraw();
            h.commitAsync();
            int[] p1 = new int[2];
            l1.getLocationOnScreen(p1);
            assertEquals("promoted L1 keeps origin=100 and fits [0, 360]", 180, p1[0]);
            assertEquals("promoted L1 right edge <= 360", 360, p1[0] + lp1.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29PipelinedTwoUpdateAsyncCommitsPreserveOrigin() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            // Update #1: clamps lp.x = -60 (async, queued [(-60, 40)]).
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("update #1 lp.x", -60, lp.x);
            // Update #2 BEFORE Update #1 commits: PopupWindow nudges lp.x -> -99 (fits in [-100, 260]).
            lp.x = -99;
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("update #2 lp.x", -99, lp.x);

            // Commit ONLY Update #1 (-60 -> screen x=40): must recognize Update #1, NOT corrupt origin to 139!
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("after Update #1 commit, lp.x must stay -99", -99, lp.x);

            // Commit Update #2 (-99 -> screen x=1): converges cleanly.
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final lp.x", -99, lp.x);
            assertEquals("final screen left", 1, pos[0]);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29HostMoveDuringInFlightCommitReclampsCleanly() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 360, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            // Update #1 clamps lp.x: 100 -> -60 (still in flight, screen still 100+100=200).
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("update #1 clamped", -60, lp.x);

            // Host moves 100 -> 150 WHILE Update #1 is uncommitted (screen moves 200 -> 250).
            h.hostOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("reclamped for hostOrigin=150", -110, lp.x);

            // Drain Update #1 (-60 -> screen 90) then Update #2 (-110 -> screen 40).
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("Update #1 landing must not overwrite lp.x=-110", -110, lp.x);
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final lp.x for hostOrigin=150", -110, lp.x);
            assertEquals("final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29CascadeClearsPendingCommitBeforeHostMovesToOldPendingX() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            // Start L0 unclamped (20 + 180 = 200 <= 260), then add L1 so L0+L1=360 clamps L0 20 -> -100 (pendingLocX = 120).
            FrameLayout l0 = h.addMenu(20, 40, 120, 180, true);
            FrameLayout l1 = h.addMenu(200, 40, 120, 180, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();

            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("frame 1 L0 clamped", -100, lp0.x);
            assertEquals("frame 1 L1 flush", 80, lp1.x);
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h.commitAsync();

            // Frame 2: WMS committed (-100, 80); dispatchOnPreDraw must clear pendingLocX even with 2 lists.
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("frame 2 L0 stable", -100, lp0.x);

            // Frame 3: Move hostOrigin 100 -> 220 so L0 screen X == 220 + (-100) == 120 (old pendingLocX!).
            h.hostOrigin[0] = 220;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h.commitAsync();
            int[] p0 = new int[2], p1 = new int[2];
            l0.getLocationOnScreen(p0);
            l1.getLocationOnScreen(p1);
            assertEquals("L0 reclamped on-screen", 0, p0[0]);
            assertEquals("L1 right edge fits display", 360, p1[0] + lp1.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void rtlWidenedPopupDoesNotDoubleSubtractOnAnchorShift() {
        AsyncWmHarness h = new AsyncWmHarness(1280, 800, 0, 0, false, false);
        try {
            h.ctx.getApplicationInfo().flags |= android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL;
            h.panelRoot.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
            h.panelAnchor.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
            assertEquals(View.LAYOUT_DIRECTION_RTL, h.panelAnchor.getLayoutDirection());
            h.popupLists.setGravity(Gravity.START);

            // L0 initially opens at width=196 anchored to right edge 1000 (x = 804).
            FrameLayout decor = h.addMenu(804, 100, 196, 500, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("widened RTL L0 keeps right edge at 1000", 500, lp.x);
            assertEquals("widened width", 500, lp.width);

            // Anchor shifts +20 px right (right edge 1020): Android alignToAnchor() computes lp.x=520 using lp.width=500.
            lp.x = 520;
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("RTL alignToAnchor must not double-subtract (widths[0] - naturalWidth)", 520, lp.x);
            assertEquals("RTL right edge tracks shifted anchor", 1020, lp.x + lp.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void ltrEndAndRightGravityKeepRightEdgeFixedWhenWidening() {
        for (int gravity : new int[]{Gravity.END, Gravity.RIGHT}) {
            AsyncWmHarness h = new AsyncWmHarness(1280, 800, 0, 0, false, false);
            try {
                h.popupLists.setGravity(gravity);
                FrameLayout decor = h.addMenu(804, 100, 196, 500, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h.popupLists.remeasure(h.panelAnchor);
                assertEquals("LTR gravity=" + gravity + " keeps right edge at 1000", 500, lp.x);
                assertEquals("LTR gravity=" + gravity + " width", 500, lp.width);
            } finally {
                h.close();
            }
        }
    }
}
