package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNotSame;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.junit.Assert.fail;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.Binder;
import android.os.Build;
import android.os.IBinder;
import android.os.Looper;
import android.view.Display;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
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

/** Pass 15 adversarial regressions covering P1-1..P1-2, P2-1..P2-4, and P3-1..P3-4. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass15Test {
    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_1_followHostClearsPendingOnAtTargetSoDriftRecoveryWorks() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initial clamp", -60, lp0.x);
            // Commit async WMS to target (screenX = 40 == 100 + (-60)) and settle via followHost ONLY.
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Now drift L0 on screen by +40px without moving originProbe -> must recover!
            int callsBefore = h.updateCalls;
            h.committed.get(l0)[0] = -20; // screenX = 80 != 40.
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertTrue("P1-1 L0 drift after followHost settlement must trigger recovery",
                    h.updateCalls > callsBefore);
            h.commitAsync();
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("L0 recovered to screenX=40", 40, pos[0]);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28, 35}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_2_fixesCircuitBreakerNeverSpinsInfinitelyWhenWmsClampsWindow() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h.addMenu(0, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Simulate WMS clamping L0 10px away from target indefinitely.
            h.committed.get(l0)[0] = 10;
            h.updateCalls = 0;
            for (int f = 0; f < 15; f++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                h.popupLists.onGlobalLayout();
            }
            assertEquals("P1-2 circuit breaker must stop permanently at 8 retries", 8, h.updateCalls);
            // A real future host move must reset fixes and still recover.
            h.hostOrigin[0] = 260;
            h.popupLists.onGlobalLayout();
            assertEquals("real host move resets fixes and clamps lp0.x", -20, lp0.x);
            assertTrue("real host move emits update", h.updateCalls > 8);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_1_badTokenFallbackTracksHostMovesAfterClampWithoutSpammingAddView() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.failProbeAdd = true;
        try {
            FrameLayout l0 = h.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initial clamp in BadToken fallback", -60, lp0.x);
            assertEquals("P2-1 doomed addView must only be attempted once per rejected key", 1, h.probeAddAttempts);
            h.commitAsync();
            h.hostOrigin[0] = 200;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h.popupLists.onGlobalLayout();
            assertEquals("P2-1 fallback must recalibrate origin=200 after clamp -> lp0.x=-160", -160, lp0.x);
            assertEquals("P2-1 must not spam doomed addView on subsequent frames", 1, h.probeAddAttempts);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 28, 35}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_2_nullAnchorActivityPopupNeverSpawnsThrowawayOriginProbe() {
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        IBinder appToken = activityRoot.getWindowToken();
        int[] probeAdds = {0};
        WindowManager spyWm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void removeView(View v) { realWm.removeView(v); }
            @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) { realWm.updateViewLayout(v, p); }
            @Override public void addView(View v, ViewGroup.LayoutParams p) {
                if (!(v instanceof FrameLayout)) probeAdds[0]++;
                realWm.addView(v, p);
            }
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? spyWm : super.getSystemService(n);
            }
        };
        PopupLists popupLists = new PopupLists(wmCtx); // anchor == null!
        FrameLayout decor = new FrameLayout(ctx);
        ListView list = new ListView(ctx);
        decor.addView(list, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                160, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp.token = appToken;
        try {
            popupLists.addView(decor, lp);
            assertNull("P2-2 null-anchor Activity popup must not spawn originProbe", popupLists.originProbe);
            assertEquals("P2-2 zero probe addView calls on Activity", 0, probeAdds[0]);
        } finally {
            popupLists.removeView(decor);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_3_and_p2_4_reopenDuringExitAndFailedAddRollbackCleanUpOriginAndProbe() {
        // P2-3: Reopen during Material exit animation after host move uses fresh Frame-0 origin.
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h1.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h1.popupLists.remeasure(h1.panelAnchor);
            // Start Material exit on L0 (FLAG_NOT_TOUCHABLE -> lists empties, L0 still in tracks).
            lp0.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            h1.popupLists.onGlobalLayout();
            assertNull("probe removed when exit empties lists", h1.popupLists.originProbe);
            // Move host 100 -> 300 and open L1 while probe lags at old origin / before new probe finishes layout!
            h1.hostOrigin[0] = 300;
            h1.delayProbeLayout = true;
            h1.failProbeAdd = true; // Simulate new probe not yet laid out (or unavailable) on Frame 0!
            FrameLayout l1 = h1.addMenu(50, 40, 160, 320, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            assertEquals("P2-3 Frame-0 reopen during exit must use origin=300 -> lp1.x=-260", -260, lp1.x);
        } finally {
            h1.close();
        }

        // P2-4: addView failure rollback while exiting L0 is still in tracks must remove probe & detach listener.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            lp0.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            h2.popupLists.onGlobalLayout();
            assertTrue("probe cleared during L0 exit", h2.activeProbes.isEmpty());
            // Now addView(L1) where ensureProbe succeeds and manager.addView(L1) throws BadTokenException!
            h2.failNextMenuAdd = true;
            FrameLayout l1 = new FrameLayout(h2.ctx) {
                @Override public IBinder getApplicationWindowToken() { return h2.panelAnchor.getApplicationWindowToken(); }
            };
            ListView lv1 = new ListView(h2.ctx) {
                @Override public IBinder getApplicationWindowToken() { return h2.panelAnchor.getApplicationWindowToken(); }
            };
            l1.addView(lv1, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                    160, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp1.token = h2.panelAnchor.getApplicationWindowToken();
            try {
                h2.popupLists.addView(l1, lp1);
                fail("expected simulated BadTokenException");
            } catch (WindowManager.BadTokenException expected) {
                // expected
            }
            assertTrue("P2-4 failed addView rollback must immediately remove probe even with exiting L0 in tracks",
                    h2.activeProbes.isEmpty());
            assertNull("P2-4 originProbe reference cleared", h2.popupLists.originProbe);
            // Attaching l1 later via another WindowManager must NOT add lv1 to popupLists.lists (listener detached!).
            h2.realWm.addView(l1, lp1);
            h2.added.add(l1);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            assertFalse("P2-4 attach listener must be removed on addView rollback", h2.popupLists.lists.contains(lv1));
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_1_submenuApplyLayoutDetectsSynchronousOriginProbeShift() {
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        IBinder subToken = new Binder();
        int[] hostOrigin = {100, 50}, l0Pos = {20, 40}, l1Pos = {140, 40};
        boolean[] shiftOnL1 = {false};
        FrameLayout panelRoot = new FrameLayout(ctx) {
            @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        View panelAnchor = new View(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        panelRoot.addView(panelAnchor, new FrameLayout.LayoutParams(48, 48));
        realWm.addView(panelRoot, new WindowManager.LayoutParams(
                120, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT));
        View[] refs = new View[2];
        WindowManager wm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void removeView(View v) { realWm.removeView(v); }
            @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
            @Override public void addView(View v, ViewGroup.LayoutParams p) {
                realWm.addView(v, p);
                if (!(v instanceof FrameLayout)) v.layout(0, 0, 0, 0);
            }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {
                WindowManager.LayoutParams w = (WindowManager.LayoutParams) p;
                if (v == refs[0]) { l0Pos[0] = w.x; l0Pos[1] = w.y; }
                else if (v == refs[1]) {
                    l1Pos[0] = w.x; l1Pos[1] = w.y;
                    if (shiftOnL1[0]) {
                        shiftOnL1[0] = false;
                        hostOrigin[0] = 180;
                    }
                }
            }
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? wm : super.getSystemService(n);
            }
        };
        PopupLists popupLists = new PopupLists(wmCtx, panelAnchor) {
            @Override View createOriginProbe() {
                return new View(getBaseContext()) {
                    @Override public boolean isAttachedToWindow() { return super.isAttachedToWindow() || isLaidOut(); }
                    @Override public void getLocationOnScreen(int[] out) { out[0] = hostOrigin[0]; out[1] = hostOrigin[1]; }
                };
            }
        };
        FrameLayout l0 = makeSimpleMenu(ctx, subToken, 120, l0Pos, hostOrigin);
        FrameLayout l1 = makeSimpleMenu(ctx, subToken, 120, l1Pos, hostOrigin);
        refs[0] = l0;
        refs[1] = l1;
        WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                120, 80, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp0.x = 20; lp0.y = 40;
        WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                120, 80, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp1.x = 140; lp1.y = 40;
        try {
            popupLists.addView(l0, lp0);
            popupLists.addView(l1, lp1);
            for (FrameLayout f : new FrameLayout[]{l0, l1}) {
                f.measure(View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY),
                        View.MeasureSpec.makeMeasureSpec(80, View.MeasureSpec.EXACTLY));
                f.layout(0, 0, 120, 80);
            }
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.remeasure(panelAnchor);
            assertEquals("settled L0 at origin=100", 20, lp0.x);
            shiftOnL1[0] = true;
            lp1.x = 150;
            popupLists.updateViewLayout(l1, lp1);
            // origin shifted 100 -> 180 during L1's updateViewLayout: 180 + x + 240 <= 360 -> lp0.x = -60 immediately!
            assertEquals("P3-1 L0 must immediately reconcile when L1 applyLayout shifts originProbe", -60, lp0.x);
        } finally {
            popupLists.removeView(l1);
            popupLists.removeView(l0);
            realWm.removeView(panelRoot);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_2_and_p3_3_roundTripKeepsPendingAndExternallyDetachedProbeRecreates() {
        // P3-2: Async round-trip 100 -> -60 -> 100 must NOT emit redundant 3rd updateViewLayout on Commit 1 (-60).
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h1.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h1.popupLists.remeasure(h1.panelAnchor);
            h1.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h1.updateCalls = 0;
            lp0.x = -60;
            h1.popupLists.updateViewLayout(l0, lp0); // Update 1
            lp0.x = 100;
            h1.popupLists.updateViewLayout(l0, lp0); // Update 2 (round-trip back to current screen X!)
            assertEquals("two updates queued", 2, h1.updateCalls);
            h1.commitOne(l0); // Commit 1 (-60) lands at screen 40.
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-2 Commit 1 of A->B->A round-trip must NOT emit redundant 3rd updateViewLayout",
                    2, h1.updateCalls);
            h1.commitOne(l0); // Commit 2 (100) lands at screen 200.
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // After Commit 2 settles, later drift must still recover!
            h1.committed.get(l0)[0] = 60;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("drift after Commit 2 settles still recovers", 3, h1.updateCalls);
        } finally {
            h1.close();
        }

        // P3-3: Externally detached originProbe must be recreated rather than freezing origin.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            h2.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            View originalProbe = h2.popupLists.originProbe;
            assertNotNull("probe created", originalProbe);
            // Externally detach probe via realWm!
            h2.realWm.removeViewImmediate(originalProbe);
            h2.activeProbes.remove(originalProbe);
            assertFalse("probe is now detached", originalProbe.isAttachedToWindow());
            h2.hostOrigin[0] = 200;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h2.popupLists.onGlobalLayout();
            assertNotSame("P3-3 detached originProbe must be recreated", originalProbe, h2.popupLists.originProbe);
            assertEquals("P3-3 recreated probe tracks hostOrigin=200 -> lp0.x=-160", -160, lp0.x);
        } finally {
            h2.close();
        }
    }

    @SuppressWarnings("deprecation")
    @Test @Config(sdk = {28, 35}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_4_probeMirrorsInsetDecorCutoutModeAndFitInsetsWhenLayoutInScreenSet() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h.addMenu(100, 40, 160, 320, true);
            // Force probe on SDK 35 too by testing directly through a probe-forcing PopupLists.
            PopupLists pl = new PopupLists(h.popupLists.getBaseContext(), h.panelAnchor) {
                @Override boolean forceOriginProbe() { return true; }
                @Override View createOriginProbe() {
                    return new View(getBaseContext()) {
                        @Override public boolean isAttachedToWindow() { return super.isAttachedToWindow() || isLaidOut(); }
                        @Override public void getLocationOnScreen(int[] out) { out[0] = 100; out[1] = 50; }
                    };
                }
            };
            FrameLayout decor = new FrameLayout(h.ctx) {
                @Override public IBinder getApplicationWindowToken() { return h.panelAnchor.getApplicationWindowToken(); }
            };
            ListView lv = new ListView(h.ctx);
            decor.addView(lv, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                    160, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL,
                    WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                            | WindowManager.LayoutParams.FLAG_LAYOUT_INSET_DECOR,
                    PixelFormat.TRANSLUCENT);
            lp.token = h.panelAnchor.getApplicationWindowToken();
            lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            if (Build.VERSION.SDK_INT >= 30) {
                lp.setFitInsetsTypes(WindowInsets.Type.statusBars());
                lp.setFitInsetsSides(WindowInsets.Side.TOP);
                lp.setFitInsetsIgnoringVisibility(true);
            }
            try {
                pl.addView(decor, lp);
                WindowManager.LayoutParams slp = h.lastProbeLp;
                assertNotNull("probe added", slp);
                assertTrue("P3-4 FLAG_LAYOUT_IN_SCREEN mirrored",
                        (slp.flags & WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN) != 0);
                assertTrue("P3-4 FLAG_LAYOUT_INSET_DECOR mirrored",
                        (slp.flags & WindowManager.LayoutParams.FLAG_LAYOUT_INSET_DECOR) != 0);
                assertEquals("P3-4 layoutInDisplayCutoutMode mirrored",
                        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES,
                        slp.layoutInDisplayCutoutMode);
                if (Build.VERSION.SDK_INT >= 30) {
                    assertEquals("P3-4 fitInsetsTypes mirrored", WindowInsets.Type.statusBars(), slp.getFitInsetsTypes());
                    assertEquals("P3-4 fitInsetsSides mirrored", WindowInsets.Side.TOP, slp.getFitInsetsSides());
                    assertTrue("P3-4 fitInsetsIgnoringVisibility mirrored", slp.isFitInsetsIgnoringVisibility());
                }
            } finally {
                pl.removeView(decor);
                shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            }
            assertNotNull(l0);
        } finally {
            h.close();
        }
    }

    private static FrameLayout makeSimpleMenu(Context ctx, IBinder token, int rowW, int[] pos, int[] hostOrigin) {
        FrameLayout decor = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] o) { o[0] = hostOrigin[0] + pos[0]; o[1] = hostOrigin[1] + pos[1]; }
            @Override public IBinder getApplicationWindowToken() { return token; }
        };
        ListView lv = new ListView(ctx) {
            @Override public IBinder getApplicationWindowToken() { return token; }
        };
        lv.setAdapter(new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int p) { return "Row"; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int w, int h) { setMeasuredDimension(rowW, 48); }
                };
            }
        });
        decor.addView(lv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        return decor;
    }
}
