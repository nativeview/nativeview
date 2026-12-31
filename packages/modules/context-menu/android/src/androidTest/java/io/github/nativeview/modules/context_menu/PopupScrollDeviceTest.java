package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.graphics.Rect;
import android.view.Gravity;
import android.view.View;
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
}
