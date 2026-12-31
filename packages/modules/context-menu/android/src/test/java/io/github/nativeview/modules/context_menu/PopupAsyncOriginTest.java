package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.graphics.PixelFormat;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ListView;

import io.github.nativeview.modules.context_menu.PopupOriginTest.AsyncWmHarness;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** Edge-case Robolectric tests for PopupLists pre-API 29 async WMS queue & preDraw guards. */
@RunWith(RobolectricTestRunner.class)
public final class PopupAsyncOriginTest {
    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29DuplicateValuesInFlightPopFirstMatchOnly() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            // Queue three pipelined updates [40, 0, 40] before any commit lands.
            for (int nextX : new int[]{40, 0, 40}) {
                lp.x = nextX;
                h.popupLists.updateViewLayout(decor, lp);
            }
            // Commit #1 (40) must pop ONLY k=0, leaving [0, 40] in flight.
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("after Commit #1 (40), lp.x stays 40", 40, lp.x);
            // Commit #2 (0) must pop k=0 without corrupting origin from 100 to 60.
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Probe immediately after Commit #2: origin=100 clamps 200 -> 140 (corrupted origin=60 clamps -> 180).
            lp.x = 200;
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("origin must stay 100 after Commit #2 of [40, 0, 40]", 140, lp.x);
            // Drain Commit #3 (40) and Commit #4 (140).
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen right preserves origin=100", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29RootListSwapAfterCommittedChildAndHostMoveUpdatesOrigin() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h.addMenu(20, 40, 120, 180, true);
            FrameLayout l1 = h.addMenu(200, 40, 120, 180, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Host moves 100 -> 200 AFTER L1 committed at 80, then L0 detaches.
            h.hostOrigin[0] = 200;
            h.realWm.removeView(l0);
            h.added.remove(l0);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            assertEquals("promoted committed L1 must discover origin=200 and clamp to -20", -20, lp1.x);
            h.commitAsync();
            int[] p1 = new int[2];
            l1.getLocationOnScreen(p1);
            assertEquals("L1 screen right fits [0, 360]", 360, p1[0] + lp1.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29HostMoveLeftDuringInFlightClampDoesNotMisclassifyCommit() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 360, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initial clamp", -60, lp.x);
            // Host moves left 100 -> 0 while -60 is still in flight (screen moves 200 -> 100, closer to 40 than 200).
            h.hostOrigin[0] = 0;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("must update origin=0 and clamp to 40, not corrupt origin=160/-120", 40, lp.x);
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("Commit #1 (-60) must not overwrite lp.x=40", 40, lp.x);
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen left", 40, pos[0]);
            assertEquals("final screen right", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29InFlightRootDoesNotStarveChildAndRecoversCoalescedRoundTrip() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            // Part 1: Coalesced 0 -> 20 -> 0 round-trip must not wedge inFlight when host then moves +20.
            FrameLayout decor = h.addMenu(0, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = 20;
            h.popupLists.updateViewLayout(decor, lp);
            lp.x = 0;
            h.popupLists.updateViewLayout(decor, lp);
            h.commitAsync(); // Coalesces 20 -> 0 so screen stays at 100.
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Move host +20 (to 120): screen moves to 120, which must NOT be misread as stale inFlight[0]=20.
            h.hostOrigin[0] = 120;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // Now 120 + 200 + 120 = 440 > 360 -> must clamp to 120 (not 140 from stale origin=100).
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("origin must have updated to 120 after coalesced round-trip", 120, lp.x);

            // Part 2: While L0 has an in-flight commit, L1 drift still triggers reconciliation in followHost.
            h.commitAsync();
            FrameLayout l1 = h.addMenu(240, 40, 120, 120, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            h.popupLists.onGlobalLayout();
            h.commitAsync();
            lp.x = 80;
            h.popupLists.updateViewLayout(decor, lp); // Puts L0 in flight.
            int beforeL1 = lp1.y;
            h.committed.get(l1)[1] = beforeL1 + 30; // L1 drifts vertically while L0 is in flight.
            int callsBefore = h.updateCalls;
            l1.getViewTreeObserver().dispatchOnPreDraw();
            assertTrue("followHost must still reconcile L1 while L0 is in flight", h.updateCalls > callsBefore);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29OverEightInFlightAndPartialPreLayoutCommitPreserveOrigin() {
        // Part 1: > 8 pipelined in-flight commits must not evict early entries.
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(10, 40, 100, 100, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            int[] xs = {20, 30, 40, 50, 60, 70, 80, 90, 100, 110};
            for (int x : xs) {
                lp.x = x;
                h.popupLists.updateViewLayout(decor, lp);
            }
            for (int i = 0; i < xs.length; i++) {
                h.commitOne(decor);
                decor.getViewTreeObserver().dispatchOnPreDraw();
                assertEquals("after commit #" + (i + 1) + " lp.x stays 110", 110, lp.x);
            }
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen left preserves origin=100", 210, pos[0]);
        } finally {
            h.close();
        }

        // Part 2: Multiple pre-layout updates (100 -> 120 -> 150) where ONLY Commit #1 (120) landed before layout.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(100, 40, 160, 360, false);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            lp.x = 120;
            h2.popupLists.updateViewLayout(decor, lp);
            lp.x = 150;
            h2.popupLists.updateViewLayout(decor, lp);
            h2.commitOne(decor); // Only 120 landed on screen (220); 150 is still in flight.
            h2.layoutMenu(decor, 160, 120);
            h2.popupLists.onGlobalLayout();
            assertEquals("partial pre-layout commit (120) must calibrate origin=100 -> lp.x=-60", -60, lp.x);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void followHostSkipsUnlaidOutChildWithoutCachingAlignedRow() {
        AsyncWmHarness h = new AsyncWmHarness(1280, 800, 0, 0, false, false);
        try {
            FrameLayout l0 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] out) { out[0] = 40; out[1] = 40; }
            };
            ListView lv0 = new ListView(h.ctx) {
                @Override public void getLocationOnScreen(int[] out) { out[0] = 40; out[1] = 40; }
            };
            lv0.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 3; }
                @Override public Object getItem(int pos) { return "Row " + pos; }
                @Override public long getItemId(int pos) { return pos; }
                @Override public View getView(int pos, View cv, ViewGroup parent) {
                    return new View(h.ctx) {
                        @Override protected void onMeasure(int wSpec, int hSpec) { setMeasuredDimension(160, 48); }
                        @Override public void getLocationOnScreen(int[] out) { out[0] = 40; out[1] = 40 + pos * 48; }
                    };
                }
            });
            l0.addView(lv0, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                    160, 144, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp0.x = 40;
            lp0.y = 40;
            h.popupLists.addView(l0, lp0);
            h.added.add(l0);
            h.layoutMenu(l0, 160, 144);
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("L0 rows laid out", 3, lv0.getChildCount());

            // Attach L1 while not laid out yet at y=0 (near Row 0), dispatch preDraw, then position at Row 2 (y=136) and lay out.
            boolean[] l1LaidOut = {false};
            FrameLayout l1 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] out) {
                    int[] pos = h.committed.get(this);
                    out[0] = pos != null ? pos[0] : 0;
                    out[1] = pos != null ? pos[1] : 0;
                }
            };
            ListView lv1 = new ListView(h.ctx) {
                @Override public boolean isLaidOut() { return l1LaidOut[0]; }
            };
            lv1.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 1; }
                @Override public Object getItem(int pos) { return "Child"; }
                @Override public long getItemId(int pos) { return pos; }
                @Override public View getView(int pos, View cv, ViewGroup parent) {
                    return new View(h.ctx) {
                        @Override protected void onMeasure(int wSpec, int hSpec) { setMeasuredDimension(160, 48); }
                    };
                }
            });
            l1.addView(lv1, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                    160, 96, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp1.x = 200;
            lp1.y = 0;
            h.popupLists.addView(l1, lp1);
            h.added.add(l1);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            assertEquals("L1 attached", 2, h.popupLists.lists.size());
            assertFalse("L1 not laid out yet", h.popupLists.lists.get(1).isLaidOut());
            l0.getViewTreeObserver().dispatchOnPreDraw();
            lp1.y = 136;
            h.committed.put(l1, new int[]{200, 136});
            l1LaidOut[0] = true;
            h.layoutMenu(l1, 160, 96);
            h.popupLists.onGlobalLayout();
            assertEquals("unlaid-out preDraw must not poison alignedOwners to Row 0", 136, lp1.y);
        } finally {
            h.close();
        }
    }
}
