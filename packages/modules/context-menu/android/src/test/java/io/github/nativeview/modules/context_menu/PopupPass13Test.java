package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;

import android.content.Context;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.Looper;
import android.view.Gravity;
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
import static org.robolectric.Shadows.shadowOf;

/** Pass 13 adversarial regressions: observational hostOrigin, pendingMask, FIFO matchK, and sync parentShift. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass13Test {
    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29AsyncPanelUpdateSelfMoveDoesNotCorruptOrigin() {
        // P1-1: Async panel.update() mutates panelLp.x on the main thread before WMS moves panelRoot on screen.
        // Test right self-move, left self-move, and empty-inFlight self-move + subsequent real Dialog move.
        int[] selfDeltas = {50, -40};
        for (int delta : selfDeltas) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            h.panelLags = true;
            try {
                FrameLayout decor = h.addMenu(100, 40, 160, 320, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                WindowManager.LayoutParams plp = (WindowManager.LayoutParams) h.panelRoot.getLayoutParams();
                plp.x = 50;
                h.popupLists.remeasure(h.panelAnchor);
                assertEquals("initial clamp", -60, lp.x);
                // Frame 1: panel.update() mutates plp.x before WMS commits panelRoot's new screen location.
                plp.x += delta;
                h.panelOrigin[0] -= delta; // Keep panelRoot screen position unchanged until Frame 2!
                decor.getViewTreeObserver().dispatchOnPreDraw();
                // Frame 2: WMS commits panelRoot's self-move (panelRoot moves by delta, Dialog hostOrigin stays 100!).
                h.panelOrigin[0] += delta;
                decor.getViewTreeObserver().dispatchOnPreDraw();
                assertEquals("delta=" + delta + " panel self-move must NOT shift lp.x off -60", -60, lp.x);
                h.commitAsync();
                decor.getViewTreeObserver().dispatchOnPreDraw();
                lp.x = 200; // Probe origin=100, width=320: 100 + 200 + 320 = 620 -> clamps to -60.
                h.popupLists.updateViewLayout(decor, lp);
                assertEquals("delta=" + delta + " origin must stay 100 after panel self-move", -60, lp.x);
            } finally {
                h.close();
            }
        }

        // Part 3: Empty-inFlight async panel self-move + subsequent real Dialog move 100 -> 140.
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.panelLags = true;
        try {
            FrameLayout decor = h.addMenu(20, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            WindowManager.LayoutParams plp = (WindowManager.LayoutParams) h.panelRoot.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor); // inFlight empty, trackedHost calibrated.
            plp.x = 50; // Async panel self-move right (screen still 100 until Frame 2).
            h.panelOrigin[0] = 50; // 50 + 50 == 100 (uncommitted!).
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Frame 2: WMS commits panelRoot's self-move (screen moves 100 -> 150 while Dialog stays at 100).
            h.panelOrigin[0] = 100; // 100 + 50 == 150!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Confirm origin is still 100, then test real Dialog move 100 -> 140 + simultaneous commit.
            lp.x = 180; // origin=100 -> clamps to 140 (corrupted origin=150 -> clamps to 90!).
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("empty-inFlight self-move must preserve origin=100", 140, lp.x);
            h.hostOrigin[0] = 140;
            h.panelOrigin[0] = 140;
            h.commitOne(decor); // 140 lands at 280 simultaneously with Dialog 100 -> 140.
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("re-calibrated panelRoot must track subsequent Dialog move to 140 -> lp.x=100", 100, lp.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29EarlyLatePanelRootAndAnchorlessEqualDeltaChainConverge() {
        // P1-2 Case 1 (Ordering c): panelRoot moves 1 frame BEFORE popup + simultaneous clamped commit (-60).
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h1.panelLags = true;
        try {
            FrameLayout decor = h1.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h1.popupLists.remeasure(h1.panelAnchor);
            assertEquals("initial clamp", -60, lp.x);
            // Frame 1: panelRoot moves 100 -> 150 early; decor still at 200.
            h1.panelOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("frame 1 early panelRoot must not corrupt lp.x", -60, lp.x);
            // Frame 2: decor moves + commits -60 -> screen 90.
            h1.hostOrigin[0] = 150;
            h1.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("frame 2 must resolve via Tier 1b and clamp to -110 immediately", -110, lp.x);
            h1.commitAsync();
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h1.close();
        }

        // P1-2 Case 2: anchor == null single in-flight clamped simultaneous move must break period-2 cycle & converge!
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.onGlobalLayout(); // anchor stays null!
            assertEquals("initial clamp", -60, lp.x);
            h2.hostOrigin[0] = 150;
            for (int f = 0; f < 10; f++) {
                h2.commitOne(decor);
                decor.getViewTreeObserver().dispatchOnPreDraw();
            }
            assertEquals("anchor==null period-2 cycle must break and converge to -110", -110, lp.x);
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("anchor==null final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h2.close();
        }

        // P1-2 Case 3: Equal-delta non-reactive chains [60, 40, 20] and [60, 40, 20, 0] with anchor == null!
        int[][] chains = {{60, 40, 20}, {60, 40, 20, 0}};
        for (int[] chain : chains) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            try {
                FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h.popupLists.onGlobalLayout(); // anchor remains null!
                for (int next : chain) {
                    lp.x = next;
                    h.popupLists.updateViewLayout(decor, lp);
                }
                h.hostOrigin[0] = 120;
                for (int i = 0; i < chain.length; i++) {
                    h.commitOne(decor);
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                }
                lp.x = 200; // origin=120, width=120 -> clamps to 120.
                h.popupLists.updateViewLayout(decor, lp);
                assertEquals("anchor==null chain len=" + chain.length + " must recover exact origin=120", 120, lp.x);
            } finally {
                h.close();
            }
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29HostOffsetCalibratesOnlyAfterFinalizedOrigin() {
        // P1-3 Case 1: app -> fallback transition must calibrate hostOffset AFTER computing origin=140 (not stale 120).
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h1.addMenu(70, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            FrameLayout appRoot = new FrameLayout(h1.ctx) {
                @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
                @Override public void getLocationOnScreen(int[] o) { o[0] = 120; o[1] = 50; }
            };
            View appAnchor = new View(h1.ctx);
            appRoot.addView(appAnchor, new FrameLayout.LayoutParams(48, 48));
            h1.realWm.addView(appRoot, new WindowManager.LayoutParams(
                    360, 800, WindowManager.LayoutParams.TYPE_APPLICATION, 0, PixelFormat.TRANSLUCENT));
            h1.added.add(appRoot);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            h1.popupLists.remeasure(appAnchor); // origin = 120, trackedHost = null.
            h1.hostOrigin[0] = 140;
            h1.popupLists.remeasure(h1.panelAnchor); // Must finalize origin=140 THEN calibrate hostOffset=0!
            lp.x = 40;
            h1.popupLists.updateViewLayout(decor, lp);
            // Simultaneous Dialog move 140 -> 180 + commit(40): hostCand must be 180 (not 160 from stale -20 offset!).
            h1.hostOrigin[0] = 180;
            h1.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=180 -> clamps to 60 (stale offset -> 80).
            h1.popupLists.updateViewLayout(decor, lp);
            assertEquals("P1-3 Case 1 app->fallback must calibrate hostOffset=0 -> lp.x=60", 60, lp.x);
        } finally {
            h1.close();
        }

        // P1-3 Case 2: anchor==null at origin=100 -> host moves 150 -> remeasure(panelAnchor) -> must calibrate 0.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(70, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.onGlobalLayout(); // anchor == null, origin = 100.
            h2.hostOrigin[0] = 150;
            h2.popupLists.remeasure(h2.panelAnchor); // Must finalize origin=150 THEN calibrate hostOffset=0!
            lp.x = 30;
            h2.popupLists.updateViewLayout(decor, lp);
            h2.hostOrigin[0] = 190;
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=190 -> clamps to 50 (stale offset -> 100).
            h2.popupLists.updateViewLayout(decor, lp);
            assertEquals("P1-3 Case 2 anchor==null->remeasure must calibrate hostOffset=0 -> lp.x=50", 50, lp.x);
        } finally {
            h2.close();
        }

        // P1-3 Case 3: hostRoot resize + Dialog move simultaneously while inFlight=[-60] must not calibrate mid-flight.
        AsyncWmHarness h3 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h3.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h3.popupLists.remeasure(h3.panelAnchor); // clamps -60, trackedHost calibrated.
            h3.panelRoot.measure(View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY));
            h3.panelRoot.layout(0, 0, 200, 100);
            h3.hostOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("clamps for hostOrigin=150", -110, lp.x);
            h3.commitAsync(); // Drains inFlight -> now calibrateHost() binds clean hostOffset=0 at 150!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Next Dialog move 150 -> 180 + commit must use exact offset 0!
            lp.x = 100;
            h3.popupLists.updateViewLayout(decor, lp);
            h3.hostOrigin[0] = 180;
            h3.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-3 Case 3 post-drain host tracking must clamp to -140", -140, lp.x);
        } finally {
            h3.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29OneFrameEarlyPanelRootNeverFalsePopsInFlight() {
        // P1-4: origin=100, applied=100, inFlight=[60] (loc=200). Frame 1 panelRoot moves 100->140 early
        // (140 + 60 == 200 trap!) while decor stays at 200 -> must NOT false-pop 60!
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.panelLags = true;
        try {
            FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = 60;
            h.popupLists.updateViewLayout(decor, lp);
            // Frame 1: panelRoot arrives at 140 1 frame before decor moves.
            h.panelOrigin[0] = 140;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Frame 2: decor catches up to 140 + 100 = 240 (pure host move, 60 still in flight!).
            h.hostOrigin[0] = 140;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Probe right after Frame 2 BEFORE Commit #1: false-pop on Frame 1 corrupted origin to 180!
            lp.x = 200; // origin=140 -> clamps to 100 (corrupted origin=180 -> clamps to 60!).
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("P1-4 Frame 2 after 1-frame-early panelRoot must have origin=140 -> lp.x=100", 100, lp.x);
            // Frame 3: 60 commits at 140 + 60 = 200 -> Tier 1a pops cleanly!
            h.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitOne(decor); // 100 commits at 240.
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("P1-4 final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29EarliestFifoDuplicateDeltaPreservedReactiveMaskAndGravityChange() {
        // P2-1: inFlight=[10, 40, 10, 40] with anchor==null; Frame 1 host+50 + commit(10) -> loc=160;
        // Frame 2 commit(40) -> dx=+30 matches k=1 and k=3 (both 40): must pop earliest k=1, keeping [10, 40]!
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h1.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h1.popupLists.onGlobalLayout(); // anchor == null.
            for (int next : new int[]{10, 40, 10, 40}) {
                lp.x = next;
                h1.popupLists.updateViewLayout(decor, lp);
            }
            h1.hostOrigin[0] = 150;
            h1.commitOne(decor); // 10 at 160
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h1.commitOne(decor); // 40 at 190 -> pops k=1, leaving [10, 40]!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h1.commitOne(decor); // 10 at 160 -> Tier 1a pops cleanly (would corrupt origin=120 if k=3 was popped!).
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // Probe right after Commit #3: origin=150 -> clamps to 90 (corrupted origin=120 -> 120!).
            h1.popupLists.updateViewLayout(decor, lp);
            assertEquals("P2-1 earliest FIFO matchK must preserve [10, 40] -> origin=150", 90, lp.x);
        } finally {
            h1.close();
        }

        // P2-2: 1-frame-late panelRoot catch-up must NOT set pendingLocX=MIN_VALUE or wipe reactiveMask!
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h2.panelLags = true;
        try {
            FrameLayout decor = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor); // inFlight=[-60]
            h2.hostOrigin[0] = 150; // Frame 1 lag -> inFlight=[-60, -110] with reactiveMask=0b10
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h2.panelOrigin[0] = 150; // Frame 2 catch-up -> must keep pendingLocX=250 AND reactiveMask=0b10!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Frame 3..4: panelRoot lags again while host moves +10 then -50 (dx=-50 == (-110)-(-60)!).
            // If Frame 2 wiped reactiveMask, -110 false-pops on Frame 4 and corrupts lp.x to -280!
            h2.hostOrigin[0] = 160;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h2.hostOrigin[0] = 110;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-2 preserved reactiveMask & pendingLocX must keep lp.x=-70", -70, lp.x);
            h2.commitAsync();
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("P2-2 screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h2.close();
        }

        // P2-3: Changing panelRoot LayoutParams.gravity (while x, y, width, height unchanged) invalidates host tracking.
        AsyncWmHarness h3 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h3.panelLags = true;
        try {
            FrameLayout decor = h3.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            WindowManager.LayoutParams plp = (WindowManager.LayoutParams) h3.panelRoot.getLayoutParams();
            plp.gravity = Gravity.TOP | Gravity.LEFT;
            h3.popupLists.remeasure(h3.panelAnchor);
            lp.x = -140; // Queue -140 (screen still 200; 340 + (-140) == 200 trap!).
            h3.popupLists.updateViewLayout(decor, lp);
            // Frame 1: gravity flips to RIGHT (x, y, width, height all unchanged!) before WMS moves panelRoot.
            plp.gravity = Gravity.TOP | Gravity.RIGHT;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Frame 2: WMS commits gravity flip (+240px on screen) while Dialog hostOrigin stays 100.
            h3.panelOrigin[0] = 340;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=100, width=120 -> clamps to 140 (false-pop of -140 corrupts origin=340 -> -100!).
            h3.popupLists.updateViewLayout(decor, lp);
            assertEquals("P2-3 gravity change must preserve origin=100 -> lp.x=140", 140, lp.x);
        } finally {
            h3.close();
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void fourLevelCascadeSyncAndAsyncL1GrowShrinkKeepsL3Aligned() {
        // P2-4: 4-level cascade L0(y=520,h=48) -> L1(y=520,h=64->400->64) -> L2(h=48) -> L3(h=48)
        // must NOT double-subtract parentShift under sync WM (async=false) AND must stay aligned under async=true!
        for (boolean async : new boolean[]{false, true}) {
            AsyncWmHarness h = new AsyncWmHarness(1280, 800, 0, 0, async, false);
            try {
                PopupMenu pm = new PopupMenu(h.ctx, h.panelAnchor);
                SubMenu s1 = pm.getMenu().addSubMenu(0, 1, 0, "L1");
                SubMenu s2 = s1.addSubMenu(0, 2, 0, "L2");
                SubMenu s3 = s2.addSubMenu(0, 3, 0, "L3");
                MenuItem leaf = s3.add("Leaf");
                Object[] items = {s1.getItem(), s2.getItem(), s3.getItem(), leaf};
                int[] initH = {48, 64, 48, 48};
                FrameLayout[] decors = new FrameLayout[4];
                WindowManager.LayoutParams[] lps = new WindowManager.LayoutParams[4];
                for (int i = 0; i < 4; i++) {
                    final int x0 = 40 + i * 160;
                    FrameLayout d = new FrameLayout(h.ctx) {
                        @Override public void getLocationOnScreen(int[] o) {
                            int[] c = h.committed.get(this);
                            o[0] = c != null ? c[0] : x0;
                            o[1] = c != null ? c[1] : 520;
                        }
                    };
                    ListView lv = new ListView(h.ctx) {
                        @Override public void getLocationOnScreen(int[] o) { d.getLocationOnScreen(o); }
                    };
                    lv.setAdapter(singleRow(h.ctx, items[i], 160, 48, d));
                    d.addView(lv, new FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
                    WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                            160, initH[i], WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL,
                            0, PixelFormat.TRANSLUCENT);
                    lp.x = x0;
                    lp.y = 520;
                    h.popupLists.addView(d, lp);
                    h.added.add(d);
                    h.layoutMenu(d, 160, initH[i]);
                    decors[i] = d;
                    lps[i] = lp;
                }
                h.popupLists.remeasure(h.panelAnchor);
                if (async) h.commitAsync();
                assertEquals("async=" + async + " initial L3 at 520", 520, lps[3].y);

                // Grow L1 64 -> 400 (single onGlobalLayout pass!): L1 flips to 168, L2 and L3 must BOTH align at 168!
                lps[1].height = 400;
                decors[1].measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                        View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY));
                decors[1].layout(0, 0, 160, 400);
                h.popupLists.onGlobalLayout();
                if (async) h.commitAsync();
                assertEquals("async=" + async + " grown L1 at 168", 168, lps[1].y);
                assertEquals("async=" + async + " L2 aligned at 168 (no double parentShift)", 168, lps[2].y);
                assertEquals("async=" + async + " L3 aligned at 168 (no double parentShift)", 168, lps[3].y);

                // Shrink L1 400 -> 64 (single onGlobalLayout pass!): L1 un-flips to 520, L2 and L3 return to 520!
                lps[1].height = 64;
                decors[1].measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                        View.MeasureSpec.makeMeasureSpec(64, View.MeasureSpec.EXACTLY));
                decors[1].layout(0, 0, 160, 64);
                h.popupLists.onGlobalLayout();
                if (async) h.commitAsync();
                assertEquals("async=" + async + " shrunk L1 back at 520", 520, lps[1].y);
                assertEquals("async=" + async + " L2 back at 520", 520, lps[2].y);
                assertEquals("async=" + async + " L3 back at 520", 520, lps[3].y);
            } finally {
                h.close();
            }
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
