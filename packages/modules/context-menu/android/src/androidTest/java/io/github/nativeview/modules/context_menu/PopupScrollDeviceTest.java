package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.graphics.Rect;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.ListView;
import android.widget.PopupMenu;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import org.junit.Test;
import org.junit.runner.RunWith;

/** Live Android 15 tests for scroll-side latching, bottom-scroll overlap, and PopupMenu reuse. */
@RunWith(AndroidJUnit4.class)
public final class PopupScrollDeviceTest extends PopupDeviceHarness {
    @Test public void scrollSweepAcross3Item7ItemAnd12ItemSubmenusHasNoStepJump() throws Exception {
        mount(1280, 800, false);
        int[][] configs = {{3, 16}, {7, 220}, {12, 16}};
        for (int[] cfg : configs) {
            int count = cfg[0], topM = cfg[1];
            instrumentation.runOnMainSync(() -> {
                FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
                lp.gravity = Gravity.TOP | Gravity.LEFT;
                lp.leftMargin = 24;
                lp.topMargin = topM;
                anchor.setLayoutParams(lp);
            });
            settle();
            instrumentation.runOnMainSync(() -> {
                windows = new PopupLists(anchor.getContext(), anchor);
                popup = new PopupMenu(windows, anchor);
                for (int i = 0; i < 10; i++) popup.getMenu().add("Row " + i);
                android.view.SubMenu sub = popup.getMenu().addSubMenu(0, 10, 0, "Sub " + count);
                for (int i = 0; i < count; i++) sub.add("Child " + i);
                for (int i = 11; i < 25; i++) popup.getMenu().add("Row " + i);
                popup.show();
            });
            settle();
            int[] ownerH = {0};
            instrumentation.runOnMainSync(() -> {
                ListView lv = windows.lists.get(0);
                lv.getLayoutParams().height = 400;
                lv.requestLayout();
            });
            settle();
            instrumentation.runOnMainSync(() -> {
                ListView lv = windows.lists.get(0);
                ownerH[0] = lv.getHeight();
                lv.setSelectionFromTop(10, 48);
            });
            settle();
            instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(10, 0)));
            settle();
            int prevTop = bounds(1).top;
            int maxJump = 0;
            String worst = "";
            for (int off = 50; off <= ownerH[0] + 60; off += 4) {
                final int yOff = off;
                instrumentation.runOnMainSync(() -> windows.lists.get(0).setSelectionFromTop(10, yOff));
                settle();
                Rect cur = bounds(1);
                assertTrue("count=" + count + " off=" + off + " inside frame: " + cur, frame.contains(cur));
                int jump = Math.abs(cur.top - prevTop);
                if (jump > maxJump) {
                    maxJump = jump;
                    worst = "count=" + count + " off=" + off + " prev=" + prevTop + " cur=" + cur.top;
                }
                prevTop = cur.top;
            }
            assertTrue("scroll sweep must stay smooth (<= 8px per 4px step), maxJump=" + maxJump + " " + worst,
                    maxJump <= 8);
            instrumentation.runOnMainSync(() -> {
                popup.getMenu().getItem(10).getSubMenu().close();
                popup.dismiss();
            });
            settle();
        }
    }

    @Test public void shortSubmenuScrolledOffBottomRetainsVerticalOverlapWithRoot() throws Exception {
        mount(1280, 800, false);
        instrumentation.runOnMainSync(() -> {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            lp.leftMargin = 24;
            lp.topMargin = 16;
            anchor.setLayoutParams(lp);
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            for (int i = 0; i < 10; i++) popup.getMenu().add("Row " + i);
            android.view.SubMenu sub = popup.getMenu().addSubMenu(0, 10, 0, "Short sub");
            for (int i = 0; i < 3; i++) sub.add("Leaf " + i);
            for (int i = 11; i < 25; i++) popup.getMenu().add("Row " + i);
            popup.show();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            ListView lv = windows.lists.get(0);
            lv.getLayoutParams().height = 300;
            lv.requestLayout();
        });
        settle();
        instrumentation.runOnMainSync(() -> windows.lists.get(0).setSelectionFromTop(10, 120));
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(10, 0)));
        settle();
        // Scroll Row 10 completely off the bottom of L0.
        instrumentation.runOnMainSync(() -> windows.lists.get(0).setSelection(0));
        settle();
        int[] lvLoc = new int[2];
        int[] lvH = {0};
        instrumentation.runOnMainSync(() -> {
            ListView lv = windows.lists.get(0);
            lv.getLocationOnScreen(lvLoc);
            lvH[0] = lv.getHeight();
        });
        int lvBot = lvLoc[1] + lvH[0];
        Rect child = bounds(1);
        assertTrue("child inside frame " + child, frame.contains(child));
        assertTrue("short submenu scrolled off bottom must overlap L0 ListView by >= 24px: lvBot=" + lvBot
                + " child=" + child, child.top <= lvBot - 24);
    }

    @Test public void popupMenuDismissAndShowReusePreservesRootGravityInRtlAndLtr() throws Exception {
        mount(false, false);
        int[][] cases = {
                {1, Gravity.NO_GRAVITY, 400, 260, 48},
                {0, Gravity.END, 400, 260, 48},
        };
        for (int[] c : cases) {
            boolean rtl = c[0] == 1;
            int gravity = c[1], left = c[2], top = c[3], w = c[4];
            instrumentation.runOnMainSync(() -> {
                int dir = rtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
                anchor.getRootView().setLayoutDirection(dir);
                anchor.setLayoutDirection(dir);
                FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
                lp.gravity = Gravity.TOP | Gravity.LEFT;
                lp.width = w;
                lp.height = 48;
                lp.leftMargin = left;
                lp.topMargin = top;
                anchor.setLayoutParams(lp);
            });
            settle();
            instrumentation.runOnMainSync(() -> {
                windows = new PopupLists(anchor.getContext(), anchor, gravity);
                popup = new PopupMenu(windows, anchor, gravity);
                popup.getMenu().addSubMenu(0, 1, 0, "More").add("Child");
                row = popup.getMenu().add("Loading…");
                popup.show();
            });
            settle();
            // First session dismisses cleanly, then REUSE the exact same PopupMenu + PopupLists!
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
            instrumentation.runOnMainSync(() -> popup.show());
            settle();
            answer("a".repeat(60));
            Rect reused = bounds(0);
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
            instrumentation.runOnMainSync(() -> {
                windows = new PopupLists(anchor.getContext(), anchor, gravity);
                popup = new PopupMenu(windows, anchor, gravity);
                popup.getMenu().addSubMenu(0, 1, 0, "More").add("Child");
                popup.getMenu().add("a".repeat(60));
                popup.show();
            });
            settle();
            Rect fresh = bounds(0);
            String msg = "rtl=" + rtl + " gravity=" + gravity + " reused=" + reused + " fresh=" + fresh;
            assertEquals("reused PopupMenu after dismiss+show must preserve root gravity " + msg, fresh, reused);
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
        }
    }

    @Test public void movingFixedWindowAnchorUpUnflipsTallSubmenuToMatchFresh() throws Exception {
        // P2-2: Moving an anchor inside a fixed-origin window (originY stays 0) from topMargin=580 -> 200
        // must clear flipAbove and match a fresh menu at topMargin=200.
        mount(1280, 800, false);
        instrumentation.runOnMainSync(() -> {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            lp.leftMargin = 24;
            lp.topMargin = 580;
            anchor.setLayoutParams(lp);
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            android.view.SubMenu more = popup.getMenu().addSubMenu(0, 1, 0, "More");
            for (int i = 0; i < 7; i++) more.add(LONG_LABEL + " " + i);
            popup.getMenu().add("Short");
            popup.show();
        });
        settle();
        openChild();
        Rect bottom0 = bounds(0), bottom1 = bounds(1);
        assertTrue("flipped above at topMargin=580: p=" + bottom0 + " c=" + bottom1, bottom1.top < bottom0.top);

        instrumentation.runOnMainSync(() -> {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.topMargin = 200;
            anchor.setLayoutParams(lp);
        });
        settle();
        Rect live1 = bounds(1);
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().getItem(0).getSubMenu().close();
            popup.dismiss();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            android.view.SubMenu more = popup.getMenu().addSubMenu(0, 1, 0, "More");
            for (int i = 0; i < 7; i++) more.add(LONG_LABEL + " " + i);
            popup.getMenu().add("Short");
            popup.show();
        });
        settle();
        openChild();
        Rect fresh1 = bounds(1);
        assertEquals("moving fixed-window anchor up must un-flip tall submenu to match fresh: live="
                + live1 + " fresh=" + fresh1, fresh1, live1);
    }

    @Test public void deferredSubmenuGrowthFlipsAboveAnchorToMatchFresh() throws Exception {
        // Pass 11 P1-3 #1: L1 opens with 1 "Loading…" item (flipAbove=false), then adds 7 deferred items
        // + remeasure(anchor) -> must flip above Row 0 and match a fresh 8-item submenu.
        mount(1280, 800, false);
        instrumentation.runOnMainSync(() -> {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            lp.leftMargin = 24;
            lp.topMargin = 580;
            anchor.setLayoutParams(lp);
        });
        settle();
        android.view.SubMenu[] subRef = new android.view.SubMenu[1];
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            subRef[0] = popup.getMenu().addSubMenu(0, 1, 0, "More");
            subRef[0].add("Loading…");
            popup.show();
        });
        settle();
        openChild();
        instrumentation.runOnMainSync(() -> {
            for (int i = 1; i <= 7; i++) subRef[0].add(LONG_LABEL + " " + i);
            windows.remeasure(anchor);
        });
        settle();
        Rect live1 = bounds(1);
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().getItem(0).getSubMenu().close();
            popup.dismiss();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            android.view.SubMenu sub = popup.getMenu().addSubMenu(0, 1, 0, "More");
            sub.add("Loading…");
            for (int i = 1; i <= 7; i++) sub.add(LONG_LABEL + " " + i);
            popup.show();
        });
        settle();
        openChild();
        Rect fresh1 = bounds(1);
        assertEquals("deferred 1->8 item submenu growth must flip above Row 0 to match fresh: live="
                + live1 + " fresh=" + fresh1, fresh1, live1);
    }

    @Test public void hidingRowsAboveFlippedSubmenuUnflipsToMatchFresh() throws Exception {
        // Pass 11 P1-3 #2: L0 has 10 filler rows + Row 10 "More" (L1 flipped above); hiding rows 0..9
        // + remeasure(anchor) must un-flip L1 to Row 0 and match a fresh menu.
        mount(1280, 800, false);
        instrumentation.runOnMainSync(() -> {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            lp.leftMargin = 24;
            lp.topMargin = 64;
            anchor.setLayoutParams(lp);
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            for (int i = 0; i < 10; i++) popup.getMenu().add("Filler " + i);
            android.view.SubMenu more = popup.getMenu().addSubMenu(0, 10, 0, "More");
            for (int i = 0; i < 7; i++) more.add(LONG_LABEL + " " + i);
            popup.show();
        });
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(10, 0)));
        settle();
        int[] row10Loc = new int[2];
        instrumentation.runOnMainSync(() -> {
            ListView lv0 = windows.lists.get(0);
            View r10 = lv0.getChildAt(10 - lv0.getFirstVisiblePosition());
            if (r10 != null) r10.getLocationOnScreen(row10Loc);
        });
        Rect flipped1 = bounds(1);
        assertTrue("L1 must open flipped above Row 10: flipped=" + flipped1 + " row10Y=" + row10Loc[1],
                flipped1.top < row10Loc[1]);
        instrumentation.runOnMainSync(() -> {
            for (int i = 0; i < 10; i++) popup.getMenu().getItem(i).setVisible(false);
            windows.remeasure(anchor);
        });
        settle();
        Rect live1 = bounds(1);
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().findItem(10).getSubMenu().close();
            popup.dismiss();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            android.view.SubMenu more = popup.getMenu().addSubMenu(0, 10, 0, "More");
            for (int i = 0; i < 7; i++) more.add(LONG_LABEL + " " + i);
            popup.show();
        });
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(10, 0)));
        settle();
        Rect fresh1 = bounds(1);
        assertEquals("hiding rows 0..9 above flipped submenu must un-flip to match fresh: live="
                + live1 + " fresh=" + fresh1, fresh1, live1);
    }

    @Test public void popupWindowPanelSelfMoveKeepsMenuInsideFrame() throws Exception {
        // Live Android 15 PopupWindow panel.update() async self-move right & left keeps popup on-screen.
        mount(1280, 800, false);
        instrumentation.runOnMainSync(() -> {
            View host = anchor;
            FrameLayout box = new FrameLayout(host.getContext());
            View inner = new View(host.getContext());
            box.addView(inner, new FrameLayout.LayoutParams(48, 48));
            panel = new android.widget.PopupWindow(box, 120, 120, false);
            panel.showAtLocation(host, Gravity.TOP | Gravity.LEFT, 40, 120);
            anchor = inner;
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().add(LONG_LABEL);
            popup.show();
        });
        settle();
        for (int nextX : new int[]{180, 60}) {
            instrumentation.runOnMainSync(() -> panel.update(nextX, 120, 120, 120));
            settle();
            Rect cur = bounds(0);
            assertTrue("panel.update x=" + nextX + " popup inside frame: " + cur, frame.contains(cur));
        }
    }

    @Test public void fourLevelCascadeGrowRealignsDescendants() throws Exception {
        // 4-level cascade L0 -> L1(1->8 items) -> L2 -> L3 stays inside frame with L2/L3 aligned to L1.
        mount(1280, 800, false);
        instrumentation.runOnMainSync(() -> {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            lp.leftMargin = 24;
            lp.topMargin = 472;
            anchor.setLayoutParams(lp);
        });
        settle();
        android.view.SubMenu[] sRef = new android.view.SubMenu[3];
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            sRef[0] = popup.getMenu().addSubMenu(0, 1, 0, "L1");
            sRef[1] = sRef[0].addSubMenu(0, 2, 0, "L2");
            sRef[2] = sRef[1].addSubMenu(0, 3, 0, "L3");
            sRef[2].add("Leaf");
            popup.show();
        });
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(1, 0)));
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(sRef[0].performIdentifierAction(2, 0)));
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(sRef[1].performIdentifierAction(3, 0)));
        settle();
        assertEquals("4 cascade levels open", 4, windows.lists.size());
        instrumentation.runOnMainSync(() -> {
            for (int i = 0; i < 7; i++) sRef[0].add("Extra " + i);
            windows.remeasure(anchor);
        });
        settle();
        for (int i = 0; i < 4; i++) {
            Rect b = bounds(i);
            assertTrue("level " + i + " inside frame: " + b, frame.contains(b));
        }
        Rect b1 = bounds(1), b2 = bounds(2), b3 = bounds(3);
        assertEquals("L2 top aligns with flipped L1 Row 0", b1.top, b2.top);
        assertEquals("L3 top aligns with L2 Row 0", b2.top, b3.top);
    }

    @Test public void originProbeLiveTracksDialogMovesNegativeCoordsPanelMovesAndCleansUp() throws Exception {
        // Exercises the real production PopupLists.originProbe path on live Android 15 (Dialog + PopupWindow panel).
        mount(false, false);
        int[] clicks = {0};
        View[] dialogBtn = new View[1];
        scenario.onActivity(activity -> {
            dialog = new android.app.Dialog(activity);
            FrameLayout dRoot = new FrameLayout(dialog.getContext());
            View btn = new View(dialog.getContext());
            btn.setClickable(true);
            btn.setOnClickListener(v -> clicks[0]++);
            dRoot.addView(btn, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            dialogBtn[0] = btn;
            dialog.setContentView(dRoot);
            dialog.show();
            android.view.Window w = dialog.getWindow();
            w.setBackgroundDrawable(null);
            w.setLayout(280, 300);
            WindowManager.LayoutParams dlp = w.getAttributes();
            dlp.gravity = Gravity.TOP | Gravity.LEFT;
            dlp.x = 120;
            dlp.y = 220;
            dlp.flags |= WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS;
            w.setAttributes(dlp);
            anchor = btn;
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            FrameLayout box = new FrameLayout(dialog.getContext());
            View inner = new View(dialog.getContext());
            box.addView(inner, new FrameLayout.LayoutParams(48, 48));
            panel = new android.widget.PopupWindow(box, 120, 120, false);
            panel.showAtLocation(dialogBtn[0], Gravity.TOP | Gravity.LEFT, 160, 260);
            anchor = inner;
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor) {
                @Override boolean forceOriginProbe() { return true; }
            };
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().add(LONG_LABEL);
            popup.show();
        });
        settle();
        View[] capturedProbe = new View[1];
        int[][] moves = {{120, 220}, {420, 220}, {220, 220}, {220, 470}, {220, 220}, {-100, -250}, {120, 220}};
        for (int[] mv : moves) {
            moveDialog(mv[0], mv[1]);
            instrumentation.runOnMainSync(() -> {
                View probe = windows.originProbe;
                assertTrue("originProbe attached & laid out", probe != null && probe.isAttachedToWindow() && probe.isLaidOut());
                capturedProbe[0] = probe;
                int[] dl = new int[2], pl = new int[2];
                dialog.getWindow().getDecorView().getLocationOnScreen(dl);
                probe.getLocationOnScreen(pl);
                assertEquals("originProbe X matches dialogDecor on move(" + mv[0] + "," + mv[1] + ")", dl[0], pl[0]);
                assertEquals("originProbe Y matches dialogDecor on move(" + mv[0] + "," + mv[1] + ")", dl[1], pl[1]);
                if (mv[0] < 0) {
                    assertTrue("negative X preserved: " + pl[0], pl[0] < 0);
                    assertTrue("negative Y preserved: " + pl[1], pl[1] < 0);
                }
            });
            Rect menu = bounds(0);
            assertTrue("menu inside frame on move(" + mv[0] + "," + mv[1] + "): " + menu + " frame=" + frame,
                    frame.contains(menu));
        }
        // panel.update() self-move must NOT shift originProbe away from dialogDecor.
        instrumentation.runOnMainSync(() -> panel.update(360, 420, 120, 120));
        settle();
        instrumentation.runOnMainSync(() -> {
            int[] dl = new int[2], pl = new int[2];
            dialog.getWindow().getDecorView().getLocationOnScreen(dl);
            windows.originProbe.getLocationOnScreen(pl);
            assertEquals("originProbe X immune to panel.update", dl[0], pl[0]);
            assertEquals("originProbe Y immune to panel.update", dl[1], pl[1]);
        });
        assertTrue("menu inside frame after panel.update", frame.contains(bounds(0)));

        // Touch pass-through & focus invariance: tap at (dialogOriginX + 1, dialogOriginY + 1) while probe is open.
        int[] tapPt = new int[2];
        instrumentation.runOnMainSync(() -> {
            // Make popup non-modal temporarily? Dismiss popup first and verify probe cleanup, then test touch on a
            // separate non-touchable probe window? No: PopupMenu is modal, so verify dismiss removes probe cleanly
            // AND verify tapping dialogBtn's exact (0,0) with a live probe attached hits dialogBtn with focus intact!
            popup.dismiss();
            panel.dismiss();
            panel = null;
            anchor = dialogBtn[0];
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            assertTrue("originProbe detached on popup dismiss", windows.originProbe == null);
            java.util.List<View> globals = android.view.inspector.WindowInspector.getGlobalWindowViews();
            assertTrue("zero leaked originProbe in WindowInspector", !globals.contains(capturedProbe[0]));
            // Re-attach an identical 0x0 probe over dialogBtn's (0,0) while Dialog is interactive to prove pass-through.
            View probe = new View(dialog.getContext());
            probe.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            probe.setClickable(false);
            probe.setFocusable(false);
            probe.setVisibility(View.VISIBLE);
            WindowManager.LayoutParams slp = new WindowManager.LayoutParams(
                    0, 0, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL,
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                            | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                            | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                    android.graphics.PixelFormat.TRANSPARENT);
            slp.token = dialog.getWindow().getDecorView().getWindowToken();
            slp.gravity = Gravity.TOP | Gravity.LEFT;
            slp.x = 0;
            slp.y = 0;
            dialog.getContext().getSystemService(WindowManager.class).addView(probe, slp);
            capturedProbe[0] = probe;
            dialogBtn[0].getLocationOnScreen(tapPt);
        });
        settle();
        long now = android.os.SystemClock.uptimeMillis();
        android.view.MotionEvent down = android.view.MotionEvent.obtain(
                now, now, android.view.MotionEvent.ACTION_DOWN, tapPt[0] + 1f, tapPt[1] + 1f, 0);
        android.view.MotionEvent up = android.view.MotionEvent.obtain(
                now, now + 30, android.view.MotionEvent.ACTION_UP, tapPt[0] + 1f, tapPt[1] + 1f, 0);
        instrumentation.getUiAutomation().injectInputEvent(down, true);
        instrumentation.getUiAutomation().injectInputEvent(up, true);
        down.recycle();
        up.recycle();
        settle();
        instrumentation.runOnMainSync(() -> {
            assertEquals("tap at originProbe (0,0) must pass through to Dialog button", 1, clicks[0]);
            assertTrue("Dialog keeps window focus under originProbe", dialog.getWindow().getDecorView().hasWindowFocus());
            dialog.getContext().getSystemService(WindowManager.class).removeViewImmediate(capturedProbe[0]);
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            java.util.List<View> globals = android.view.inspector.WindowInspector.getGlobalWindowViews();
            assertTrue("touch-test probe removed cleanly", !globals.contains(capturedProbe[0]));
        });
    }

    @Test public void nullAnchorActivityPopupNeverSpawnsOriginProbeOnApi35() throws Exception {
        // P2-2: Null-anchor PopupLists(Context) on an Activity must resolve appWindow via wlp.token
        // and NEVER spawn a throwaway originProbe sub-window (even before first layout).
        mount(false, false);
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext()); // null anchor!
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().add(LONG_LABEL);
            popup.show();
            assertTrue("originProbe must remain null immediately after popup.show()", windows.originProbe == null);
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            assertTrue("originProbe must remain null after layout on API 35 Activity", windows.originProbe == null);
        });
        assertTrue("menu inside frame: " + bounds(0), frame.contains(bounds(0)));
    }
}
