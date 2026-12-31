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
import io.github.nativeview.modules.context_menu.PopupOriginTest.AsyncWmHarness;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** Pass 19 adversarial regressions covering P1-1, P2-1, P2-2, P3-1, and P3-2. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass19Test {
    private static final class PanelFixture {
        final WindowManager realWm;
        final FrameLayout panelRoot, decor;
        final View panelAnchor;
        final WindowManager.LayoutParams plp, lp;
        final PopupLists popupLists;
        final int[] hostOrigin = {100, 50}, panelCommitted = {0, 0}, menuCommitted = {100, 40};

        PanelFixture(int initialGravity) {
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
    public void p1_1_gravityNormalizationBoundedGravPendAndQueuedLpPreservation() {
        // Case A: Equivalent NO_GRAVITY -> CENTER (!locChanged) must NOT swallow next host move +160.
        PanelFixture fa = new PanelFixture(Gravity.NO_GRAVITY);
        try {
            fa.plp.gravity = Gravity.CENTER;
            fa.decor.getViewTreeObserver().dispatchOnPreDraw();
            fa.hostOrigin[0] = 260;
            fa.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1A NO_GRAVITY->CENTER must not swallow host move +160", -220, fa.lp.x);
        } finally {
            fa.close();
        }

        // Case B: Non-positional DISPLAY_CLIP_VERTICAL toggle (!locChanged) must NOT swallow host move +160.
        PanelFixture fb = new PanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            fb.plp.gravity = Gravity.TOP | Gravity.LEFT | Gravity.DISPLAY_CLIP_VERTICAL;
            fb.decor.getViewTreeObserver().dispatchOnPreDraw();
            fb.hostOrigin[0] = 260;
            fb.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1B DISPLAY_CLIP_VERTICAL toggle must not swallow host move +160", -220, fb.lp.x);
        } finally {
            fb.close();
        }

        // Case C: Real gravity change TOP|LEFT -> TOP|RIGHT on full-width panel (!locChanged),
        // idle frames pass, then genuine host move +160 MUST NOT be swallowed.
        PanelFixture fc = new PanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            fc.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fc.decor.getViewTreeObserver().dispatchOnPreDraw(); // Frame 1: grav changed, !locChanged.
            fc.decor.getViewTreeObserver().dispatchOnPreDraw(); // Frame 2: idle frame expires fbGravPend!
            fc.hostOrigin[0] = 260;
            fc.decor.getViewTreeObserver().dispatchOnPreDraw(); // Frame 3: genuine host move +160.
            assertEquals("P1-1C host move +160 after idle frame post-gravity-change must clamp to -220",
                    -220, fc.lp.x);
        } finally {
            fc.close();
        }

        // Case D: Frame 1 grav change + Frame 2 plp.x=60 mutation + Frame 3 grav commit + Frame 4 plp.x commit.
        PanelFixture fd = new PanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            fd.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fd.decor.getViewTreeObserver().dispatchOnPreDraw(); // Frame 1: grav mutated, !locChanged.
            fd.plp.x = 60;
            fd.decor.getViewTreeObserver().dispatchOnPreDraw(); // Frame 2: plp.x=60 queued while grav pending.
            fd.panelCommitted[0] = 120;
            fd.decor.getViewTreeObserver().dispatchOnPreDraw(); // Frame 3: grav commit (+120).
            assertEquals("P1-1D Frame 3 grav commit keeps lp.x=-60", -60, fd.lp.x);
            fd.panelCommitted[0] = 60; // Frame 4: plp.x=60 under RIGHT gravity moves left by -60 (120 -> 60).
            fd.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1D Frame 4 plp.x=60 commit must not corrupt origin", -60, fd.lp.x);
            fd.hostOrigin[0] = 180; // Subsequent genuine host move +80 must track!
            fd.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1D subsequent host move +80 clamps to -140", -140, fd.lp.x);
        } finally {
            fd.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_1_recheckPreservesOriginUnderSameFrameOnGlobalLayoutOnPreDrawAndTwoFrameRetry() {
        // Case A: Unclamped menu, stationary drift under same-frame onGlobalLayout() -> onPreDraw() before commit.
        AsyncWmHarness ha = new AsyncWmHarness(360, 800, 100, 50, true, true);
        ha.failProbeAdd = true;
        try {
            FrameLayout l0 = ha.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            ha.popupLists.onGlobalLayout();
            ha.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = -60;
            ha.popupLists.updateViewLayout(l0, lp0);
            lp0.x = 100;
            ha.popupLists.updateViewLayout(l0, lp0);
            ha.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Stationary external drift to 60 (screenX = 160); same-frame onGlobalLayout -> onPreDraw BEFORE commit!
            ha.committed.get(l0)[0] = 60;
            ha.popupLists.onGlobalLayout();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            ha.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1A lp0.x recovered to 100", 100, lp0.x);
            lp0.x = 200;
            ha.popupLists.updateViewLayout(l0, lp0);
            assertEquals("P2-1A origin must stay 100 (clamp 200 -> 140, not 180)", 140, lp0.x);
        } finally {
            ha.close();
        }

        // Case B: Clamped menu (width=320, lp0.x=-60), stationary drift +40px under same-frame + 2-frame async retry.
        AsyncWmHarness hb = new AsyncWmHarness(360, 800, 100, 50, true, true);
        hb.failProbeAdd = true;
        try {
            FrameLayout l0 = hb.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            hb.popupLists.onGlobalLayout();
            assertEquals("initial clamp", -60, lp0.x);
            hb.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = -100;
            hb.popupLists.updateViewLayout(l0, lp0);
            lp0.x = -60;
            hb.popupLists.updateViewLayout(l0, lp0);
            hb.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Stationary drift +40px (screenX = 80), 2-frame async retry (onGlobalLayout -> onPreDraw, then onPreDraw, then commit).
            hb.committed.get(l0)[0] = -20;
            hb.popupLists.onGlobalLayout();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1B clamped lp0.x must stay -60 before 2-frame retry commits", -60, lp0.x);
            hb.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1B clamped lp0.x stays -60 after retry commits", -60, lp0.x);
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P2-1B L0 back at screenX=40", 40, pos[0]);
        } finally {
            hb.close();
        }

        // Case C: Genuine host move 100 -> 200 after coalesced A->B->A under onGlobalLayout -> onPreDraw.
        AsyncWmHarness hc = new AsyncWmHarness(360, 800, 100, 50, true, true);
        hc.failProbeAdd = true;
        try {
            FrameLayout l0 = hc.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            hc.popupLists.onGlobalLayout();
            hc.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = -60;
            hc.popupLists.updateViewLayout(l0, lp0);
            lp0.x = 100;
            hc.popupLists.updateViewLayout(l0, lp0);
            hc.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            hc.hostOrigin[0] = 200;
            for (int f = 0; f < 4; f++) {
                hc.popupLists.onGlobalLayout();
                l0.getViewTreeObserver().dispatchOnPreDraw();
                hc.commitAsync();
            }
            assertEquals("P2-1C genuine host move clamps lp0.x=40", 40, lp0.x);
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P2-1C L0 right edge inside display", 360, pos[0] + lp0.width);
        } finally {
            hc.close();
        }

        // Case D: Persistent WMS clamp -60 -> -50 after coalesced -60 -> -100 -> -60 stays bounded.
        AsyncWmHarness hd = new AsyncWmHarness(360, 800, 100, 50, true, true);
        hd.failProbeAdd = true;
        try {
            FrameLayout l0 = hd.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            hd.popupLists.onGlobalLayout();
            hd.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = -100;
            hd.popupLists.updateViewLayout(l0, lp0);
            lp0.x = -60;
            hd.popupLists.updateViewLayout(l0, lp0);
            hd.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            hd.updateCalls = 0;
            hd.committed.get(l0)[0] = -50;
            for (int f = 0; f < 14; f++) {
                hd.popupLists.onGlobalLayout();
                l0.getViewTreeObserver().dispatchOnPreDraw();
                hd.queued.clear();
            }
            assertTrue("P2-1D persistent WMS clamp stays bounded, got " + hd.updateCalls, hd.updateCalls <= 10);
        } finally {
            hd.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_2_recheckBreaksOutOfFixes8DeadlockAndClearsStaleChildRecheckOnRootPromotion() {
        // Case A: fixes == 8 (driven by WMS-clamped child L1) + coalesced A->B->A on L0 + host move 100 -> 200.
        AsyncWmHarness ha = new AsyncWmHarness(360, 800, 100, 50, true, true);
        ha.failProbeAdd = true;
        try {
            FrameLayout l0 = ha.addMenu(100, 40, 120, 120, true);
            FrameLayout l1 = ha.addMenu(220, 40, 80, 80, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            ha.popupLists.onGlobalLayout();
            ha.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Queue coalesced A->B->A on L0 (lp0.x stays 60 or 100; use actual settled x).
            int settledX = lp0.x;
            lp0.x = settledX - 40;
            ha.popupLists.updateViewLayout(l0, lp0);
            lp0.x = settledX;
            ha.popupLists.updateViewLayout(l0, lp0);
            ha.queued.clear();
            // Drive fixes to 8 via WMS clamping child L1 10px off its target across 10 frames!
            ha.committed.get(l1)[0] += 10;
            for (int f = 0; f < 10; f++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                ha.queued.clear();
            }
            // Restore L1 to its target and move host 100 -> 200 while fixes == 8!
            ha.committed.get(l1)[0] -= 10;
            ha.hostOrigin[0] = 200;
            for (int f = 0; f < 5; f++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                ha.commitAsync();
            }
            int[] p0 = new int[2], p1 = new int[2];
            l0.getLocationOnScreen(p0);
            l1.getLocationOnScreen(p1);
            assertTrue("P2-2A L0+L1 must recover on-screen despite fixes==8, right=" + (p1[0] + 80),
                    p1[0] + 80 <= 360);
            assertEquals("P2-2A L0 clamped cleanly for hostOrigin=200", -40, lp0.x);
        } finally {
            ha.close();
        }

        // Case B: Child L1 gets coalesced A->B->A + drift (stale recheck) before L0 detaches and promotes L1.
        AsyncWmHarness hb = new AsyncWmHarness(360, 800, 100, 50, true, true);
        hb.failProbeAdd = true;
        try {
            FrameLayout l0 = hb.addMenu(0, 40, 120, 120, true);
            FrameLayout l1 = hb.addMenu(120, 40, 120, 120, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            hb.popupLists.onGlobalLayout();
            hb.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            int l1x = lp1.x;
            lp1.x = l1x - 20;
            hb.popupLists.updateViewLayout(l1, lp1);
            lp1.x = l1x;
            hb.popupLists.updateViewLayout(l1, lp1);
            hb.queued.clear();
            // Trigger drift on child L1 so settlePending runs on L1 before L0 detaches!
            hb.committed.get(l1)[0] = l1x + 15;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            hb.committed.get(l1)[0] = l1x;
            // Shift hostOrigin so promoted L1's screen (X, Y) matches L0's old (rootSX, rootSY), then detach L0.
            int[] p0 = new int[2], p1 = new int[2];
            l0.getLocationOnScreen(p0);
            l1.getLocationOnScreen(p1);
            int expectedOriginX = hb.hostOrigin[0] + (p0[0] - p1[0]);
            hb.hostOrigin[0] = expectedOriginX;
            hb.hostOrigin[1] += p0[1] - p1[1];
            hb.realWm.removeView(l0);
            hb.added.remove(l0);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            lp1.x = 300;
            hb.popupLists.updateViewLayout(l1, lp1);
            assertEquals("P2-2B promoted L1 must recalibrate origin despite prior child coalesced drift",
                    360 - expectedOriginX - 120, lp1.x);
        } finally {
            hb.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_1_matchesDeltaUsesExactGravitySignUnderRightAndBottom() {
        // Horizontal: Gravity.TOP | Gravity.RIGHT -> plp.x: 0 -> 60 moves LEFT (-60), NOT right (+60)!
        PanelFixture fh = new PanelFixture(Gravity.TOP | Gravity.RIGHT);
        try {
            fh.hostOrigin[0] = 160; // Genuine host move +60 (dx = +60).
            fh.plp.x = 60; // Uncommitted self-move whose real Android delta is -60!
            fh.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-1H host move +60 must NOT be swallowed by RIGHT-gravity +60 plp.x", -120, fh.lp.x);
            fh.panelCommitted[0] = -60; // Frame 2: self-move commits left by -60 (dx = -60).
            fh.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-1H Frame 2 RIGHT self-move commit (-60) must be absorbed", -120, fh.lp.x);
        } finally {
            fh.close();
        }

        // Vertical: Gravity.BOTTOM | Gravity.LEFT -> plp.y: 0 -> 40 moves UP (-40), NOT down (+40)!
        PanelFixture fv = new PanelFixture(Gravity.BOTTOM | Gravity.LEFT);
        try {
            fv.hostOrigin[1] = 90; // Genuine vertical host move +40 (dy = +40).
            fv.plp.y = 40; // Uncommitted self-move whose real Android delta is -40!
            fv.decor.getViewTreeObserver().dispatchOnPreDraw();
            // Host moved down +40, so menu naturalY=40 stays anchored at 40 (no vertical corruption) -> verify originY=90:
            // Move hostOrigin[1] to 700 (screen bottom 800, menu h=120 -> clamps lp.y to 800 - 700 - 120 = -20; if +40 was swallowed, originY would be 660 -> lp.y=20!).
            fv.panelCommitted[1] = -40; // Frame 2: BOTTOM self-move commits up by -40 (dy = -40), absorbed!
            fv.decor.getViewTreeObserver().dispatchOnPreDraw();
            fv.hostOrigin[1] = 700;
            fv.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-1V vertical origin tracked +40 host move and absorbed -40 BOTTOM commit", -20, fv.lp.y);
        } finally {
            fv.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p3_2_fbPendQueueHandlesMoreThanEightQueuedPanelUpdates() {
        PanelFixture f = new PanelFixture(Gravity.TOP | Gravity.LEFT);
        try {
            // Queue 12 async plp.x updates (10..120) before Commit 1 lands.
            for (int step = 1; step <= 12; step++) {
                f.plp.x = step * 10;
                f.decor.getViewTreeObserver().dispatchOnPreDraw();
            }
            assertEquals("before commits lp.x stays -60", -60, f.lp.x);
            for (int step = 1; step <= 12; step++) {
                f.panelCommitted[0] = step * 10;
                f.decor.getViewTreeObserver().dispatchOnPreDraw();
                assertEquals("P3-2 commit #" + step + " must not corrupt origin", -60, f.lp.x);
            }
            f.hostOrigin[0] = 180;
            f.decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P3-2 host move +80 after 12 queued updates clamps to -140", -140, f.lp.x);
        } finally {
            f.close();
        }
    }
}
