package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.PixelFormat;
import android.graphics.Rect;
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

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;

/** Robolectric unit tests for PopupLists pre-API 29 async WMS origin tracking and RTL relayouts. */
@RunWith(RobolectricTestRunner.class)
public final class PopupOriginTest {
    private static final class AsyncWmHarness {
        final Context ctx;
        final WindowManager realWm;
        final FrameLayout panelRoot;
        final View panelAnchor;
        final int[] hostOrigin;
        final boolean async;
        final Map<View, int[]> committed = new IdentityHashMap<>();
        final Map<View, int[]> queued = new IdentityHashMap<>();
        final List<View> added = new ArrayList<>();
        final PopupLists popupLists;
        int updateCalls;

        AsyncWmHarness(int frameW, int frameH, int originX, int originY, boolean async, boolean subWindowAnchor) {
            FrameLayout activityRoot = ControlAppearance.attachedRoot();
            this.ctx = activityRoot.getContext();
            this.realWm = ctx.getSystemService(WindowManager.class);
            this.hostOrigin = new int[]{originX, originY};
            this.async = async;
            this.panelRoot = new FrameLayout(ctx) {
                @Override public void getWindowVisibleDisplayFrame(Rect outRect) {
                    outRect.set(0, 0, frameW, frameH);
                }
            };
            this.panelAnchor = new View(ctx);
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
                @Override public void removeView(View view) { realWm.removeView(view); }
                @Override public void removeViewImmediate(View view) { realWm.removeViewImmediate(view); }
                @Override public void addView(View view, ViewGroup.LayoutParams params) {
                    WindowManager.LayoutParams w = (WindowManager.LayoutParams) params;
                    committed.put(view, new int[]{w.x, w.y});
                    realWm.addView(view, params);
                }
                @Override public void updateViewLayout(View view, ViewGroup.LayoutParams params) {
                    if (++updateCalls > 20) {
                        throw new AssertionError("updateViewLayout oscillated > 20 times");
                    }
                    WindowManager.LayoutParams w = (WindowManager.LayoutParams) params;
                    if (async) {
                        queued.put(view, new int[]{w.x, w.y});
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
            this.popupLists = new PopupLists(wmCtx);
        }

        FrameLayout addMenu(int initX, int initY, int initW, int rowW, boolean layOut) {
            FrameLayout decor = new FrameLayout(ctx) {
                @Override public void getLocationOnScreen(int[] out) {
                    int[] pos = committed.get(this);
                    out[0] = hostOrigin[0] + (pos != null ? pos[0] : 0);
                    out[1] = hostOrigin[1] + (pos != null ? pos[1] : 0);
                }
                @Override public void getWindowVisibleDisplayFrame(Rect outRect) {
                    outRect.set(-100000, -100000, 100000, 100000);
                }
            };
            ListView list = new ListView(ctx);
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
            for (Map.Entry<View, int[]> e : queued.entrySet()) {
                committed.put(e.getKey(), e.getValue());
            }
            queued.clear();
        }

        void close() {
            for (int i = added.size() - 1; i >= 0; i--) {
                realWm.removeView(added.get(i));
            }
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
            // Intentionally lay out BEFORE async commit updates loc (the exact P1-2 overflow trigger).
            h.layoutMenu(decor, 160, 120);
            h.popupLists.onGlobalLayout();
            assertTrue("no signed int overflow in lp.x=" + lp.x, lp.x >= -360 && lp.x <= 360);
            h.commitAsync();
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitAsync();
            assertTrue("post-commit lp.x stays bounded: " + lp.x, lp.x >= -360 && lp.x <= 360);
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
}
