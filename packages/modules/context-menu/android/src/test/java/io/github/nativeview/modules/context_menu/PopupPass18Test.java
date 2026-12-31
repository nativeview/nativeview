package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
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

/** Pass 18 adversarial regressions covering P1-1, P2-1, P2-2, P3-1, and P3-2. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass18Test {
    private static final class AsyncPanelFixture {
        final WindowManager realWm;
        final FrameLayout panelRoot, decor;
        final View panelAnchor;
        final WindowManager.LayoutParams plp, lp;
        final PopupLists popupLists;
        final int[] hostOrigin = {100, 50}, panelCommitted = {0, 0}, menuCommitted = {100, 40};

        AsyncPanelFixture(int initialGravity) {
            FrameLayout activityRoot = ControlAppearance.attachedRoot();
            Context ctx = activityRoot.getContext();
            realWm = ctx.getSystemService(WindowManager.class);
            IBinder subToken = new Binder();
            panelRoot = new FrameLayout(ctx) {
                @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
                @Override public void getLocationOnScreen(int[] o) {
                    o[0] = hostOrigin[0] + panelCommitted[0];
                    o[1] = hostOrigin[1] + panelCommitted[1];
                }
                @Override public IBinder getApplicationWindowToken() { return subToken; }
            };
            panelAnchor = new View(ctx) {
                @Override public IBinder getApplicationWindowToken() { return subToken; }
            };
            panelRoot.addView(panelAnchor, new FrameLayout.LayoutParams(48, 48));
            plp = new WindowManager.LayoutParams(
                    120, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            plp.gravity = initialGravity;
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
                    if (!(v instanceof FrameLayout)) throw new WindowManager.BadTokenException("fallback");
                    realWm.addView(v, p);
                }
                @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {}
            };
            Context wmCtx = new ContextWrapper(ctx) {
                @Override public Object getSystemService(String n) {
                    return WINDOW_SERVICE.equals(n) ? wm : super.getSystemService(n);
                }
            };
            popupLists = new PopupLists(wmCtx, panelAnchor);
            decor = new FrameLayout(ctx) {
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
            lp = new WindowManager.LayoutParams(
                    160, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp.token = subToken;
            lp.x = 100;
            lp.y = 40;
            popupLists.addView(decor, lp);
            decor.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.remeasure(panelAnchor);
            assertEquals("initial clamp lp.x=-60", -60, lp.x);
        }

        void close() {
            popupLists.removeView(decor);
            realWm.removeView(panelRoot);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_1_panelResizeEquivalentGravityAndWmsClampedLpDoNotSwallowLaterHostMove() {
        // Case 1: TOP|LEFT panel resize (sz != fbSize, !locChanged) must NOT swallow later host move +160.
        AsyncPanelFixture f1 = new AsyncPanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            f1.panelRoot.layout(0, 0, 180, 100);
            f1.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("resize keeps lp.x=-60", -60, f1.lp.x);
            f1.hostOrigin[0] = 260;
            f1.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1 Case 1 host move +160 after resize must clamp to -220", -220, f1.lp.x);
        } finally {
            f1.close();
        }

        // Case 2: Equivalent LTR gravity rewrite START|TOP -> LEFT|TOP (!locChanged) must NOT swallow host move.
        AsyncPanelFixture f2 = new AsyncPanelFixture(Gravity.START | Gravity.TOP);
        try {
            f2.plp.gravity = Gravity.LEFT | Gravity.TOP;
            f2.decor.getViewTreeObserver().dispatchOnPreDraw();
            f2.hostOrigin[0] = 260;
            f2.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1 Case 2 host move +160 after equivalent gravity rewrite must clamp to -220",
                    -220, f2.lp.x);
        } finally {
            f2.close();
        }

        // Case 3: WMS-clamped lp mutation (!locChanged) must NOT swallow later genuine host move +160.
        AsyncPanelFixture f3 = new AsyncPanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            f3.plp.x = 500; // WMS clamps -> panelCommitted stays 0 (!locChanged).
            f3.decor.getViewTreeObserver().dispatchOnPreDraw();
            f3.hostOrigin[0] = 260;
            f3.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1 Case 3 host move +160 after WMS-clamped lp must clamp to -220", -220, f3.lp.x);
        } finally {
            f3.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_1_pipelinedTwoQueuedSimultaneousHostMoveAndSyncPanelUpdatesPreserveExactOrigin() {
        // Case 1: Pipelined per-frame panel animation (0 -> 60 -> 120).
        AsyncPanelFixture f1 = new AsyncPanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            f1.plp.x = 60;
            f1.decor.getViewTreeObserver().dispatchOnPreDraw();
            f1.panelCommitted[0] = 60;
            f1.plp.x = 120;
            f1.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Case 1 Frame 2 keeps lp.x=-60", -60, f1.lp.x);
            f1.panelCommitted[0] = 120;
            f1.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Case 1 Frame 3 Commit 2 must NOT corrupt origin", -60, f1.lp.x);
        } finally {
            f1.close();
        }

        // Case 2: Two queued async updates (60, 120) before Commit 1 lands.
        AsyncPanelFixture f2 = new AsyncPanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            f2.plp.x = 60;
            f2.decor.getViewTreeObserver().dispatchOnPreDraw();
            f2.plp.x = 120;
            f2.decor.getViewTreeObserver().dispatchOnPreDraw();
            f2.panelCommitted[0] = 60;
            f2.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Case 2 Commit 1 keeps lp.x=-60", -60, f2.lp.x);
            f2.panelCommitted[0] = 120;
            f2.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Case 2 Commit 2 must NOT corrupt origin", -60, f2.lp.x);
        } finally {
            f2.close();
        }

        // Case 3: Simultaneous Frame-1 host move +100 AND uncommitted self-move plp.x: 0 -> 60.
        AsyncPanelFixture f3 = new AsyncPanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            f3.hostOrigin[0] = 200; // loc: 100 -> 200 (+100).
            f3.plp.x = 60; // Uncommitted self-move!
            f3.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Case 3 Frame 1 must apply host move +100 -> lp.x=-160", -160, f3.lp.x);
            f3.panelCommitted[0] = 60; // Frame 2: self-move commits (loc: 200 -> 260, dx=+60).
            f3.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Case 3 Frame 2 self-move commit must preserve origin=200 -> lp.x=-160", -160, f3.lp.x);
        } finally {
            f3.close();
        }

        // Case 4: Synchronous update (plp.x and loc both move +60 on same frame), then genuine host move +80.
        AsyncPanelFixture f4 = new AsyncPanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            f4.plp.x = 60;
            f4.panelCommitted[0] = 60;
            f4.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Case 4 sync self-move keeps origin=100", -60, f4.lp.x);
            f4.hostOrigin[0] = 180;
            f4.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 Case 4 subsequent host move +80 clamps to -140", -140, f4.lp.x);
        } finally {
            f4.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_2_anchorlessFallbackHostMoveAfterCoalescedRoundTripRecoversOnScreen() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.failProbeAdd = true;
        try {
            FrameLayout l0 = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.onGlobalLayout(); // anchor stays null!
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Queue coalesced A -> B -> A (100 -> -60 -> 100).
            lp0.x = -60;
            h.popupLists.updateViewLayout(l0, lp0);
            lp0.x = 100;
            h.popupLists.updateViewLayout(l0, lp0);
            h.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Genuine host move 100 -> 200 (L0 moves 200 -> 300, 60px off-screen [300, 420]).
            h.hostOrigin[0] = 200;
            for (int f = 0; f < 4; f++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                h.commitAsync();
            }
            assertEquals("P2-2 host move after coalesced A->B->A must clamp lp0.x=40", 40, lp0.x);
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P2-2 L0 right edge back inside display [0, 360]", 360, pos[0] + lp0.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_1_rootPromotionClearsStaleRootSxSoMatchingScreenXStillRecalibrates() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.failProbeAdd = true;
        try {
            FrameLayout l0 = h.addMenu(0, 40, 120, 120, true);
            FrameLayout l1 = h.addMenu(120, 40, 120, 120, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            h.popupLists.onGlobalLayout(); // anchor == null; L0 screenX = 100 -> rootSX = 100.
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Move hostOrigin so promoted L1's screen (X, Y) EXACTLY matches L0's stale (rootSX, rootSY)!
            int[] p0 = new int[2], p1 = new int[2];
            l0.getLocationOnScreen(p0);
            l1.getLocationOnScreen(p1);
            int expectedOriginX = h.hostOrigin[0] + (p0[0] - p1[0]);
            h.hostOrigin[0] = expectedOriginX;
            h.hostOrigin[1] += p0[1] - p1[1];
            h.realWm.removeView(l0);
            h.added.remove(l0);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            // Clamp probe: with exact origin=expectedOriginX (-20), 300 -> clamps to 360 - (-20) - 120 = 260 (stale 100 -> 140!).
            lp1.x = 300;
            h.popupLists.updateViewLayout(l1, lp1);
            assertEquals("P3-1 promoted L1 must recalibrate origin=" + expectedOriginX + " despite matching old L0 rootSX/rootSY",
                    360 - expectedOriginX - 120, lp1.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_2_fallbackToUnreadyProbeToFallbackClearsStaleFbLoc() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.failProbeAdd = true;
        h.panelLags = true;
        try {
            FrameLayout l0 = h.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor); // Enters fallback: fbHost=panelRoot, fbLoc=100.
            assertEquals("initial fallback clamp", -60, lp0.x);
            // Trigger new probeKey (FLAG_LAYOUT_IN_SCREEN) with probe creation succeeding but unready!
            h.failProbeAdd = false;
            h.delayProbeLayout = true;
            lp0.flags |= WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN;
            h.popupLists.onGlobalLayout();
            View unreadyProbe = h.popupLists.originProbe;
            assertNotNull("unready probe created", unreadyProbe);
            // While probe is unready, panelRoot moves independently (100 -> 220), then probe detaches & fails!
            h.panelOrigin[0] = 220;
            h.realWm.removeViewImmediate(unreadyProbe);
            h.activeProbes.remove(unreadyProbe);
            h.failProbeAdd = true;
            h.popupLists.onGlobalLayout();
            assertNull("returned to fallback after unready probe failed", h.popupLists.originProbe);
            assertEquals("P3-2 re-entering fallback must NOT diff stale pre-probe fbLoc (100 -> 220)",
                    -60, lp0.x);
        } finally {
            h.close();
        }
    }
}
