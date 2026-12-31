package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.graphics.PixelFormat;
import android.os.Looper;
import android.view.MenuItem;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ListView;
import android.widget.PopupMenu;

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
            // Part 1: Coalesced 0 -> 20 -> 0 round-trip must recover cleanly when host moves +50 (to 150).
            FrameLayout decor = h.addMenu(0, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = 20;
            h.popupLists.updateViewLayout(decor, lp);
            lp.x = 0;
            h.popupLists.updateViewLayout(decor, lp);
            h.commitAsync(); // Coalesces 20 -> 0 so screen stays at 100.
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.hostOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // With origin=150: 150 + 200 + 120 = 470 > 360 -> clamps to 90.
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("origin must update to 150 after coalesced round-trip", 90, lp.x);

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

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29NonCoalescedRoundTripsSurviveSameFramePreDraw() {
        // P1-1: probeA1a (60->20->60), probeA1b (0->20->0), probeA6b (100->120->150->100) with same-frame preDraw.
        int[][] sequences = {{60, 20, 60}, {0, 20, 0}, {100, 120, 150, 100}};
        for (int[] seq : sequences) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            try {
                FrameLayout decor = h.addMenu(seq[0], 40, 120, 120, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h.popupLists.remeasure(h.panelAnchor);
                for (int i = 1; i < seq.length; i++) {
                    lp.x = seq[i];
                    h.popupLists.updateViewLayout(decor, lp);
                }
                // Same-frame preDraw BEFORE Commit #1 must NOT wipe inFlight!
                decor.getViewTreeObserver().dispatchOnPreDraw();
                for (int i = 1; i < seq.length; i++) {
                    h.commitOne(decor);
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                    // Verify origin is still 100 via clamp probe right after Commit #1 (seq[1]).
                    if (i == 1) {
                        int saved = lp.x;
                        lp.x = 200; // origin=100 -> clamps to 140; corrupted origin shifts clamp off 140.
                        h.popupLists.updateViewLayout(decor, lp);
                        assertEquals("seq start=" + seq[0] + " origin corrupted after Commit #1", 140, lp.x);
                        lp.x = saved;
                        h.popupLists.updateViewLayout(decor, lp);
                    }
                }
                h.commitAsync();
                decor.getViewTreeObserver().dispatchOnPreDraw();
                int[] pos = new int[2];
                decor.getLocationOnScreen(pos);
                assertEquals("seq start=" + seq[0] + " final screen x", 100 + seq[0], pos[0]);
            } finally {
                h.close();
            }
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29HostMoveBeforeSyncAndAsyncUpdateViewLayoutRecoversOrigin() {
        // P1-2: probeA2 (sync) and probeA3 (async) host move 100 -> 150 immediately before updateViewLayout(L0).
        for (boolean async : new boolean[]{false, true}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, async, true);
            try {
                FrameLayout decor = h.addMenu(100, 40, 160, 360, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h.popupLists.remeasure(h.panelAnchor);
                assertEquals("initial clamp", -60, lp.x);
                h.hostOrigin[0] = 150;
                lp.x = 100;
                h.popupLists.updateViewLayout(decor, lp);
                assertEquals("async=" + async + " must discover origin=150 during updateViewLayout", -110, lp.x);
                if (async) {
                    h.commitOne(decor);
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                    h.commitOne(decor);
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                }
                int[] pos = new int[2];
                decor.getLocationOnScreen(pos);
                assertEquals("async=" + async + " final screen right", 360, pos[0] + lp.width);
            } finally {
                h.close();
            }
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29SimultaneousHostMoveAndCommitConvergesWithoutOscillation() {
        // P1-3 probeA4a: 90px host move + Commit #1 (-20) simultaneously, followed by Commit #2 (-30).
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = -20;
            h.popupLists.updateViewLayout(decor, lp);
            lp.x = -30;
            h.popupLists.updateViewLayout(decor, lp);
            // Simultaneous host move 100 -> 190 + Commit #1 (-20) -> screen 170.
            h.hostOrigin[0] = 190;
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Commit #2 (-30) lands at screen 160 (dx = -10 == (-30) - (-20)): must recover exact origin=190!
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitAsync();
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // With origin=190: 190 + 200 + 120 = 510 -> clamps to 50.
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("probeA4a must recover exact origin=190", 50, lp.x);
        } finally {
            h.close();
        }

        // P1-3 probeA4b: 1px host jitter (100 -> 101) + Commit #1 (40) simultaneously -> screen 141.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            lp.x = 40;
            h2.popupLists.updateViewLayout(decor, lp);
            h2.hostOrigin[0] = 101;
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // Follow-up update lands at 101 + 199 = 300 -> Tier 2 recovers exact origin=101 -> clamps 139.
            h2.popupLists.updateViewLayout(decor, lp);
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("probeA4b must recover exact origin=101 cleanly via Tier 2", 139, lp.x);
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("probeA4b final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29ChildListPromotionHandlesAllPendingAndDirectUpdatePaths() {
        // P2-1 probeA5a..d: 2 uncommitted updates, Commit #1 before detach, uncommitted + host move, direct L1 update.
        // probeA5a & probeA5b: L1 gets two distinct uncommitted updates (200 -> 140 -> 120 via L0 shifts, plus direct
        // updateViewLayout(l1, lp1) for probeA5d); test with 0 commits (5a) and 1 commit (5b) before L0 detaches.
        for (int commitsBeforeDetach : new int[]{0, 1}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            try {
                FrameLayout l0 = h.addMenu(20, 40, 120, 120, true);
                FrameLayout l1 = h.addMenu(200, 40, 120, 120, true);
                WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
                WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
                h.popupLists.remeasure(h.panelAnchor); // L0=20, L1 -> 140
                lp0.x = 0;
                h.popupLists.updateViewLayout(l0, lp0); // L0=0, L1 -> 120
                lp1.y = 60;
                h.popupLists.updateViewLayout(l1, lp1); // Direct L1 update (probeA5d)
                for (int c = 0; c < commitsBeforeDetach; c++) {
                    h.commitOne(l1);
                    l1.getViewTreeObserver().dispatchOnPreDraw();
                }
                h.realWm.removeView(l0);
                h.added.remove(l0);
                shadowOf(Looper.getMainLooper()).runToEndOfTasks();
                while (h.queued.containsKey(l1) && !h.queued.get(l1).isEmpty()) {
                    h.commitOne(l1);
                    l1.getViewTreeObserver().dispatchOnPreDraw();
                }
                lp1.x = 200; // With origin=100, width=120: 100+200+120=420 -> clamps to 140.
                h.popupLists.updateViewLayout(l1, lp1);
                assertEquals("commitsBeforeDetach=" + commitsBeforeDetach + " must keep origin=100", 140, lp1.x);
            } finally {
                h.close();
            }
        }

        // probeA5c: uncommitted L1 update (200 -> 80) + host moves 100 -> 150 before L0 detaches.
        AsyncWmHarness h3 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout l0 = h3.addMenu(20, 40, 120, 180, true);
            FrameLayout l1 = h3.addMenu(200, 40, 120, 180, true);
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            h3.popupLists.remeasure(h3.panelAnchor); // L1 queued at 80 (still on screen at 300).
            h3.hostOrigin[0] = 150; // L1 now at 350 while 80 is still in flight.
            h3.realWm.removeView(l0);
            h3.added.remove(l0);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            assertEquals("probeA5c must discover origin=150 and clamp L1 to 30", 30, lp1.x);
            h3.commitOne(l1);
            l1.getViewTreeObserver().dispatchOnPreDraw();
            h3.commitOne(l1);
            l1.getViewTreeObserver().dispatchOnPreDraw();
            int[] p1 = new int[2];
            l1.getLocationOnScreen(p1);
            assertEquals("probeA5c final screen right", 360, p1[0] + lp1.width);
        } finally {
            h3.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29HostMoveBeforeFirstLayoutWithInFlightPreLayoutUpdate() {
        // P2-2 probeA6a: pre-layout 100 -> 120 stays in flight while host moves 100 -> 150 before first layout.
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 360, false);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            lp.x = 120;
            h.popupLists.updateViewLayout(decor, lp);
            h.hostOrigin[0] = 150; // Screen moves 200 -> 250 while 120 is still uncommitted!
            h.layoutMenu(decor, 160, 120);
            h.popupLists.onGlobalLayout();
            assertEquals("probeA6a must calibrate origin=150 -> lp.x=-110 (not origin=130 -> -90)", -110, lp.x);
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("probeA6a final screen right", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void scrollOnePixelAcrossFlipBoundaryAndHiddenParentClamp() {
        // P1-4 (Robolectric 500 -> 501 1px scroll) + P3-2 (hidden parent still clamps inside frame).
        AsyncWmHarness h = new AsyncWmHarness(1280, 800, 0, 0, false, false);
        try {
            PopupMenu pm = new PopupMenu(h.ctx, h.panelAnchor);
            MenuItem row0 = pm.getMenu().add(0, 1, 0, "Top");
            SubMenu sub = pm.getMenu().addSubMenu(0, 2, 0, "Branch");
            MenuItem leaf = sub.add("Leaf");
            int[] rowY = {500};
            boolean[] hideParent = {false};
            FrameLayout l0 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] out) { out[0] = 40; out[1] = 100; }
            };
            ListView lv0 = new ListView(h.ctx) {
                @Override public void getLocationOnScreen(int[] out) { out[0] = 40; out[1] = 100; }
            };
            BaseAdapter a0 = new BaseAdapter() {
                @Override public int getCount() { return hideParent[0] ? 1 : 2; }
                @Override public Object getItem(int pos) { return pos == 0 ? row0 : sub.getItem(); }
                @Override public long getItemId(int pos) { return pos; }
                @Override public View getView(int pos, View cv, ViewGroup p) {
                    return new View(h.ctx) {
                        @Override protected void onMeasure(int wSpec, int hSpec) { setMeasuredDimension(160, 48); }
                        @Override public void getLocationOnScreen(int[] out) {
                            out[0] = 40;
                            out[1] = pos == 0 ? 100 : rowY[0];
                        }
                    };
                }
            };
            lv0.setAdapter(a0);
            l0.addView(lv0, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                    160, 600, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp0.x = 40;
            lp0.y = 100;
            h.popupLists.addView(l0, lp0);
            h.added.add(l0);
            h.layoutMenu(l0, 160, 600);

            FrameLayout l1 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] out) {
                    int[] p = h.committed.get(this);
                    out[0] = p != null ? p[0] : 200;
                    out[1] = p != null ? p[1] : 500;
                }
            };
            ListView lv1 = new ListView(h.ctx);
            lv1.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 1; }
                @Override public Object getItem(int pos) { return leaf; }
                @Override public long getItemId(int pos) { return pos; }
                @Override public View getView(int pos, View cv, ViewGroup p) {
                    return new View(h.ctx) {
                        @Override protected void onMeasure(int wSpec, int hSpec) { setMeasuredDimension(160, 300); }
                    };
                }
            });
            l1.addView(lv1, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                    160, 300, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp1.x = 200;
            lp1.y = 500;
            h.popupLists.addView(l1, lp1);
            h.added.add(l1);
            h.layoutMenu(l1, 160, 300);
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initial top-aligned at y=500 (500+300=800)", 500, lp1.y);

            // 1px scroll (500 -> 501) must clamp smoothly to 500, NOT jump -251px to 249!
            rowY[0] = 501;
            h.popupLists.onGlobalLayout();
            assertEquals("1px scroll across frame.bottom-h must not flip -251px", 500, lp1.y);

            // P3-2: Hide parent MenuItem (rowIdx == -1) while lp1.y is pushed off-screen -> still clamps inside [0..500].
            hideParent[0] = true;
            a0.notifyDataSetChanged();
            lp1.y = 650;
            h.popupLists.onGlobalLayout();
            assertEquals("hidden parent must still clamp L1 inside [frame.top, frame.bottom - h]", 500, lp1.y);
        } finally {
            h.close();
        }
    }
}
