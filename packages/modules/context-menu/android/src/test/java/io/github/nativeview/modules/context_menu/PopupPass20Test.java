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

/** Pass 20 adversarial regressions covering P1-1, P2-1, P2-2, and P2-3. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass20Test {
    private static final class CascadePanelFixture {
        final WindowManager realWm;
        final Context ctx;
        final IBinder subToken = new Binder();
        final FrameLayout panelRoot, l0;
        final View panelAnchor;
        final WindowManager.LayoutParams plp, lp0;
        final PopupLists popupLists;
        final int[] hostOrigin = {100, 50}, panelCommitted = {0, 0}, l0Committed = {100, 40}, l1Committed = {220, 40};
        FrameLayout l1;

        CascadePanelFixture(int initialGravity, int l0RowW, boolean withChild) {
            FrameLayout activityRoot = ControlAppearance.attachedRoot();
            ctx = activityRoot.getContext();
            realWm = ctx.getSystemService(WindowManager.class);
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
            l0 = makeMenu(l0Committed, 100, 40, 160, l0RowW);
            lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            if (withChild) l1 = makeMenu(l1Committed, 220, 40, 80, 80);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.remeasure(panelAnchor);
        }

        private FrameLayout makeMenu(int[] committed, int x, int y, int initW, int rowW) {
            FrameLayout decor = new FrameLayout(ctx) {
                @Override public void getLocationOnScreen(int[] o) {
                    o[0] = hostOrigin[0] + committed[0];
                    o[1] = hostOrigin[1] + committed[1];
                }
                @Override public IBinder getApplicationWindowToken() { return subToken; }
            };
            ListView lv = new ListView(ctx) {
                @Override public IBinder getApplicationWindowToken() { return subToken; }
            };
            lv.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 1; }
                @Override public Object getItem(int p) { return "Item"; }
                @Override public long getItemId(int p) { return p; }
                @Override public View getView(int p, View cv, ViewGroup parent) {
                    return new View(ctx) {
                        @Override protected void onMeasure(int w, int h) { setMeasuredDimension(rowW, 48); }
                    };
                }
            });
            decor.addView(lv, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                    initW, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp.token = subToken;
            lp.x = x;
            lp.y = y;
            popupLists.addView(decor, lp);
            decor.measure(View.MeasureSpec.makeMeasureSpec(initW, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, initW, 120);
            return decor;
        }

        void close() {
            if (l1 != null) popupLists.removeView(l1);
            popupLists.removeView(l0);
            realWm.removeView(panelRoot);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_1_fbGravPendSurvivesSameFrameOnGlobalLayoutCascadePreDrawsReconcileAndCaseD() {
        // #1a: Single L0, Frame 1 runs onGlobalLayout() -> L0.onPreDraw(), Frame 2 grav commits (+120).
        CascadePanelFixture f1a = new CascadePanelFixture(Gravity.TOP | Gravity.LEFT, 320, false);
        try {
            assertEquals(-60, f1a.lp0.x);
            f1a.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            f1a.popupLists.onGlobalLayout();
            f1a.l0.getViewTreeObserver().dispatchOnPreDraw();
            f1a.panelCommitted[0] = 120; // Frame 2: grav commit lands.
            f1a.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1 #1a grav commit after Frame 1 onGlobalLayout->onPreDraw must not corrupt origin",
                    -60, f1a.lp0.x);
        } finally {
            f1a.close();
        }

        // #1b: Same Frame 1 onGlobalLayout->onPreDraw on full-width panel (Frame 2 idle), Frame 3 host move +160.
        CascadePanelFixture f1b = new CascadePanelFixture(Gravity.TOP | Gravity.LEFT, 320, false);
        try {
            f1b.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            f1b.popupLists.onGlobalLayout();
            f1b.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 1
            f1b.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 2 idle expires fbGravPend
            f1b.hostOrigin[0] = 260;
            f1b.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 3 host move +160
            assertEquals("P1-1 #1b host move +160 after idle Frame 2 clamps to -220", -220, f1b.lp0.x);
        } finally {
            f1b.close();
        }

        // #2: 2-level cascade L0 + L1, BOTH dispatch orders (L0->L1 and L1->L0) on Frame 1, Frame 2 grav commits.
        for (boolean childFirst : new boolean[]{false, true}) {
            CascadePanelFixture f2 = new CascadePanelFixture(Gravity.TOP | Gravity.LEFT, 240, true);
            try {
                assertEquals(-60, f2.lp0.x); // total = 240 + 80 = 320 -> lp0.x = -60
                f2.plp.gravity = Gravity.TOP | Gravity.RIGHT;
                if (childFirst) {
                    f2.l1.getViewTreeObserver().dispatchOnPreDraw();
                    f2.l0.getViewTreeObserver().dispatchOnPreDraw();
                } else {
                    f2.l0.getViewTreeObserver().dispatchOnPreDraw();
                    f2.l1.getViewTreeObserver().dispatchOnPreDraw();
                }
                f2.panelCommitted[0] = 120; // Frame 2: grav commit lands.
                f2.l0.getViewTreeObserver().dispatchOnPreDraw();
                f2.l1.getViewTreeObserver().dispatchOnPreDraw();
                assertEquals("P1-1 #2 childFirst=" + childFirst + " cascade must not expire fbGravPend early",
                        -60, f2.lp0.x);
            } finally {
                f2.close();
            }
        }

        // #3: L0.onPreDraw() triggers reconcile(null) on Frame 1 (from off-target L0), Frame 2 grav commits.
        CascadePanelFixture f3 = new CascadePanelFixture(Gravity.TOP | Gravity.LEFT, 320, false);
        try {
            f3.l0Committed[0] = -60;
            f3.l0.getViewTreeObserver().dispatchOnPreDraw(); // settle pending
            f3.l0Committed[0] = -50; // 10px off target -> L0.onPreDraw will call reconcile(null) on Frame 1!
            f3.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            f3.l0.getViewTreeObserver().dispatchOnPreDraw();
            f3.l0Committed[0] = -60;
            f3.panelCommitted[0] = 120; // Frame 2: grav commit lands.
            f3.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1 #3 reconcile inside L0.onPreDraw must not expire fbGravPend early", -60, f3.lp0.x);
        } finally {
            f3.close();
        }

        // #4: Pass 19 Case D under onGlobalLayout -> L0.onPreDraw + L1.onPreDraw across Frames 1..4!
        CascadePanelFixture f4 = new CascadePanelFixture(Gravity.TOP | Gravity.LEFT, 240, true);
        try {
            assertEquals(-60, f4.lp0.x);
            // Frame 1: grav mutated, onGlobalLayout -> L0 -> L1.
            f4.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            f4.popupLists.onGlobalLayout();
            f4.l0.getViewTreeObserver().dispatchOnPreDraw();
            f4.l1.getViewTreeObserver().dispatchOnPreDraw();
            // Frame 2: plp.x = 60 mutated, onGlobalLayout -> L0 -> L1.
            f4.plp.x = 60;
            f4.popupLists.onGlobalLayout();
            f4.l0.getViewTreeObserver().dispatchOnPreDraw();
            f4.l1.getViewTreeObserver().dispatchOnPreDraw();
            // Frame 3: grav commit (+120) lands.
            f4.panelCommitted[0] = 120;
            f4.popupLists.onGlobalLayout();
            f4.l0.getViewTreeObserver().dispatchOnPreDraw();
            f4.l1.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1 #4 Frame 3 grav commit keeps lp0.x=-60", -60, f4.lp0.x);
            // Frame 4: plp.x=60 commit (-60 under RIGHT) lands.
            f4.panelCommitted[0] = 60;
            f4.popupLists.onGlobalLayout();
            f4.l0.getViewTreeObserver().dispatchOnPreDraw();
            f4.l1.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1 #4 Frame 4 plp.x commit keeps lp0.x=-60", -60, f4.lp0.x);
            // Frame 5: genuine host move +80 must track!
            f4.hostOrigin[0] = 180;
            f4.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1 #4 Frame 5 host move +80 clamps to -140", -140, f4.lp0.x);
        } finally {
            f4.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_1_multiLevelCascadePreDrawsDoNotAdvanceRecheckEarly() {
        // #1: 3-level cascade L0+L1+L2, 1-frame async retry under onGlobalLayout -> L0 -> L1 -> L2 on Frame 1.
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h1.failProbeAdd = true;
        try {
            FrameLayout l0 = h1.addMenu(0, 40, 100, 100, true);
            FrameLayout l1 = h1.addMenu(100, 40, 80, 80, true);
            FrameLayout l2 = h1.addMenu(180, 40, 80, 80, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h1.popupLists.onGlobalLayout();
            h1.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            int base = lp0.x;
            lp0.x = base - 40;
            h1.popupLists.updateViewLayout(l0, lp0);
            lp0.x = base;
            h1.popupLists.updateViewLayout(l0, lp0);
            h1.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Stationary external drift +40px on L0; Frame 1 runs onGlobalLayout -> L0 -> L1 -> L2 BEFORE commit!
            h1.committed.get(l0)[0] = base + 40;
            h1.popupLists.onGlobalLayout();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            l1.getViewTreeObserver().dispatchOnPreDraw();
            l2.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 #1 3-level cascade Frame 1 must not corrupt lp0.x before commit", base, lp0.x);
            h1.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = 200;
            h1.popupLists.updateViewLayout(l0, lp0);
            // total width = 260, origin = 100 -> frame.right - 260 = 260 - 260 = 0 (corrupted origin=140 would give -40!).
            assertEquals("P2-1 #1 origin must stay 100 (clamp 200 -> 0, not -40)", 0, lp0.x);
        } finally {
            h1.close();
        }

        // #2: 2-level clamped cascade L0+L1 (200+120=320, lp0.x=-60), 2-frame async retry with L0->L1 each frame.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h2.failProbeAdd = true;
        try {
            FrameLayout l0 = h2.addMenu(100, 40, 120, 200, true);
            FrameLayout l1 = h2.addMenu(220, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h2.popupLists.onGlobalLayout();
            assertEquals(-60, lp0.x);
            h2.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = -100;
            h2.popupLists.updateViewLayout(l0, lp0);
            lp0.x = -60;
            h2.popupLists.updateViewLayout(l0, lp0);
            h2.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Stationary drift +40px; Frame 1 (onGlobalLayout -> L0 -> L1) AND Frame 2 (L0 -> L1) before commit!
            h2.committed.get(l0)[0] = -20;
            h2.popupLists.onGlobalLayout();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            l1.getViewTreeObserver().dispatchOnPreDraw();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            l1.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 #2 2-level cascade must not corrupt lp0.x across 2-frame async retry", -60, lp0.x);
            h2.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 #2 lp0.x stays -60 after commit", -60, lp0.x);
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P2-1 #2 L0 back at screenX=40", 40, pos[0]);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_2_continuousMultiFrameHostDragAdvancesRecheckAndTracksEveryFrame() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.failProbeAdd = true;
        try {
            FrameLayout l0 = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.onGlobalLayout();
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = -60;
            h.popupLists.updateViewLayout(l0, lp0);
            lp0.x = 100;
            h.popupLists.updateViewLayout(l0, lp0);
            h.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Continuous +10px/frame host drag for 20 frames (hostOrigin: 110 -> 300)!
            int[] pos = new int[2];
            for (int f = 1; f <= 20; f++) {
                h.hostOrigin[0] = 100 + f * 10;
                l0.getViewTreeObserver().dispatchOnPreDraw();
                h.commitAsync();
                if (f >= 6) {
                    l0.getLocationOnScreen(pos);
                    // Within 2 async frames of +10px/frame drag (frozen recheck drifts monotonically to 520).
                    assertTrue("P2-2 frame " + f + " must stay bounded during drag, right=" + (pos[0] + lp0.width),
                            pos[0] + lp0.width <= 380);
                }
            }
            for (int s = 0; s < 3; s++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                h.commitAsync();
            }
            assertEquals("P2-2 final lp0.x at hostOrigin=300", -60, lp0.x);
            l0.getLocationOnScreen(pos);
            assertEquals("P2-2 final screen right edge", 360, pos[0] + lp0.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_3_anchorlessToAnchoredTransitionClearsStaleRecheckAndRecoversImmediately() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.failProbeAdd = true;
        try {
            FrameLayout l0 = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.onGlobalLayout(); // anchor == null (anchorless)
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp0.x = -60;
            h.popupLists.updateViewLayout(l0, lp0);
            lp0.x = 100;
            h.popupLists.updateViewLayout(l0, lp0);
            h.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Drift to 60 and arm recheck = 2 via onGlobalLayout(), then bind panelAnchor via remeasure()!
            h.committed.get(l0)[0] = 60;
            h.popupLists.onGlobalLayout();
            h.queued.clear(); // Suppose retry was dropped before remeasure(panelAnchor) binds fbHost!
            h.popupLists.remeasure(h.panelAnchor);
            h.commitAsync();
            for (int f = 0; f < 4; f++) {
                l0.getViewTreeObserver().dispatchOnPreDraw();
                h.commitAsync();
            }
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P2-3 lp0.x stays 100", 100, lp0.x);
            assertEquals("P2-3 L0 recovered to screenX=200 (not stuck at 160 due to deadlocked recheck)", 200, pos[0]);
            // Verify origin stayed 100 and anchored host moves work cleanly.
            h.hostOrigin[0] = 200;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-3 anchored host move 100->200 clamps lp0.x=40", 40, lp0.x);
        } finally {
            h.close();
        }
    }
}
