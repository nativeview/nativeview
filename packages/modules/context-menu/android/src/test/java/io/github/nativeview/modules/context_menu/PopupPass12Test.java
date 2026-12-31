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
import android.view.MenuItem;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ListView;
import android.widget.PopupMenu;

import io.github.nativeview.android.ControlAppearance;
import io.github.nativeview.modules.context_menu.PopupOriginTest.AsyncWmHarness;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** Pass 12 adversarial regressions: panelRoot delta tracking, reactiveMask, 3-level flipAbove, fixes & reset. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass12Test {
    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29NonUniformClampedDragsNeverFalsePopReactiveEntries() {
        // P1-1: Both real panelRoot tracking AND frozen/lagging panelRoot must survive +10,+25,-35 and +30,+20,-30.
        int[][] drags = {{110, 135, 100}, {130, 150, 120}};
        int[] expectedLp = {-60, -80};
        for (boolean lag : new boolean[]{false, true}) {
            for (int d = 0; d < drags.length; d++) {
                AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
                h.panelLags = lag;
                try {
                    FrameLayout decor = h.addMenu(100, 40, 160, 320, true);
                    WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                    h.popupLists.remeasure(h.panelAnchor);
                    assertEquals("initial clamp", -60, lp.x);
                    for (int nextOrigin : drags[d]) {
                        h.hostOrigin[0] = nextOrigin;
                        decor.getViewTreeObserver().dispatchOnPreDraw();
                    }
                    assertEquals("lag=" + lag + " drag#" + d + " lp.x", expectedLp[d], lp.x);
                    h.commitAsync();
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                    int[] pos = new int[2];
                    decor.getLocationOnScreen(pos);
                    assertEquals("lag=" + lag + " drag#" + d + " screen right fits 360", 360, pos[0] + lp.width);
                } finally {
                    h.close();
                }
            }
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29WiggleDragReversalAndMonotonicThreeStepNeverFalsePop() {
        // P1-2: Clamped wiggle (+50,-50,+50), smooth drag+reversal (+20,+20,-20,-20), monotonic (+20,+20,+20).
        for (boolean lag : new boolean[]{false, true}) {
            // Case 1: Clamped wiggle +50, -50, +50 without commits.
            AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h1.panelLags = lag;
            try {
                FrameLayout decor = h1.addMenu(100, 40, 160, 320, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h1.popupLists.remeasure(h1.panelAnchor);
                for (int nextOrigin : new int[]{150, 100, 150}) {
                    h1.hostOrigin[0] = nextOrigin;
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                }
                assertEquals("lag=" + lag + " wiggle must clamp to -110", -110, lp.x);
                h1.commitAsync();
                decor.getViewTreeObserver().dispatchOnPreDraw();
                int[] pos = new int[2];
                decor.getLocationOnScreen(pos);
                assertEquals("lag=" + lag + " wiggle screen right fits 360", 360, pos[0] + lp.width);
            } finally {
                h1.close();
            }

            // Case 2: Smooth drag + reversal (+20,+20,-20,-20) with inFlight=[50, 70].
            AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h2.panelLags = lag;
            try {
                FrameLayout decor = h2.addMenu(100, 40, 120, 120, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h2.popupLists.remeasure(h2.panelAnchor);
                lp.x = 50;
                h2.popupLists.updateViewLayout(decor, lp);
                lp.x = 70;
                h2.popupLists.updateViewLayout(decor, lp);
                for (int nextOrigin : new int[]{120, 140, 120, 100}) {
                    h2.hostOrigin[0] = nextOrigin;
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                }
                lp.x = 200; // origin=100, width=120: 100 + 200 + 120 = 420 -> clamps to 140.
                h2.popupLists.updateViewLayout(decor, lp);
                assertEquals("lag=" + lag + " drag+reversal must keep origin=100", 140, lp.x);
            } finally {
                h2.close();
            }

            // Case 3: Monotonic 3-step drag (+20,+20,+20) with inFlight=[50, 70, 90].
            AsyncWmHarness h3 = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h3.panelLags = lag;
            try {
                FrameLayout decor = h3.addMenu(100, 40, 120, 120, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h3.popupLists.remeasure(h3.panelAnchor);
                for (int next : new int[]{50, 70, 90}) {
                    lp.x = next;
                    h3.popupLists.updateViewLayout(decor, lp);
                }
                for (int nextOrigin : new int[]{120, 140, 160}) {
                    h3.hostOrigin[0] = nextOrigin;
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                }
                lp.x = 200; // origin=160, width=120: 160 + 200 + 120 = 480 -> clamps to 80.
                h3.popupLists.updateViewLayout(decor, lp);
                assertEquals("lag=" + lag + " monotonic 3-step drag must keep origin=160", 80, lp.x);
            } finally {
                h3.close();
            }
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29OneFramePanelRootBinderLagConvergesWithoutOscillationOrDoubleCount() {
        // Case A: Simultaneous host +50 + commit(-60) while panelRoot lags by 1 Binder message.
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.panelLags = true;
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initial clamp", -60, lp.x);
            // Frame 1: decor moves + commits -60 (screen 90), panelRoot still at 100.
            h.hostOrigin[0] = 150;
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Frame 2: panelRoot catches up to 150 -> must recover exact origin=150 and clamp -110 immediately!
            h.panelOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("1-frame Binder lag catch-up must clamp to -110", -110, lp.x);
            h.commitAsync();
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }

        // Case B: Pure host +50 (NO commit) with 1-frame panelRoot lag must NOT double-count origin to 200.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h2.panelLags = true;
        try {
            FrameLayout decor = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            h2.hostOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("frame 1 clamps to -110", -110, lp.x);
            // Frame 2: panelRoot catches up to 150 while decor stays at 250 -> origin must stay 150 (not 200)!
            h2.panelOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("frame 2 must keep lp.x=-110 without double-counting", -110, lp.x);
            h2.commitOne(decor); // -60 lands at 90 -> Tier 1 exact match!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h2.commitOne(decor); // -110 lands at 40 -> Tier 1 exact match!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29EqualDeltaCommitChainsRecoverExactOriginWithoutWrongPop() {
        // P2-1 Case A: [60, 40, 20, 0] with coalesced start (40 lands with host +20, then 20, 0) under real & 1-frame lag.
        for (boolean oneFrameLag : new boolean[]{false, true}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h.panelLags = oneFrameLag;
            try {
                FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h.popupLists.remeasure(h.panelAnchor);
                for (int next : new int[]{60, 40, 20, 0}) {
                    lp.x = next;
                    h.popupLists.updateViewLayout(decor, lp);
                }
                h.queued.get(decor).pollFirst(); // Coalesce 60 -> 40 lands on Frame 1 with host +20!
                h.hostOrigin[0] = 120;
                h.commitOne(decor); // 40 at 160
                decor.getViewTreeObserver().dispatchOnPreDraw();
                if (oneFrameLag) h.panelOrigin[0] = 120;
                h.commitOne(decor); // 20 at 140
                decor.getViewTreeObserver().dispatchOnPreDraw();
                h.commitOne(decor); // 0 at 120
                decor.getViewTreeObserver().dispatchOnPreDraw();
                lp.x = 200; // origin=120 -> clamps to 120.
                h.popupLists.updateViewLayout(decor, lp);
                assertEquals("lag=" + oneFrameLag + " [60,40,20,0] coalesced start must recover origin=120", 120, lp.x);
            } finally {
                h.close();
            }
        }

        // P2-1 Case B: [60, 40, 90, 70, 50] coalesced to 90 landing with host +20, then 70, 50 (real & 1-frame lag).
        for (boolean oneFrameLag : new boolean[]{false, true}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h.panelLags = oneFrameLag;
            try {
                FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h.popupLists.remeasure(h.panelAnchor);
                for (int next : new int[]{60, 40, 90, 70, 50}) {
                    lp.x = next;
                    h.popupLists.updateViewLayout(decor, lp);
                }
                h.queued.get(decor).pollFirst(); // Coalesce 60
                h.queued.get(decor).pollFirst(); // Coalesce 40 -> 90 lands on Frame 1 with host +20!
                h.hostOrigin[0] = 120;
                h.commitOne(decor); // 90 at 210
                decor.getViewTreeObserver().dispatchOnPreDraw();
                if (oneFrameLag) h.panelOrigin[0] = 120;
                h.commitOne(decor); // 70 at 190
                decor.getViewTreeObserver().dispatchOnPreDraw();
                h.commitOne(decor); // 50 at 170
                decor.getViewTreeObserver().dispatchOnPreDraw();
                lp.x = 200; // origin=120 -> clamps to 120.
                h.popupLists.updateViewLayout(decor, lp);
                assertEquals("lag=" + oneFrameLag + " [60,40,90,70,50] coalesced start must recover origin=120",
                        120, lp.x);
            } finally {
                h.close();
            }
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void dynamicL1HeightGrowthInvalidatesL2DescendantFlipAbove() {
        // P2-2: 3-level cascade L0(y=520,h=48) -> L1(y=520,h=64,flip=false) -> L2(h=340,flip=true at y=228).
        // Resizing L1 64->400 flips L1 to y=168 and MUST invalidate L2's flipAbove so L2 un-flips to y=168!
        AsyncWmHarness h = new AsyncWmHarness(1280, 800, 0, 0, false, false);
        try {
            PopupMenu pm = new PopupMenu(h.ctx, h.panelAnchor);
            SubMenu sub1 = pm.getMenu().addSubMenu(0, 1, 0, "Level 1");
            SubMenu sub2 = sub1.addSubMenu(0, 2, 0, "Level 2");
            MenuItem leaf = sub2.add("Leaf");

            FrameLayout l0 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) { o[0] = 40; o[1] = 520; }
            };
            ListView lv0 = new ListView(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) { o[0] = 40; o[1] = 520; }
            };
            lv0.setAdapter(singleRow(h.ctx, sub1.getItem(), 160, 48, l0));
            l0.addView(lv0, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                    160, 48, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp0.x = 40;
            lp0.y = 520;
            h.popupLists.addView(l0, lp0);
            h.added.add(l0);
            h.layoutMenu(l0, 160, 48);

            FrameLayout l1 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) {
                    int[] c = h.committed.get(this);
                    o[0] = c != null ? c[0] : 200;
                    o[1] = c != null ? c[1] : 520;
                }
            };
            ListView lv1 = new ListView(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) { l1.getLocationOnScreen(o); }
            };
            lv1.setAdapter(singleRow(h.ctx, sub2.getItem(), 160, 48, l1));
            l1.addView(lv1, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                    160, 64, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp1.x = 200;
            lp1.y = 520;
            h.popupLists.addView(l1, lp1);
            h.added.add(l1);
            h.layoutMenu(l1, 160, 64);

            FrameLayout l2 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) {
                    int[] c = h.committed.get(this);
                    o[0] = c != null ? c[0] : 360;
                    o[1] = c != null ? c[1] : 520;
                }
            };
            ListView lv2 = new ListView(h.ctx);
            lv2.setAdapter(singleRow(h.ctx, leaf, 160, 48, l2));
            l2.addView(lv2, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp2 = new WindowManager.LayoutParams(
                    160, 340, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp2.x = 360;
            lp2.y = 520;
            h.popupLists.addView(l2, lp2);
            h.added.add(l2);
            h.layoutMenu(l2, 160, 340);

            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initial L1 top-aligned at 520", 520, lp1.y);
            assertEquals("initial L2 flipped above L1 row0 (520+48-340=228)", 228, lp2.y);

            // Grow L1 height 64 -> 400 and run onGlobalLayout() without remeasure().
            lp1.height = 400;
            h.layoutMenu(l1, 160, 400);
            h.popupLists.onGlobalLayout();
            assertEquals("grown L1 flips above L0 row0 (520+48-400=168)", 168, lp1.y);
            assertEquals("P2-2 L2 must invalidate flipAbove and un-flip to 168 (not stay at 0)", 168, lp2.y);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w800dp-h800dp-mdpi")
    public void applyLayoutOriginShiftResetsFixesImmediatelyAndAppWindowClearsUncertainty() {
        // P3-1: Exhaust fixes=8, trigger L0 applyLayout origin shift (measuring=true) while L1 keeps
        // colX==lp1.x, y==lp1.y, width==lp1.width and sits 1px off -> L1 must retry IMMEDIATELY on depth=1!
        Context ctx = ControlAppearance.attachedRoot().getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        IBinder subToken = new Binder();
        int[] hostOrigin = {100, 0}, l0Pos = {20, 760}, l1Pos = {140, 0}, l1Calls = {0};
        boolean[] shiftOnce = {false}, stallL1 = {false};
        FrameLayout panelRoot = new FrameLayout(ctx) {
            @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 800, 800); }
            @Override public void getLocationOnScreen(int[] o) { o[0] = 0; o[1] = 0; }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        View panelAnchor = new View(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        panelRoot.addView(panelAnchor, new FrameLayout.LayoutParams(48, 48));
        realWm.addView(panelRoot, new WindowManager.LayoutParams(
                120, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT));
        final View[] refs = new View[2];
        WindowManager wm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void addView(View v, ViewGroup.LayoutParams p) {
                realWm.addView(v, p);
                if (!(v instanceof FrameLayout)) v.layout(0, 0, 0, 0);
            }
            @Override public void removeView(View v) { realWm.removeView(v); }
            @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {
                WindowManager.LayoutParams w = (WindowManager.LayoutParams) p;
                if (v == refs[0]) {
                    if (shiftOnce[0]) {
                        shiftOnce[0] = false;
                        hostOrigin[0] += 20;
                    } else {
                        l0Pos[0] = w.x;
                        l0Pos[1] = w.y;
                    }
                } else if (v == refs[1]) {
                    l1Calls[0]++;
                    if (!stallL1[0]) {
                        l1Pos[0] = w.x;
                        l1Pos[1] = w.y;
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
                    @Override public void getLocationOnScreen(int[] out) {
                        out[0] = hostOrigin[0];
                        out[1] = hostOrigin[1];
                    }
                };
            }
        };
        FrameLayout l0 = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] o) { o[0] = hostOrigin[0] + l0Pos[0]; o[1] = hostOrigin[1] + l0Pos[1]; }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        ListView lv0 = new ListView(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        lv0.setAdapter(singleRow(ctx, "A", 120, 48, l0));
        l0.addView(lv0, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        FrameLayout l1 = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] o) { o[0] = hostOrigin[0] + l1Pos[0]; o[1] = hostOrigin[1] + l1Pos[1]; }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        ListView lv1 = new ListView(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        lv1.setAdapter(singleRow(ctx, "B", 120, 48, l1));
        l1.addView(lv1, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        refs[0] = l0;
        refs[1] = l1;
        WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                120, 80, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp0.x = 20;
        lp0.y = 760;
        WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                120, 800, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp1.x = 140;
        lp1.y = 0;
        try {
            popupLists.addView(l0, lp0);
            popupLists.addView(l1, lp1);
            l0.measure(View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(80, View.MeasureSpec.EXACTLY));
            l0.layout(0, 0, 120, 80);
            l1.measure(View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY));
            l1.layout(0, 0, 120, 800);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.remeasure(panelAnchor);
            // Exhaust fixes to exactly 8 via L1 stalling 1px off.
            stallL1[0] = true;
            l1Pos[0] = lp1.x + 1;
            int base = l1Calls[0];
            for (int r = 0; r < 8; r++) popupLists.onGlobalLayout();
            assertEquals("fixes reaches 8", base + 8, l1Calls[0]);
            // Grow L0 height 80 -> 100 so L0 clamps y 720 -> 700 and shifts hostOrigin inside applyLayout (measuring=true),
            // while L1 stays unclamped at (colX=140==lp1.x, y=0==lp1.y, width=120==lp1.width) and 1px off!
            l0.measure(View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY));
            l0.layout(0, 0, 120, 100);
            l1Calls[0] = 0;
            shiftOnce[0] = true;
            popupLists.onGlobalLayout();
            assertEquals("P3-1 applyLayout origin shift must reset fixes=0 immediately for depth=1 L1 retry",
                    1, l1Calls[0]);
        } finally {
            realWm.removeView(l1);
            realWm.removeView(l0);
            realWm.removeView(panelRoot);
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void switchingFromAppWindowBackToFallbackClearsStaleUncertainty() {
        // P3-2: Switch from uncertain fallback -> appWindow (app != null) -> back to fallback starts clean!
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.panelLags = true;
        try {
            FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = 50;
            h.popupLists.updateViewLayout(decor, lp);
            lp.x = 70;
            h.popupLists.updateViewLayout(decor, lp);
            // Make Track uncertain in fallback mode (host moves +20 while panelRoot lags).
            h.hostOrigin[0] = 120;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Switch anchor to a real Activity-hosted top-level view (app != null) -> must clear uncertain & host tracking!
            FrameLayout appRoot = new FrameLayout(h.ctx) {
                @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
                @Override public void getLocationOnScreen(int[] o) { o[0] = 120; o[1] = 50; }
            };
            View appAnchor = new View(h.ctx);
            appRoot.addView(appAnchor, new FrameLayout.LayoutParams(48, 48));
            h.realWm.addView(appRoot, new WindowManager.LayoutParams(
                    360, 800, WindowManager.LayoutParams.TYPE_APPLICATION, 0, PixelFormat.TRANSLUCENT));
            h.added.add(appRoot);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            h.popupLists.remeasure(appAnchor);
            h.commitAsync();
            // Re-enter fallback mode with panelAnchor at new hostOrigin=140: must NOT carry stale uncertain/offset!
            h.panelLags = false;
            h.hostOrigin[0] = 140;
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = 40;
            h.popupLists.updateViewLayout(decor, lp);
            lp.x = 60;
            h.popupLists.updateViewLayout(decor, lp);
            // Pure host move +20 (dx = +20 == 60 - 40): if uncertain was stale-true from before, Tier 2 could pop!
            h.panelLags = true;
            h.panelOrigin[0] = 140;
            h.hostOrigin[0] = 160;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=160, width=120 -> clamps to 80 (stale-uncertain pop of 60 would corrupt origin to 120 -> 120!).
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("P3-2 re-entering fallback after appWindow must clear stale uncertain/host tracking", 80, lp.x);
        } finally {
            h.close();
        }
    }

    private static BaseAdapter singleRow(Context ctx, Object item, int w, int h, View host) {
        return new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int p) { return item; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int ws, int hs) { setMeasuredDimension(w, h); }
                    @Override public void getLocationOnScreen(int[] o) { host.getLocationOnScreen(o); }
                };
            }
        };
    }
}
