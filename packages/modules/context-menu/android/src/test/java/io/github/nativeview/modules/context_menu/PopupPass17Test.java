package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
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
import io.github.nativeview.modules.context_menu.PopupOriginTest.AsyncWmHarness;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** Pass 17 adversarial regressions covering P1-1, P2-1, P3-1, and P3-2. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass17Test {
    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_1_fallbackWmsAdjustedHorizontalAndVerticalCommitsNeverOscillateOrCorruptOrigin() {
        // Repro 1a: WMS commits adjusted -50 instead of clamped -60 (both anchored and anchorless).
        for (boolean bindAnchor : new boolean[]{true, false}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h.failProbeAdd = true;
            try {
                FrameLayout l0 = h.addMenu(100, 40, 160, 320, true);
                WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
                if (bindAnchor) h.popupLists.remeasure(h.panelAnchor);
                else h.popupLists.onGlobalLayout();
                assertEquals("initial clamp", -60, lp0.x);
                h.updateCalls = 0;
                // WMS commits adjusted -50 (screenX = 50) while host stays stationary at 100.
                h.queued.clear();
                h.committed.get(l0)[0] = -50;
                for (int f = 0; f < 12; f++) {
                    l0.getViewTreeObserver().dispatchOnPreDraw();
                    h.popupLists.onGlobalLayout();
                    h.queued.clear(); // WMS keeps rejecting retries at screenX = 50.
                }
                assertEquals("P1-1a bindAnchor=" + bindAnchor + " lp0.x must stay -60 (no +90 flip)", -60, lp0.x);
                assertTrue("P1-1a bindAnchor=" + bindAnchor + " must stop at fixes cap <= 8, got " + h.updateCalls,
                        h.updateCalls <= 8);
            } finally {
                h.close();
            }
        }

        // Repro 1b: 1px vertical WMS clamp on lp0.y (40 -> 41) in fallback mode (anchored & anchorless).
        for (boolean bindAnchor : new boolean[]{true, false}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h.failProbeAdd = true;
            try {
                FrameLayout l0 = h.addMenu(100, 40, 160, 320, true);
                WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
                if (bindAnchor) h.popupLists.remeasure(h.panelAnchor);
                else h.popupLists.onGlobalLayout();
                assertEquals("initial clamp", -60, lp0.x);
                h.updateCalls = 0;
                h.queued.clear();
                h.committed.get(l0)[0] = -60;
                h.committed.get(l0)[1] = 41; // 1px vertical WMS clamp!
                for (int f = 0; f < 12; f++) {
                    l0.getViewTreeObserver().dispatchOnPreDraw();
                    h.popupLists.onGlobalLayout();
                    h.queued.clear();
                }
                assertEquals("P1-1b bindAnchor=" + bindAnchor + " lp0.x stays -60", -60, lp0.x);
                assertEquals("P1-1b bindAnchor=" + bindAnchor + " lp0.y stays 40", 40, lp0.y);
                assertTrue("P1-1b bindAnchor=" + bindAnchor + " must stop at fixes cap <= 8, got " + h.updateCalls,
                        h.updateCalls <= 8);
            } finally {
                h.close();
            }
        }

        // Repro 1c: token == null fallback with WMS-adjusted commit (-60 -> -50) never oscillates.
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        int[] hostOrigin = {100, 50}, committed = {100, 40}, updates = {0};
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
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) { updates[0]++; }
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? fakeWm : super.getSystemService(n);
            }
        };
        PopupLists pl = new PopupLists(wmCtx) {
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
            pl.addView(decor, lp);
            decor.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            pl.onGlobalLayout();
            assertEquals("token==null initial clamp", -60, lp.x);
            updates[0] = 0;
            committed[0] = -50; // WMS adjusts -60 -> -50 while host stays at 100.
            for (int f = 0; f < 12; f++) {
                decor.getViewTreeObserver().dispatchOnPreDraw();
                pl.onGlobalLayout();
            }
            assertEquals("P1-1c token==null lp.x stays -60", -60, lp.x);
            assertTrue("P1-1c token==null caps at <= 8 retries, got " + updates[0], updates[0] <= 8);
        } finally {
            pl.removeView(decor);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_1_fallbackCoalescedRoundTripDriftRecoversWithoutCorruptingOrigin() {
        for (boolean bindAnchor : new boolean[]{true, false}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h.failProbeAdd = true;
            try {
                FrameLayout l0 = h.addMenu(100, 40, 120, 120, true);
                WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
                if (bindAnchor) h.popupLists.remeasure(h.panelAnchor);
                else h.popupLists.onGlobalLayout();
                h.commitAsync();
                l0.getViewTreeObserver().dispatchOnPreDraw();
                // Queue coalesced A -> B -> A (100 -> -60 -> 100).
                lp0.x = -60;
                h.popupLists.updateViewLayout(l0, lp0);
                lp0.x = 100;
                h.popupLists.updateViewLayout(l0, lp0);
                h.queued.clear(); // Coalesced to 100; -60 never commits.
                l0.getViewTreeObserver().dispatchOnPreDraw();
                // External drift to 60 (screenX = 160) while host stays at 100.
                int before = h.updateCalls;
                h.committed.get(l0)[0] = 60;
                l0.getViewTreeObserver().dispatchOnPreDraw();
                assertTrue("P1-1 Repro 2 bindAnchor=" + bindAnchor + " must recover drift", h.updateCalls > before);
                assertEquals("P1-1 Repro 2 bindAnchor=" + bindAnchor + " keeps lp0.x=100", 100, lp0.x);
                h.commitAsync();
                l0.getViewTreeObserver().dispatchOnPreDraw();
                int[] pos = new int[2];
                l0.getLocationOnScreen(pos);
                assertEquals("P1-1 Repro 2 recovered screenX=200", 200, pos[0]);
                // Verify origin stayed 100 (NOT corrupted to 60): clamp probe 200 -> 140 (60 would clamp to 180).
                lp0.x = 200;
                h.popupLists.updateViewLayout(l0, lp0);
                assertEquals("P1-1 Repro 2 bindAnchor=" + bindAnchor + " origin stays 100", 140, lp0.x);
            } finally {
                h.close();
            }
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_1_fallbackPanelLagsDoesNotDoubleShiftOrFalsePopC1AsC2() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.failProbeAdd = true;
        h.panelLags = true;
        try {
            FrameLayout l0 = h.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("c1 initial clamp", -60, lp0.x);
            // Frame 1: host moves +50 (100 -> 150) while panelRoot lags 1 frame behind at 100!
            h.hostOrigin[0] = 150;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Frame 1 must not corrupt lp0.x while panelRoot lags", -60, lp0.x);
            // Frame 2: panelRoot catches up (100 -> 150) AND Commit 1 (-60) lands at screenX=90.
            h.panelOrigin[0] = 150;
            h.commitOne(l0);
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Frame 2 must clamp cleanly to -110 (no double-shift to -160)", -110, lp0.x);
            // Drain remaining commits -> settles cleanly at [40, 360] with origin=150!
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P2-1 final lp0.x", -110, lp0.x);
            assertEquals("P2-1 final screen right", 360, pos[0] + lp0.width);
            // Verify origin is exact 150 (NOT 200).
            lp0.x = 100;
            h.popupLists.updateViewLayout(l0, lp0);
            assertEquals("P2-1 exact origin=150 clamps 100 -> -110", -110, lp0.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_1_newRootAfterNotTouchableWithoutInterveningLayoutResetsSessionOriginAndProbeFailed() {
        // Case A: Prior session failed probe creation, becomes FLAG_NOT_TOUCHABLE WITHOUT onGlobalLayout;
        // new root must clear probe.failed and spawn a fresh originProbe.
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h1.failProbeAdd = true;
        try {
            FrameLayout l0 = h1.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h1.popupLists.remeasure(h1.panelAnchor);
            assertEquals("initial clamp at origin=100", -60, lp0.x);
            // Mark L0 exiting WITHOUT calling onGlobalLayout()/reconcile()!
            lp0.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            h1.failProbeAdd = false;
            h1.hostOrigin[0] = 300;
            FrameLayout l1 = h1.addMenu(50, 40, 160, 320, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            assertNotNull("P3-1 new root must clear prior probe.failed and attach fresh probe",
                    h1.popupLists.originProbe);
            assertEquals("P3-1 new root tracks origin=300 -> lp1.x=-260", -260, lp1.x);
        } finally {
            h1.close();
        }

        // Case B: Even if probe remains unavailable on L1, stale origin=100 must NOT leak into Frame 0!
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h2.failProbeAdd = true;
        try {
            FrameLayout l0 = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            lp0.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            // NO onGlobalLayout() in between!
            h2.hostOrigin[0] = 300;
            FrameLayout l1 = h2.addMenu(50, 40, 160, 320, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            assertEquals("P3-1 new root Frame 0 must calibrate fresh origin=300 -> lp1.x=-260", -260, lp1.x);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_2_syncFallbackHostIgnoresGravityChangesAndAsyncSelfMovesButTracksSubsequentHostMove() {
        // Custom async panel harness modeling async PopupWindow.update(x, y) & gravity changes on panelRoot.
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        IBinder subToken = new Binder();
        int[] hostOrigin = {100, 50}, panelCommitted = {0, 0}, menuCommitted = {100, 40};
        FrameLayout panelRoot = new FrameLayout(ctx) {
            @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
            @Override public void getLocationOnScreen(int[] o) {
                o[0] = hostOrigin[0] + panelCommitted[0];
                o[1] = hostOrigin[1] + panelCommitted[1];
            }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        View panelAnchor = new View(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        panelRoot.addView(panelAnchor, new FrameLayout.LayoutParams(48, 48));
        WindowManager.LayoutParams plp = new WindowManager.LayoutParams(
                120, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        plp.gravity = Gravity.TOP | Gravity.LEFT;
        realWm.addView(panelRoot, plp);
        panelRoot.measure(View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY));
        panelRoot.layout(0, 0, 120, 100);
        WindowManager wm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void removeView(View v) { realWm.removeView(v); }
            @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
            @Override public void addView(View v, ViewGroup.LayoutParams p) {
                if (!(v instanceof FrameLayout)) throw new WindowManager.BadTokenException("fallback mode");
                realWm.addView(v, p);
            }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {} // Async: uncommitted.
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? wm : super.getSystemService(n);
            }
        };
        PopupLists popupLists = new PopupLists(wmCtx, panelAnchor);
        FrameLayout decor = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] o) {
                o[0] = hostOrigin[0] + menuCommitted[0];
                o[1] = hostOrigin[1] + menuCommitted[1];
            }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        ListView lv = new ListView(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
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
        lp.token = subToken;
        lp.x = 100;
        lp.y = 40;
        try {
            popupLists.addView(decor, lp);
            decor.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.remeasure(panelAnchor);
            assertEquals("initial clamp lp.x=-60 (pending=[-60])", -60, lp.x);

            // Part A: Gravity-only change on panelRoot (both sync AND async 2-frame) must NOT shift origin.
            plp.gravity = Gravity.TOP | Gravity.RIGHT;
            panelCommitted[0] = 120; // Sync gravity commit: screen moves 100 -> 220!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-2A sync gravity-only change must not shift origin", -60, lp.x);
            plp.gravity = Gravity.BOTTOM | Gravity.RIGHT;
            decor.getViewTreeObserver().dispatchOnPreDraw(); // Async Frame 1: gravity mutated, screen unchanged.
            panelCommitted[1] = 200; // Async Frame 2: WMS commits vertical gravity shift.
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-2A async gravity-only change must not shift origin", -60, lp.x);
            assertEquals("P3-2A async gravity-only change must not shift originY", 40, lp.y);

            // Part B: Async 2-frame PopupWindow.update(60, 0) self-move while pending=[-60].
            // Frame 1: plp.x mutates on main thread BEFORE async WMS moves panelRoot on screen.
            plp.x = 60;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-2B Frame 1 async self-move pending keeps lp.x=-60", -60, lp.x);
            // Frame 2: WMS commits panel self-move under BOTTOM|RIGHT (plp.x: 0 -> 60 moves left 120 -> 60).
            panelCommitted[0] = 60;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-2B Frame 2 async self-move commit must NOT shift origin", -60, lp.x);

            // Part C: Subsequent genuine host move (100 -> 180, panel screen 280 -> 360) MUST track!
            hostOrigin[0] = 180;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-2C genuine host move after self-move clamps to -140", -140, lp.x);
        } finally {
            popupLists.removeView(decor);
            realWm.removeView(panelRoot);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }
}
