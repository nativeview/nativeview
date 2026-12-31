package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.FrameLayout;

import io.github.nativeview.modules.context_menu.PopupOriginTest.AsyncWmHarness;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** Pass 14 regressions: fixed (0,0) originProbe eliminates all single-equation pre-API 29 heuristics. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass14Test {
    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29OriginProbeSurvivesFourMoveWiggleAndAnchorlessMonotonicAndReversalDrags() {
        // P1-1: 4-move pure host wiggle (+50, -50, +50, -50) with panelAnchor AND anchor == null.
        for (boolean bindAnchor : new boolean[]{true, false}) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            try {
                FrameLayout decor = h.addMenu(100, 40, 160, 320, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                if (bindAnchor) h.popupLists.remeasure(h.panelAnchor);
                else h.popupLists.onGlobalLayout();
                assertEquals("initial clamp", -60, lp.x);
                int[] seq = {150, 100, 150, 100};
                int[] exp = {-110, -60, -110, -60};
                for (int i = 0; i < seq.length; i++) {
                    h.hostOrigin[0] = seq[i];
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                    assertEquals("bindAnchor=" + bindAnchor + " step " + i, exp[i], lp.x);
                }
                h.commitAsync();
                decor.getViewTreeObserver().dispatchOnPreDraw();
                int[] pos = new int[2];
                decor.getLocationOnScreen(pos);
                assertEquals("screen right fits 360", 360, pos[0] + lp.width);
            } finally {
                h.close();
            }
        }

        // P1-2: Anchorless monotonic [10, 30, 50] & reversal [10, 40, 10, 40] drags without false-pop.
        int[][] queues = {{10, 30, 50}, {10, 40, 10, 40}};
        int[][] moves = {{120, 140, 160}, {130, 100, 130, 100}};
        int[] finalOrigins = {160, 100};
        for (int c = 0; c < queues.length; c++) {
            AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
            try {
                FrameLayout decor = h.addMenu(100, 40, 120, 120, true);
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
                h.popupLists.onGlobalLayout(); // anchor stays null!
                for (int x : queues[c]) {
                    lp.x = x;
                    h.popupLists.updateViewLayout(decor, lp);
                }
                for (int o : moves[c]) {
                    h.hostOrigin[0] = o;
                    decor.getViewTreeObserver().dispatchOnPreDraw();
                }
                lp.x = 200; // Probe exact origin: 360 - finalOrigin - 120.
                h.popupLists.updateViewLayout(decor, lp);
                assertEquals("anchorless case " + c + " exact origin", 240 - finalOrigins[c], lp.x);
            } finally {
                h.close();
            }
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29OriginProbeSurvivesEarlyAndLateBinderSkewAndTwoFrameLag() {
        // P1-3 & P1-5: Consecutive 1-frame-early originProbe moves (same-call, 2 preDraws, 2-level cascade).
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h1.probeLags = true;
        try {
            FrameLayout l0 = h1.addMenu(100, 40, 120, 160, true);
            FrameLayout l1 = h1.addMenu(220, 40, 120, 160, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            WindowManager.LayoutParams lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            h1.popupLists.remeasure(h1.panelAnchor);
            assertEquals("initial cascade clamp", -60, lp0.x);
            // Frame 1: originProbe moves early 100 -> 150 while l0/l1 stay at old hostOrigin=100 for 2 preDraws!
            h1.probeOrigin[0] = 150;
            h1.popupLists.originProbe.getViewTreeObserver().dispatchOnPreDraw();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("early probe clamps immediately to -110", -110, lp0.x);
            assertEquals("L1 tracks beside L0", 50, lp1.x);
            // Frame 2: originProbe moves again early 150 -> 180, then decor catches up to 180.
            h1.probeOrigin[0] = 180;
            h1.popupLists.originProbe.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("consecutive early move clamps to -140", -140, lp0.x);
            h1.hostOrigin[0] = 180;
            h1.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos1 = new int[2];
            l1.getLocationOnScreen(pos1);
            assertEquals("L1 screen right fits 360", 360, pos1[0] + lp1.width);
        } finally {
            h1.close();
        }

        // P1-4: 2-frame Binder lag on [60, 40, 20] — probe lags 2 frames behind hostOrigin=120 then catches up!
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h2.probeLags = true;
        try {
            FrameLayout decor = h2.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            for (int x : new int[]{60, 40, 20}) {
                lp.x = x;
                h2.popupLists.updateViewLayout(decor, lp);
            }
            // Frame 1 & Frame 2: hostOrigin moves to 120 + commits land, while probeOrigin lags at 100!
            h2.hostOrigin[0] = 120;
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Frame 3: probeOrigin catches up to 120 and last commit lands.
            h2.probeOrigin[0] = 120;
            h2.commitOne(decor);
            h2.popupLists.originProbe.getViewTreeObserver().dispatchOnPreDraw();
            lp.x = 200; // origin=120 -> clamps to 120.
            h2.popupLists.updateViewLayout(decor, lp);
            assertEquals("2-frame probe lag must recover exact origin=120", 120, lp.x);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29OriginProbeIgnoresPanelSelfMovesResizesMatchParentAndBreaksPeriod4Cycle() {
        // P1-6, P2-1, P3-1: Chained async panel.update() + panel resize + MATCH_PARENT/65535 gravity changes.
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h1.panelLags = true;
        try {
            FrameLayout decor = h1.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            WindowManager.LayoutParams plp = (WindowManager.LayoutParams) h1.panelRoot.getLayoutParams();
            assertEquals("anchor==null initial clamp", -60, lp.x);
            // Chained panel self-moves, resizes, and MATCH_PARENT (-1) / 65535 width flips.
            plp.x = 60;
            plp.width = WindowManager.LayoutParams.MATCH_PARENT;
            plp.gravity = Gravity.END | Gravity.BOTTOM;
            h1.panelOrigin[0] = 180;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            plp.x = -30;
            plp.width = 65535;
            h1.panelOrigin[0] = 20;
            h1.popupLists.remeasure(h1.panelAnchor);
            assertEquals("panel mutations must never shift clamped lp.x=-60", -60, lp.x);
            // Real Dialog move + simultaneous commit still resolves with 0px error.
            h1.hostOrigin[0] = 150;
            h1.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("Dialog move to 150 clamps immediately to -110", -110, lp.x);
        } finally {
            h1.close();
        }

        // P2-2: 2-entry anchorless period-4 limit cycle converges in 1 step with zero oscillation.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.onGlobalLayout(); // anchor == null, lp.x = -60.
            lp.x = 20;
            h2.popupLists.updateViewLayout(decor, lp); // 2nd entry, clamps to -60.
            h2.hostOrigin[0] = 170;
            h2.commitOne(decor);
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("1-step convergence to -130 with zero oscillation", -130, lp.x);
            h2.commitAsync();
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29OriginProbeHandlesBadTokenFrame0DelayNegativeOriginsAndDismissBeforeAttach() {
        // Case 1: BadTokenException never crashes and falls back cleanly to initX/initY.
        AsyncWmHarness h1 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h1.failProbeAdd = true;
        try {
            FrameLayout decor = h1.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h1.popupLists.remeasure(h1.panelAnchor);
            assertNull("probe remains null on BadTokenException", h1.popupLists.originProbe);
            assertEquals("fallback initX calibrates origin=100 -> lp.x=-60", -60, lp.x);
        } finally {
            h1.close();
        }

        // Case 2: Delayed Frame-0 probe layout initializes cleanly, then locks onto probe on Frame 1.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h2.delayProbeLayout = true;
        try {
            FrameLayout decor = h2.addMenu(100, 40, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            assertEquals("Frame-0 before probe layout clamps to -60", -60, lp.x);
            h2.popupLists.originProbe.layout(0, 0, 0, 0);
            h2.hostOrigin[0] = 150;
            h2.popupLists.originProbe.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("Frame-1 after probe layout tracks host move to -110", -110, lp.x);
        } finally {
            h2.close();
        }

        // Case 3: Negative off-screen Dialog origin (-1920, -1080) & (-100, -50) never clamp to 0.
        AsyncWmHarness h3 = new AsyncWmHarness(360, 800, -100, -50, true, true);
        try {
            FrameLayout decor = h3.addMenu(120, 80, 160, 320, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h3.popupLists.remeasure(h3.panelAnchor);
            assertEquals("negative origin (-100) fits [20, 340] without clamping", 120, lp.x);
            h3.hostOrigin[0] = -1920;
            h3.hostOrigin[1] = -1080;
            h3.popupLists.originProbe.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("multi-monitor negative origin clamps left to screen 0 -> lp.x=1920", 1920, lp.x);
            assertEquals("negative originY clamps top to screen 0 -> lp.y=1080", 1080, lp.y);
        } finally {
            h3.close();
        }

        // Case 4: Dismiss via popupLists.removeView before attach removes probe with zero leaks.
        AsyncWmHarness h4 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h4.addMenu(100, 40, 160, 320, false);
            assertEquals("probe attached eagerly in addView", 1, h4.activeProbes.size());
            h4.popupLists.removeView(decor);
            h4.added.remove(decor);
            assertTrue("probe removed cleanly on removeView", h4.activeProbes.isEmpty());
            assertNull("originProbe reference cleared", h4.popupLists.originProbe);
        } finally {
            h4.close();
        }
    }
}
