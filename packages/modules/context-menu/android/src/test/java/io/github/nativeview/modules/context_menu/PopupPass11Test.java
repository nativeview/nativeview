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

/** Pass 11 adversarial regression tests for PopupLists pre-API 29 recovery, pre-layout, and flipAbove. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass11Test {
    private static WindowManager wrapWm(WindowManager realWm,
            java.util.function.BiConsumer<View, WindowManager.LayoutParams> onAdd,
            java.util.function.BiConsumer<View, WindowManager.LayoutParams> onUpdate) {
        return new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void removeView(View v) { realWm.removeView(v); }
            @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
            @Override public void addView(View v, ViewGroup.LayoutParams p) {
                if (onAdd != null) onAdd.accept(v, (WindowManager.LayoutParams) p);
                realWm.addView(v, p);
            }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {
                onUpdate.accept(v, (WindowManager.LayoutParams) p);
            }
        };
    }

    private static BaseAdapter fixedRowAdapter(Context ctx, Object item, int rowW, int rowH, int[] rowLocY) {
        return new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int p) { return item; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int w, int h) { setMeasuredDimension(rowW, rowH); }
                    @Override public void getLocationOnScreen(int[] o) {
                        o[0] = 40;
                        o[1] = rowLocY != null ? rowLocY[0] : 0;
                    }
                };
            }
        };
    }

    private static FrameLayout makeMenu(Context ctx, IBinder tok, BaseAdapter adapter, int[] pos, int[] hostOrigin,
            boolean[] relaidOut, int[] xOut, int[] yOut) {
        FrameLayout decor = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] o) {
                if (relaidOut != null && !relaidOut[0]) {
                    o[0] = 0;
                    o[1] = 0;
                } else {
                    o[0] = (hostOrigin != null ? hostOrigin[0] : 0) + (xOut != null ? xOut[0] : pos[0]);
                    o[1] = (hostOrigin != null ? hostOrigin[1] : 0) + (yOut != null ? yOut[0] : pos[1]);
                }
            }
            @Override public IBinder getApplicationWindowToken() { return tok != null ? tok : super.getApplicationWindowToken(); }
        };
        ListView lv = new ListView(ctx) {
            @Override public void getLocationOnScreen(int[] o) { decor.getLocationOnScreen(o); }
            @Override public IBinder getApplicationWindowToken() { return tok != null ? tok : super.getApplicationWindowToken(); }
        };
        lv.setAdapter(adapter);
        decor.addView(lv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        return decor;
    }

    private static void layoutView(View v, int w, int h) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        v.layout(0, 0, w, h);
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29SingleInFlightClampedSimultaneousMoveConverges() {
        // P1-1 Case 1: Single in-flight clamped (-60) + simultaneous host 100 -> 150 + commit(-60).
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initial clamp", -60, lp.x);
            h.hostOrigin[0] = 150;
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            for (int f = 2; f <= 7; f++) {
                h.commitOne(decor);
                decor.getViewTreeObserver().dispatchOnPreDraw();
            }
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("must converge to lp.x=-110 instead of oscillating", -110, lp.x);
            assertEquals("screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29SingleInFlightUnclampedAndCoalescedTailRecoverOrigin() {
        // P1-1 Case 2: inFlight=[40], host 100->150 + commitOne(40), then updateViewLayout(60) + commitOne(60).
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = 40;
            h.popupLists.updateViewLayout(decor, lp);
            h.hostOrigin[0] = 150;
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 60;
            h.popupLists.updateViewLayout(decor, lp);
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=150: 150 + 200 + 120 = 470 -> clamps to 90 (origin=110 -> 130).
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("Case 2 must recover exact origin=150", 90, lp.x);
        } finally {
            h.close();
        }

        // P1-1 Case 3: inFlight=[40, 20], host 100->150 + commitAsync(20), then update(-50) + commitOne(-50).
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            lp.x = 40;
            h2.popupLists.updateViewLayout(decor, lp);
            lp.x = 20;
            h2.popupLists.updateViewLayout(decor, lp);
            h2.hostOrigin[0] = 150;
            h2.commitAsync(); // Coalesces to 20 at screen 170.
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = -50;
            h2.popupLists.updateViewLayout(decor, lp);
            h2.commitOne(decor); // -50 lands at 100 (dx = -70 == -50 - 20).
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=150 -> clamps to 90.
            h2.popupLists.updateViewLayout(decor, lp);
            assertEquals("Case 3 coalesced tail must recover exact origin=150", 90, lp.x);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w1000dp-h800dp-mdpi")
    public void preApi29MaxInFlightOverflowStillRecoversOrigin() {
        // P1-1 Case 4: inFlight=[10, 20] -> host 100->150 -> push 65 updates ending (400, 437) -> host 150->200.
        AsyncWmHarness h = new AsyncWmHarness(1000, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 100, 100, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = 10;
            h.popupLists.updateViewLayout(decor, lp);
            lp.x = 20;
            h.popupLists.updateViewLayout(decor, lp);
            h.hostOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            for (int i = 0; i < 63; i++) {
                h.updateCalls = 0;
                lp.x = 30 + (i % 50) * 3;
                h.popupLists.updateViewLayout(decor, lp);
            }
            h.updateCalls = 0;
            lp.x = 400;
            h.popupLists.updateViewLayout(decor, lp);
            lp.x = 437;
            h.popupLists.updateViewLayout(decor, lp);
            h.queued.get(decor).clear();
            h.queued.get(decor).addLast(new int[]{400, 40});
            h.queued.get(decor).addLast(new int[]{437, 40});
            h.hostOrigin[0] = 200;
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 800; // origin=200, width=100: 200 + 800 + 100 = 1100 -> clamps to 700.
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("Case 4 overflow must recover exact origin=200", 700, lp.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29RepeatedDeltaCommitChainAndPureHostMoveOnePxAway() {
        // P2-1: inFlight=[60, 40, 20], Frame 1 host +20 + commit(60), Frame 2 commit(40), Frame 3 commit(20).
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            for (int next : new int[]{60, 40, 20}) {
                lp.x = next;
                h.popupLists.updateViewLayout(decor, lp);
            }
            h.hostOrigin[0] = 120;
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=120 -> clamps to 120.
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("P2-1 chained equal-delta commits must recover origin=120", 120, lp.x);
        } finally {
            h.close();
        }

        // P2-3: inFlight=[36] + pure host move 100 -> 135 (1px away from 100+36=136, NO commit) must NOT false-pop.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(0, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            lp.x = 36;
            h2.popupLists.updateViewLayout(decor, lp);
            h2.hostOrigin[0] = 135;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=135 -> clamps to 105 (corrupted origin=99 -> 141).
            h2.popupLists.updateViewLayout(decor, lp);
            assertEquals("P2-3 pure host move 1px from inFlight[0] must preserve origin=135", 105, lp.x);
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("P2-3 final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29RealViewRootImplPreLayoutUpdateMergesIntoApplied() {
        // P1-2: Real ViewRootImpl has mWinFrame=(0,0,0,0) before first relayoutWindow(); pre-layout
        // updateViewLayout((120, 60)) merges into mWindowAttributes before first relayout commits (220, 110).
        Context ctx = ControlAppearance.attachedRoot().getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        IBinder subToken = new Binder();
        int[] hostOrigin = {100, 50}, winAttrs = {100, 40};
        boolean[] relaidOut = {false};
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
        WindowManager vrWm = wrapWm(realWm,
                (v, w) -> {
                    if (v instanceof FrameLayout) {
                        winAttrs[0] = w.x;
                        winAttrs[1] = w.y;
                    } else v.layout(0, 0, 0, 0);
                },
                (v, w) -> {
                    if (v instanceof FrameLayout) {
                        winAttrs[0] = w.x;
                        winAttrs[1] = w.y;
                    }
                });
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? vrWm : super.getSystemService(n);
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
        FrameLayout decor = makeMenu(ctx, subToken, fixedRowAdapter(ctx, "Wide", 320, 48, null),
                winAttrs, hostOrigin, relaidOut, null, null);
        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                160, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp.x = 100;
        lp.y = 40;
        try {
            popupLists.addView(decor, lp);
            lp.x = 120;
            lp.y = 60;
            popupLists.updateViewLayout(decor, lp);
            relaidOut[0] = true;
            layoutView(decor, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.onGlobalLayout();
            assertEquals("P1-2 real ViewRootImpl pre-layout merge must calibrate origin=(100,50) -> lp.x=-60",
                    -60, lp.x);
            assertEquals("P1-2 lp.y preserves 60", 60, lp.y);
        } finally {
            realWm.removeView(decor);
            realWm.removeView(panelRoot);
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void dynamicRootGrowthSubmenuResizeAndFollowHostProbePreserveFlipAbove() {
        // P1-3 #3 (L0 grows h0=100->500 -> L0 clamps to 300 -> L1 un-flips), #4 (L1 expands 100->336), and P2-2.
        AsyncWmHarness h = new AsyncWmHarness(1280, 800, 0, 0, false, false);
        try {
            PopupMenu pm = new PopupMenu(h.ctx, h.panelAnchor);
            SubMenu sub = pm.getMenu().addSubMenu(0, 1, 0, "More");
            MenuItem leaf = sub.add("Leaf");
            int[] l0LocY = {500};
            FrameLayout l0 = makeMenu(h.ctx, null, fixedRowAdapter(h.ctx, sub.getItem(), 160, 48, l0LocY),
                    new int[]{40, 500}, null, null, new int[]{40}, l0LocY);
            WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                    160, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp0.x = 40;
            lp0.y = 500;
            h.popupLists.addView(l0, lp0);
            h.added.add(l0);
            h.layoutMenu(l0, 160, 100);

            FrameLayout l1 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) {
                    int[] c = h.committed.get(this);
                    o[0] = c != null ? c[0] : 200;
                    o[1] = c != null ? c[1] : 500;
                }
            };
            ListView lv1 = new ListView(h.ctx);
            lv1.setAdapter(fixedRowAdapter(h.ctx, leaf, 160, 48, null));
            l1.addView(lv1, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                    160, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp1.x = 200;
            lp1.y = 500;
            h.popupLists.addView(l1, lp1);
            h.added.add(l1);
            h.layoutMenu(l1, 160, 100);
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("P1-3 #4 initial constrained h=100 opens top-aligned at 500", 500, lp1.y);

            lp1.height = 336;
            h.layoutMenu(l1, 160, 336);
            h.popupLists.onGlobalLayout();
            assertEquals("P1-3 #4 static L1 height growth 100->336 must flip above Row 0 (548-336=212)", 212, lp1.y);

            lp0.height = 500;
            h.layoutMenu(l0, 160, 500);
            l0LocY[0] = 300;
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("P1-3 #3 L0 clamps up to 300", 300, lp0.y);
            assertEquals("P1-3 #3 L1 un-flips cleanly to Row 0 top (300)", 300, lp1.y);
        } finally {
            h.close();
        }

        // P2-2: followHost read-only probe must NOT poison Track.flipAbove before layoutCascade applies parentShift.
        AsyncWmHarness h2 = new AsyncWmHarness(1280, 800, 0, 0, true, false);
        try {
            PopupMenu pm = new PopupMenu(h2.ctx, h2.panelAnchor);
            SubMenu sub = pm.getMenu().addSubMenu(0, 1, 0, "More");
            MenuItem leaf = sub.add("Leaf");
            int[] l0LocY = {40};
            FrameLayout l0 = makeMenu(h2.ctx, null, fixedRowAdapter(h2.ctx, sub.getItem(), 160, 48, l0LocY),
                    new int[]{40, 40}, null, null, new int[]{40}, l0LocY);
            WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                    160, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp0.x = 40;
            lp0.y = 40;
            h2.popupLists.addView(l0, lp0);
            h2.added.add(l0);
            h2.layoutMenu(l0, 160, 100);
            h2.popupLists.remeasure(h2.panelAnchor);

            // Attach L1 (h=300) at lp1.y=298 while L0 momentarily reads y=550; followHost checks L1 with
            // parentShift=0 (298 == lp1.y) and must NOT poison Track.flipAbove = true!
            l0LocY[0] = 550;
            FrameLayout l1 = new FrameLayout(h2.ctx) {
                @Override public void getLocationOnScreen(int[] o) {
                    int[] c = h2.committed.get(this);
                    o[0] = c != null ? c[0] : 200;
                    o[1] = c != null ? c[1] : 298;
                }
            };
            ListView lv1 = new ListView(h2.ctx);
            lv1.setAdapter(fixedRowAdapter(h2.ctx, leaf, 160, 300, null));
            l1.addView(lv1, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                    160, 300, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp1.x = 200;
            lp1.y = 298;
            h2.popupLists.addView(l1, lp1);
            h2.added.add(l1);
            layoutView(l1, 160, 300);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            l1.getViewTreeObserver().dispatchOnPreDraw();
            l0LocY[0] = 40;
            h2.popupLists.onGlobalLayout();
            assertEquals("P2-2 followHost probe must not poison flipAbove=true (expected 40, not 0)", 40, lp1.y);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void recursiveLayoutCascadeAvoidsDuplicateUpdatingIpcAndResetsFixes() {
        // P3-1: updateViewLayout(l1) triggering L0 recheck must send only 1 manager.updateViewLayout for l1.
        Context ctx = ControlAppearance.attachedRoot().getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        IBinder subToken = new Binder();
        int[] hostOrigin = {100, 50}, l0Pos = {20, 40}, l1Pos = {140, 40}, l1Calls = {0}, l1W = {180};
        boolean[] shiftOnce = {false}, stallL1 = {false};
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
        final View[] refs = new View[2];
        WindowManager wm = wrapWm(realWm,
                (v, w) -> { if (!(v instanceof FrameLayout)) v.layout(0, 0, 0, 0); },
                (v, w) -> {
            if (v == refs[0]) {
                if (shiftOnce[0]) {
                    shiftOnce[0] = false;
                    hostOrigin[0] += 30;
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
        });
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
        FrameLayout l0 = makeMenu(ctx, subToken, fixedRowAdapter(ctx, "A", 120, 48, null),
                l0Pos, hostOrigin, null, null, null);
        BaseAdapter l1Adapter = new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int p) { return "B"; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int w, int h) { setMeasuredDimension(l1W[0], 48); }
                };
            }
        };
        FrameLayout l1 = makeMenu(ctx, subToken, l1Adapter, l1Pos, hostOrigin, null, null, null);
        refs[0] = l0;
        refs[1] = l1;
        WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                120, 80, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp0.x = 20;
        lp0.y = 40;
        WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                180, 80, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp1.x = 140;
        lp1.y = 40;
        try {
            popupLists.addView(l0, lp0);
            popupLists.addView(l1, lp1);
            layoutView(l0, 120, 80);
            layoutView(l1, 180, 80);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            popupLists.remeasure(panelAnchor);
            l1Calls[0] = 0;
            // Change L1's natural width/position by moving hostOrigin before updateViewLayout(l1) so L0 must
            // move to a NEW colX != sentX and shiftOnce fires recheck=true inside layoutCascade(l1, host, 0)!
            hostOrigin[0] = 110;
            shiftOnce[0] = true;
            lp1.x = 150;
            popupLists.updateViewLayout(l1, lp1);
            assertEquals("P3-1 recursive layoutCascade must pass updating so l1 gets 1 IPC, not 2", 1, l1Calls[0]);
            assertTrue("P3-1 l1 fits right edge", hostOrigin[0] + lp1.x + lp1.width <= 360);

            // P3-2: Exhaust fixes=7 via L1 staying 1px off while L0 holds origin=140, then widen L1 so L0 clamps
            // and shifts hostOrigin inside applyLayout (measuring=true) while L1 stays stalled (fixes->8);
            // outer reconcile must reset fixes=0 so the next onGlobalLayout at the new origin still retries L1.
            stallL1[0] = true;
            l1Pos[0] = lp1.x + 1;
            int prevL1Calls = l1Calls[0];
            for (int r = 0; r < 7; r++) popupLists.onGlobalLayout();
            assertEquals("7 off-screen retries increment fixes to 7", prevL1Calls + 7, l1Calls[0]);
            stallL1[0] = false;
            l1W[0] = 190;
            shiftOnce[0] = true;
            popupLists.remeasure(panelAnchor);
            stallL1[0] = true;
            l1Pos[0] = lp1.x + 1;
            int afterShift = l1Calls[0];
            popupLists.onGlobalLayout();
            assertTrue("P3-2 reconcile must reset fixes=0 after applyLayout shifts origin",
                    l1Calls[0] > afterShift);
        } finally {
            realWm.removeView(l1);
            realWm.removeView(l0);
            realWm.removeView(panelRoot);
        }
    }
}
