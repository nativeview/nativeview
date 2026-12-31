package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNotSame;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.IBinder;
import android.os.Looper;
import android.view.Display;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ListView;

import io.github.nativeview.android.ControlAppearance;
import io.github.nativeview.modules.context_menu.PopupOriginTest.AsyncWmHarness;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** Pass 16 adversarial regressions covering P1-1..P1-3, P2-1..P2-3, and P3-1. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass16Test {
    @Test @Config(sdk = 35, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_1_followHostRecoversHostMoveAfterFixesCapOnApi35AppWindow() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, false);
        try {
            FrameLayout l0 = h.addMenu(0, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertNull("API 35 app window uses fromApp, not originProbe", h.popupLists.originProbe);
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Simulate WMS clamping L0 10px away for 10 frames until fixes == 8.
            h.committed.get(l0)[0] = 10;
            h.updateCalls = 0;
            for (int f = 0; f < 10; f++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                h.popupLists.onGlobalLayout();
            }
            assertEquals("circuit breaker stops at 8", 8, h.updateCalls);
            // Move host window right while fixes == 8; dispatch ONLY onPreDraw!
            h.hostOrigin[0] = 260;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertTrue("P1-1 app-window host move must bypass fixes==8 on preDraw", h.updateCalls > 8);
            assertEquals("P1-1 L0 must clamp to -20 (right=360)", -20, lp0.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_1_followHostRecoversHostMoveAfterFixesCapInFallbackMode() {
        for (boolean bindAnchor : new boolean[]{true, false}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h.failProbeAdd = true;
            try {
                FrameLayout l0 = h.addMenu(0, 40, 120, 120, true);
                FrameLayout l1 = h.addMenu(120, 40, 120, 120, true);
                WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
                if (bindAnchor) h.popupLists.remeasure(h.panelAnchor);
                else h.popupLists.onGlobalLayout();
                h.commitAsync();
                l0.getViewTreeObserver().dispatchOnPreDraw();
                // Pin L1 10px away from target so fixes genuinely saturates at 8 in fallback mode.
                h.committed.get(l1)[0] = 130;
                h.updateCalls = 0;
                for (int f = 0; f < 10; f++) {
                    h.queued.clear();
                    l0.getViewTreeObserver().dispatchOnPreDraw();
                    h.popupLists.onGlobalLayout();
                }
                assertEquals("fallback mode saturates fixes at 8", 8, h.updateCalls);
                // Now move host to 200 (200 + 240 = 440 > 360 -> lp0.x must clamp to -80); preDraw ONLY!
                h.hostOrigin[0] = 200;
                l0.getViewTreeObserver().dispatchOnPreDraw();
                assertTrue("P1-1 fallback bindAnchor=" + bindAnchor + " must bypass fixes==8 on preDraw",
                        h.updateCalls > 8);
                assertEquals("P1-1 fallback bindAnchor=" + bindAnchor + " clamps lp0.x=-80", -80, lp0.x);
            } finally {
                h.close();
            }
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_2_coalescedRoundTripAndWmsAdjustedCommitDoNotWedgeDriftRecovery() {
        // Part A: Coalesced same-frame 100 -> -60 -> 100, then later drift to 60.
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h1.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h1.popupLists.remeasure(h1.panelAnchor);
            h1.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h1.updateCalls = 0;
            lp0.x = -60;
            h1.popupLists.updateViewLayout(l0, lp0);
            lp0.x = 100;
            h1.popupLists.updateViewLayout(l0, lp0);
            // ViewRootImpl coalesces -60 -> 100 so -60 never commits; screen stays 200.
            h1.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Later external drift to 60 (screenX = 160) must NOT stay wedged by stale pending=[-60, 100].
            h1.committed.get(l0)[0] = 60;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertTrue("P1-2 coalesced A->B->A must recover later drift", h1.updateCalls > 2);
            h1.commitAsync();
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P1-2 recovered screenX after coalesced round-trip", 200, pos[0]);
        } finally {
            h1.close();
        }

        // Part B: Clamp 100 -> -60, WMS commits adjusted -50, then later drift to -10.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            assertEquals("clamped to -60", -60, lp0.x);
            // WMS adjusts commit to -50 (e.g. cutout/IME).
            h2.queued.clear();
            h2.committed.get(l0)[0] = -50;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Later drift to -10 must still recover (not wedged with pending=[-60]).
            h2.queued.clear();
            int callsBefore = h2.updateCalls;
            h2.committed.get(l0)[0] = -10;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertTrue("P1-2 WMS-adjusted commit must not wedge later drift recovery", h2.updateCalls > callsBefore);
            h2.commitAsync();
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P1-2 recovered screenX after WMS adjustment", 40, pos[0]);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_3_fallbackModePreservesOriginOnPipelinedCommitsHostMoveMidClampAndCancellation() {
        // Repro 1: Pipelined 100 -> 40 -> -20, Commit 1 (40, screenX=140) must NOT corrupt origin to 160.
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h1.failProbeAdd = true;
        try {
            FrameLayout l0 = h1.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h1.popupLists.remeasure(h1.panelAnchor);
            lp0.x = 40;
            h1.popupLists.updateViewLayout(l0, lp0);
            lp0.x = -20;
            h1.popupLists.updateViewLayout(l0, lp0);
            h1.commitOne(l0); // Commit 1 (40) lands at screenX=140; -20 still in flight!
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = 200; // Clamp probe: origin=100 -> 140 (corrupted origin=160 -> 80).
            h1.popupLists.updateViewLayout(l0, lp0);
            assertEquals("P1-3 Repro 1 pipelined Commit 1 must preserve origin=100", 140, lp0.x);
        } finally {
            h1.close();
        }

        // Repro 2: Clamp -60 in flight, host moves 100 -> 150 BEFORE Commit 1 (both with panelAnchor and anchor==null).
        for (boolean bindAnchor : new boolean[]{true, false}) {
            AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h2.failProbeAdd = true;
            try {
                FrameLayout l0 = h2.addMenu(100, 40, 160, 320, true);
                WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
                if (bindAnchor) h2.popupLists.remeasure(h2.panelAnchor);
                else h2.popupLists.onGlobalLayout();
                assertEquals("initial clamp", -60, lp0.x);
                h2.hostOrigin[0] = 150; // Before Commit 1 (-60) lands; screenX moves 200 -> 250.
                l0.getViewTreeObserver().dispatchOnPreDraw();
                assertEquals("P1-3 Repro 2 bindAnchor=" + bindAnchor + " frame 1 lp0.x",
                        bindAnchor ? -110 : -60, lp0.x);
                h2.commitOne(l0); // Commit 1 (-60) lands at 150 - 60 = 90.
                l0.getViewTreeObserver().dispatchOnPreDraw();
                assertEquals("P1-3 Repro 2 bindAnchor=" + bindAnchor + " Commit 1 clamps to -110", -110, lp0.x);
                while (h2.queued.containsKey(l0) && !h2.queued.get(l0).isEmpty()) {
                    h2.commitOne(l0);
                    l0.getViewTreeObserver().dispatchOnPreDraw();
                }
                int[] pos = new int[2];
                l0.getLocationOnScreen(pos);
                assertEquals("P1-3 Repro 2 final lp0.x", -110, lp0.x);
                assertEquals("P1-3 Repro 2 final screen right", 360, pos[0] + lp0.width);
            } finally {
                h2.close();
            }
        }

        // Repro 3: Exact cancellation (host +160 -> 260 on same frame -60 commits -> screenX stays 200).
        AsyncWmHarness h3 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h3.failProbeAdd = true;
        try {
            FrameLayout l0 = h3.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h3.popupLists.remeasure(h3.panelAnchor);
            assertEquals("initial clamp", -60, lp0.x);
            h3.commitOne(l0);
            h3.hostOrigin[0] = 260; // screenX = 260 + (-60) = 200 == pre-commit screenX!
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-3 Repro 3 exact cancellation must clamp to -220", -220, lp0.x);
            h3.commitAsync();
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P1-3 Repro 3 screen right fits 360", 360, pos[0] + lp0.width);
        } finally {
            h3.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_1_dismissingActiveL1WhileL0ExitingCleansUpProbeAndOrigin() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            // Start Material exit on L0 (FLAG_NOT_TOUCHABLE -> lists empties, L0 remains in tracks).
            lp0.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            h.popupLists.onGlobalLayout();
            assertTrue("probe cleared during L0 exit", h.activeProbes.isEmpty());
            // Open L1 while L0 is still exiting in tracks.
            FrameLayout l1 = h.addMenu(100, 40, 160, 320, true);
            assertNotNull("L1 creates fresh probe", h.popupLists.originProbe);
            assertEquals("1 active probe", 1, h.activeProbes.size());
            // Dismiss active L1 BEFORE exiting L0 detaches!
            h.popupLists.removeView(l1);
            h.added.remove(l1);
            assertNull("P2-1 dismissing L1 while L0 exiting must clear originProbe", h.popupLists.originProbe);
            assertTrue("P2-1 dismissing L1 while L0 exiting must not leak probe", h.activeProbes.isEmpty());
            // Reopening L2 after host move to 300 must not reuse stale origin=100!
            h.hostOrigin[0] = 300;
            h.delayProbeLayout = true;
            h.failProbeAdd = true;
            FrameLayout l2 = h.addMenu(50, 40, 160, 320, true);
            WindowManager.LayoutParams lp2 = (WindowManager.LayoutParams) l2.getLayoutParams();
            assertEquals("P2-1 reopen after L1 dismiss must calibrate fresh origin=300", -260, lp2.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_2_detachedProbeBeforeFirstPollAndUnderFixesCapOrPendingRecreates() {
        // Part A: Externally detached before first observed attach/poll.
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h1.delayProbeLayout = true;
        try {
            FrameLayout l0 = h1.addMenu(100, 40, 160, 320, false);
            View firstProbe = h1.popupLists.originProbe;
            assertNotNull("probe added eagerly", firstProbe);
            // Externally remove probe BEFORE layoutMenu / any probeReady() poll!
            h1.realWm.removeViewImmediate(firstProbe);
            h1.activeProbes.remove(firstProbe);
            h1.delayProbeLayout = false;
            h1.layoutMenu(l0, 160, 120);
            h1.popupLists.onGlobalLayout();
            assertNotNull("P2-2A recreated probe non-null", h1.popupLists.originProbe);
            assertNotSame("P2-2A probe detached before first poll must recreate", firstProbe, h1.popupLists.originProbe);
        } finally {
            h1.close();
        }

        // Part B: Externally detached while fixes == 8 (and while pendingCount > 0), preDraw ONLY!
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h2.addMenu(0, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            h2.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h2.committed.get(l0)[0] = 10;
            h2.updateCalls = 0;
            for (int f = 0; f < 10; f++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                h2.popupLists.onGlobalLayout();
            }
            assertEquals("saturated fixes==8", 8, h2.updateCalls);
            View p1 = h2.popupLists.originProbe;
            h2.realWm.removeViewImmediate(p1);
            h2.activeProbes.remove(p1);
            h2.hostOrigin[0] = 260;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertNotSame("P2-2B detached probe under fixes==8 must recreate on preDraw", p1, h2.popupLists.originProbe);
            assertEquals("P2-2B recreated probe tracks hostOrigin=260", -20, lp0.x);

            // Now with pendingCount > 0 (uncommitted -20 in flight), detach probe again & move host!
            View p2 = h2.popupLists.originProbe;
            h2.realWm.removeViewImmediate(p2);
            h2.activeProbes.remove(p2);
            h2.hostOrigin[0] = 280;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertNotSame("P2-2B detached probe under pendingCount>0 must recreate on preDraw",
                    p2, h2.popupLists.originProbe);
            assertEquals("P2-2B recreated probe tracks hostOrigin=280", -40, lp0.x);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_3_nullAppAndNullTokenStillProtectsInFlightUpdatesFromDiverging() {
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        int[] hostOrigin = {100, 50}, committed = {100, 40}, queued = {100, 40}, updates = {0};
        boolean[] hasQueued = {false};
        WindowManager fakeWm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void removeView(View v) { realWm.removeView(v); }
            @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
            @Override public void addView(View v, ViewGroup.LayoutParams p) {
                realWm.addView(v, p);
                if (p instanceof WindowManager.LayoutParams) ((WindowManager.LayoutParams) p).token = null;
            }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {
                WindowManager.LayoutParams w = (WindowManager.LayoutParams) p;
                updates[0]++;
                queued[0] = w.x;
                queued[1] = w.y;
                hasQueued[0] = true;
            }
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? fakeWm : super.getSystemService(n);
            }
        };
        PopupLists popupLists = new PopupLists(wmCtx) {
            @Override boolean forceOriginProbe() { return true; }
        };
        FrameLayout decor = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] o) {
                o[0] = hostOrigin[0] + committed[0];
                o[1] = hostOrigin[1] + committed[1];
            }
            @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
            @Override public IBinder getApplicationWindowToken() { return null; }
        };
        ListView lv = new ListView(ctx) {
            @Override public IBinder getApplicationWindowToken() { return null; }
        };
        lv.setAdapter(new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int p) { return "Wide"; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int w, int h) { setMeasuredDimension(320, 48); }
                };
            }
        });
        decor.addView(lv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                160, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp.x = 100;
        lp.y = 40;
        lp.token = null;
        try {
            popupLists.addView(decor, lp);
            decor.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.onGlobalLayout();
            assertNull("no probe when token==null", popupLists.originProbe);
            assertEquals("initial clamp lp.x=-60", -60, lp.x);
            int callsAfterFirst = updates[0];
            // Same-frame and subsequent preDraws BEFORE async commit must NOT corrupt origin or diverge!
            for (int f = 0; f < 6; f++) {
                decor.getViewTreeObserver().dispatchOnPreDraw();
                popupLists.onGlobalLayout();
            }
            assertEquals("P2-3 null app + null token must not diverge before async commit", -60, lp.x);
            assertEquals("P2-3 zero extra updates while async commit pending", callsAfterFirst, updates[0]);
            // Commit -60 -> settles cleanly!
            assertTrue(hasQueued[0]);
            committed[0] = queued[0];
            committed[1] = queued[1];
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("final lp.x=-60", -60, lp.x);
        } finally {
            popupLists.removeView(decor);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void p3_1_followHostVerticalClampedParentShiftCausesZeroIdleReconcileChurn() {
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        int[] frameReads = {0}, l0Screen = {40, 10}, l1Pos = {200, 0}, rowY = {10};
        FrameLayout hostRoot = new FrameLayout(ctx) {
            @Override public void getWindowVisibleDisplayFrame(Rect r) {
                frameReads[0]++;
                r.set(0, 0, 1280, 800);
            }
            @Override public void getLocationOnScreen(int[] o) { o[0] = 0; o[1] = 0; }
        };
        View anchor = new View(ctx);
        hostRoot.addView(anchor, new FrameLayout.LayoutParams(48, 48));
        realWm.addView(hostRoot, new WindowManager.LayoutParams(
                1280, 800, WindowManager.LayoutParams.TYPE_APPLICATION, 0, PixelFormat.TRANSLUCENT));
        View[] refs = new View[2];
        WindowManager wm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void removeView(View v) { realWm.removeView(v); }
            @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
            @Override public void addView(View v, ViewGroup.LayoutParams p) { realWm.addView(v, p); }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {
                WindowManager.LayoutParams w = (WindowManager.LayoutParams) p;
                if (v == refs[1]) {
                    l1Pos[0] = w.x;
                    l1Pos[1] = w.y;
                }
                // L0 stays WMS-clamped vertically at y=10 (10px below target lp0.y=0)!
            }
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? wm : super.getSystemService(n);
            }
        };
        PopupLists popupLists = new PopupLists(wmCtx, anchor);
        FrameLayout l0 = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] o) { o[0] = l0Screen[0]; o[1] = l0Screen[1]; }
        };
        ListView lv0 = new ListView(ctx) {
            @Override public void getLocationOnScreen(int[] o) { o[0] = l0Screen[0]; o[1] = l0Screen[1]; }
        };
        lv0.setAdapter(new BaseAdapter() {
            @Override public int getCount() { return 2; }
            @Override public Object getItem(int p) { return "Row " + p; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int w, int h) { setMeasuredDimension(160, 48); }
                    @Override public void getLocationOnScreen(int[] o) { o[0] = l0Screen[0]; o[1] = rowY[0] + p * 48; }
                };
            }
        });
        l0.addView(lv0, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        FrameLayout l1 = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] o) { o[0] = l1Pos[0]; o[1] = l1Pos[1]; }
        };
        ListView lv1 = new ListView(ctx);
        lv1.setAdapter(new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int p) { return "Child"; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int w, int h) { setMeasuredDimension(160, 48); }
                };
            }
        });
        l1.addView(lv1, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        refs[0] = l0;
        refs[1] = l1;
        WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                160, 144, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp0.x = 40;
        lp0.y = 0;
        WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                160, 96, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp1.x = 200;
        lp1.y = 0;
        try {
            popupLists.addView(l0, lp0);
            popupLists.addView(l1, lp1);
            l0.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(144, View.MeasureSpec.EXACTLY));
            l0.layout(0, 0, 160, 144);
            l1.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(96, View.MeasureSpec.EXACTLY));
            l1.layout(0, 0, 160, 96);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.remeasure(anchor);
            // Saturate fixes == 8 while WMS keeps L0 clamped +10px at y=10 (lp0.y=0, lp1.y=0).
            for (int f = 0; f < 10; f++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                popupLists.onGlobalLayout();
            }
            assertEquals("L1 aligned with parentShift=-10 at y=0", 0, lp1.y);
            // Reset frame read counter and dispatch 10 idle preDraws -> MUST be 0 reconciles!
            frameReads[0] = 0;
            for (int f = 0; f < 10; f++) l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-1 idle preDraws on clamped 2-level cascade must not churn reconcile", 0, frameReads[0]);
            // Scrolling Row 0 by +48px must still be detected immediately on preDraw!
            rowY[0] = 58;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertTrue("scrolling L0 still triggers childDrift reconcile", frameReads[0] > 0);
            assertEquals("L1 follows scrolled Row 0 with parentShift=-10", 48, lp1.y);
        } finally {
            popupLists.removeView(l1);
            popupLists.removeView(l0);
            realWm.removeView(hostRoot);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }
}
