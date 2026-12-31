package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.graphics.Rect;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ListView;
import android.widget.PopupMenu;
import android.widget.PopupWindow;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import org.junit.Test;
import org.junit.runner.RunWith;

/** Live Android 15 tests for host window moves, static menus, scrollable cascades, and flipped submenus. */
@RunWith(AndroidJUnit4.class)
public final class PopupMoveDeviceTest extends PopupDeviceHarness {
    @Test public void movingDialogKeepsTheOpenMenuOnScreen() throws Exception {
        mount(false, false);
        placeDialog(40, 180);
        settle();
        show("Loading…");
        answer("a".repeat(60));
        Rect opened = bounds(0);
        moveDialog(360);
        Rect afterMove = bounds(0);
        instrumentation.runOnMainSync(() -> windows.remeasure(anchor));
        settle();
        Rect live = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        show("a".repeat(60));
        Rect fresh = bounds(0);
        String message = "opened=" + opened + " afterMove=" + afterMove + " live=" + live
                + " fresh=" + fresh + " frame=" + frame + " dialog=" + dialogBounds();
        assertTrue(message, frame.contains(afterMove));
        assertTrue(message, frame.contains(live));
        assertEquals(message, fresh.left, live.left);
        assertEquals(message, fresh.width(), live.width());
        assertEquals(message, fresh, live);
    }

    @Test public void movingPopupPanelKeepsTheOpenMenuOnScreen() throws Exception {
        mount(false, true);
        instrumentation.runOnMainSync(() -> {
            View content = new View(anchor.getContext());
            panel = new PopupWindow(content, 120, 100, false);
            panel.showAtLocation(anchor, Gravity.TOP | Gravity.LEFT, 80, frame.centerY());
            anchor = content;
        });
        settle();
        show("Loading…");
        answer("a".repeat(60));
        instrumentation.runOnMainSync(() -> panel.update(360, frame.centerY() - 50, 120, 100));
        settle();
        Rect afterMove = bounds(0);
        instrumentation.runOnMainSync(() -> windows.remeasure(anchor));
        settle();
        Rect live = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        show("a".repeat(60));
        Rect fresh = bounds(0);
        String message = "afterMove=" + afterMove + " live=" + live + " fresh=" + fresh + " frame=" + frame;
        assertTrue(message, frame.contains(afterMove));
        assertTrue(message, frame.contains(live));
        assertEquals(message, fresh, live);
    }

    @Test public void movingDialogHostingPopupPanelKeepsTheOpenMenuOnScreen() throws Exception {
        mount(false, false);
        placeDialog(40, 180);
        settle();
        instrumentation.runOnMainSync(() -> {
            View content = new View(anchor.getContext());
            panel = new PopupWindow(content, 120, 80, false);
            panel.showAtLocation(anchor, Gravity.TOP | Gravity.LEFT, 8, 8);
            anchor = content;
        });
        settle();
        show("Loading…");
        answer("a".repeat(60));
        moveDialog(360);
        Rect afterMove = bounds(0);
        instrumentation.runOnMainSync(() -> windows.remeasure(anchor));
        settle();
        Rect live = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        show("a".repeat(60));
        Rect fresh = bounds(0);
        String message = "afterMove=" + afterMove + " live=" + live + " fresh=" + fresh
                + " frame=" + frame + " dialog=" + dialogBounds();
        assertTrue(message, frame.contains(afterMove));
        assertTrue(message, frame.contains(live));
        assertEquals(message, fresh, live);
    }

    @Test public void movingDialogVerticallyKeepsTheOpenMenuOnScreen() throws Exception {
        mount(false, false);
        int bottomY = Math.max(frame.bottom - 120, frame.centerY());
        placeDialog(40, 180);
        settle();
        show("Loading…");
        answer("a".repeat(60));
        Rect opened = bounds(0);
        moveDialog(40, bottomY);
        Rect afterDown = bounds(0);
        instrumentation.runOnMainSync(() -> windows.remeasure(anchor));
        settle();
        Rect liveDown = bounds(0);
        moveDialog(40, 180);
        Rect afterUp = bounds(0);
        instrumentation.runOnMainSync(() -> windows.remeasure(anchor));
        settle();
        Rect liveUp = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        show("a".repeat(60));
        Rect freshUp = bounds(0);
        String msg = "opened=" + opened + " afterDown=" + afterDown + " liveDown=" + liveDown
                + " afterUp=" + afterUp + " liveUp=" + liveUp + " freshUp=" + freshUp
                + " frame=" + frame + " dialog=" + dialogBounds();
        assertTrue(msg, frame.contains(afterDown));
        assertTrue(msg, frame.contains(liveDown));
        assertTrue(msg, frame.contains(afterUp));
        assertEquals(msg, freshUp, afterUp);
        assertEquals(msg, freshUp, liveUp);

        moveDialog(500, 500);
        moveDialog(500, bottomY);
        Rect midToBottom = bounds(0);
        instrumentation.runOnMainSync(() -> windows.remeasure(anchor));
        settle();
        Rect midToBottomLive = bounds(0);
        String msg2 = "midToBottom=" + midToBottom + " midToBottomLive=" + midToBottomLive
                + " frame=" + frame + " dialog=" + dialogBounds();
        assertTrue(msg2, frame.contains(midToBottom));
        assertTrue(msg2, frame.contains(midToBottomLive));
    }

    @Test public void staticTallSubmenuStaysInsideTheFrame() throws Exception {
        mount(true, false);
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext());
            popup = new PopupMenu(windows, anchor);
            android.view.SubMenu more = popup.getMenu().addSubMenu(0, 1, 0, "More");
            for (int i = 0; i < 18; i++) more.add(LONG_LABEL + " " + i);
            popup.getMenu().add(LONG_LABEL);
            popup.show();
        });
        settle();
        openChild();
        Rect parent = bounds(0), child = bounds(1);
        String message = "parent=" + parent + " child=" + child + " frame=" + frame;
        assertTrue(message, frame.contains(parent));
        assertTrue(message, frame.contains(child));
        assertFalse(message, Rect.intersects(parent, child));
    }

    @Test public void staticDialogVerticalMoveKeepsOpenMenuOnScreen() throws Exception {
        mount(false, false);
        int bottomY = Math.max(frame.bottom - 120, frame.centerY());
        placeDialog(40, 180);
        settle();
        show("a".repeat(60));
        moveDialog(40, bottomY);
        Rect afterDown = bounds(0);
        moveDialog(40, 180);
        Rect afterUp = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        show("a".repeat(60));
        Rect freshUp = bounds(0);
        String message = "afterDown=" + afterDown + " afterUp=" + afterUp
                + " freshUp=" + freshUp + " frame=" + frame + " dialog=" + dialogBounds();
        assertTrue(message, frame.contains(afterDown));
        assertTrue(message, frame.contains(afterUp));
        assertEquals(message, freshUp, afterUp);
    }

    @Test public void cascadingPresentationRoundTripRestoresRootAnchorPosition() throws Exception {
        mount(1280, 800, false);
        instrumentation.runOnMainSync(() -> presentation.getWindow().setLayout(360, 260));
        movePresentation(40, 180);
        show("Loading…", LONG_LABEL);
        openChild();
        answer(LONG_LABEL);
        movePresentation(880, 180);
        Rect r1p = bounds(0), r1c = bounds(1);
        assertTrue("at (880,180) " + r1p + " " + r1c + " in " + frame, frame.contains(r1p) && frame.contains(r1c));
        assertFalse("overlap at (880,180) " + r1p + " " + r1c, Rect.intersects(r1p, r1c));

        movePresentation(880, 520);
        Rect r2p = bounds(0), r2c = bounds(1);
        assertTrue("at (880,520) " + r2p + " " + r2c + " in " + frame, frame.contains(r2p) && frame.contains(r2c));
        assertFalse("overlap at (880,520) " + r2p + " " + r2c, Rect.intersects(r2p, r2c));

        movePresentation(40, 100);
        Rect live0 = bounds(0), live1 = bounds(1);
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().getItem(0).getSubMenu().close();
            popup.dismiss();
        });
        settle();
        show(LONG_LABEL, LONG_LABEL);
        openChild();
        Rect fresh0 = bounds(0), fresh1 = bounds(1);
        String msg = "live0=" + live0 + " live1=" + live1 + " fresh0=" + fresh0 + " fresh1=" + fresh1 + " frame=" + frame;
        assertTrue(msg, frame.contains(live0) && frame.contains(live1));
        assertFalse(msg, Rect.intersects(live0, live1));
        assertEquals(msg, fresh0, live0);
        assertEquals(msg, fresh1, live1);

        // Also exercise opening L1 to the left while on the right edge, moving back left,
        // and switching to a sibling submenu so L1 moves right of L0: L0 must snap back to its anchor.
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().getItem(0).getSubMenu().close();
            popup.dismiss();
        });
        settle();
        movePresentation(880, 180);
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().addSubMenu(0, 1, 0, "One").add(LONG_LABEL);
            popup.getMenu().addSubMenu(0, 2, 0, "Two").add(LONG_LABEL);
            popup.getMenu().add(LONG_LABEL);
            popup.show();
        });
        settle();
        openChild();
        movePresentation(40, 100);
        Rect left0 = bounds(0), left1 = bounds(1);
        assertTrue("left-child at (40,100) " + left0 + " " + left1, frame.contains(left0) && frame.contains(left1));
        assertFalse("left-child overlap " + left0 + " " + left1, Rect.intersects(left0, left1));
        replaceWindow(1, () -> {
            MotionEvent outside = MotionEvent.obtain(0, 1, MotionEvent.ACTION_OUTSIDE, -1, -1, 0);
            windows.lists.get(1).getRootView().dispatchTouchEvent(outside);
            outside.recycle();
            assertTrue(popup.getMenu().performIdentifierAction(2, 0));
        });
        Rect restored0 = bounds(0), restored1 = bounds(1);
        String msg2 = "restored0=" + restored0 + " restored1=" + restored1 + " fresh0=" + fresh0 + " frame=" + frame;
        assertTrue(msg2, frame.contains(restored0) && frame.contains(restored1));
        assertFalse(msg2, Rect.intersects(restored0, restored1));
        assertEquals("switching from left-clamped child to right child must restore L0 left " + msg2,
                fresh0.left, restored0.left);
        assertEquals("right sibling must sit flush beside restored L0 " + msg2, restored0.right, restored1.left);
    }

    @Test public void scrollableRootScrollAwayAndBackPreservesSubmenuRowAnchor() throws Exception {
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
            android.view.SubMenu more = popup.getMenu().addSubMenu(0, 1, 0, "More");
            more.add("Archive");
            more.add("Duplicate");
            for (int i = 0; i < 24; i++) popup.getMenu().add("Action row " + i);
            popup.show();
        });
        settle();
        openChild();
        int[] row0Loc = new int[2];
        instrumentation.runOnMainSync(() -> windows.lists.get(0).getChildAt(0).getLocationOnScreen(row0Loc));
        Rect initial1 = bounds(1);
        assertEquals("L1 must anchor structurally to Row 0, not mid-animation row", row0Loc[1], initial1.top);

        // Touch/programmatic scrollListBy(300) does NOT fire onGlobalLayout; L1 must still dock immediately to L0.top.
        instrumentation.runOnMainSync(() -> windows.lists.get(0).scrollListBy(300));
        settle();
        int[] firstAfterScroll = {0};
        instrumentation.runOnMainSync(() -> firstAfterScroll[0] = windows.lists.get(0).getFirstVisiblePosition());
        assertTrue("scrollListBy(300) must scroll Row 0 off-screen, first=" + firstAfterScroll[0],
                firstAfterScroll[0] > 0);
        Rect rootBounds = bounds(0), scrolled1 = bounds(1);
        assertTrue("scrolled child stays inside frame " + scrolled1 + " in " + frame, frame.contains(scrolled1));
        assertTrue("scrollListBy must dock child to root top: root=" + rootBounds + " scrolled=" + scrolled1,
                scrolled1.top >= rootBounds.top && scrolled1.top <= rootBounds.top + 32);

        instrumentation.runOnMainSync(() -> windows.lists.get(0).setSelection(0));
        settle();
        Rect restored1 = bounds(1);
        assertEquals("scrolling Row 0 back into view must restore L1 to Row 0", initial1, restored1);

        // Partial-row scroll: open submenu from Row 5, then scroll Row 5 halfway above L0.top.
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().getItem(0).getSubMenu().close();
            popup.dismiss();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            for (int i = 0; i < 5; i++) popup.getMenu().add("Top row " + i);
            android.view.SubMenu mid = popup.getMenu().addSubMenu(0, 5, 0, "Mid submenu");
            mid.add("Item A");
            mid.add("Item B");
            for (int i = 0; i < 20; i++) popup.getMenu().add("Bottom row " + i);
            popup.show();
        });
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(5, 0)));
        settle();
        instrumentation.runOnMainSync(() -> windows.lists.get(0).setSelectionFromTop(5, -24));
        settle();
        Rect partialRoot = bounds(0), partialChild = bounds(1);
        assertTrue("partially scrolled Row 5 must not float L1 above L0.top: root=" + partialRoot
                + " child=" + partialChild, partialChild.top >= partialRoot.top);
        assertTrue("partially scrolled Row 5 docks cleanly at L0.top: root=" + partialRoot
                + " child=" + partialChild, partialChild.top <= partialRoot.top + 16);

        // Also verify structural Row 0 alignment on a 360x260 Presentation dialog.
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().getItem(5).getSubMenu().close();
            popup.dismiss();
            presentation.getWindow().setLayout(360, 260);
        });
        movePresentation(40, 40);
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            android.view.SubMenu more = popup.getMenu().addSubMenu(0, 1, 0, "More");
            more.add("Archive");
            more.add("Duplicate");
            for (int i = 0; i < 24; i++) popup.getMenu().add("Dialog row " + i);
            popup.show();
        });
        settle();
        openChild();
        int[] dlgRow0 = new int[2];
        instrumentation.runOnMainSync(() -> windows.lists.get(0).getChildAt(0).getLocationOnScreen(dlgRow0));
        assertEquals("360x260 Presentation L1 must anchor structurally to Row 0", dlgRow0[1], bounds(1).top);
    }

    @Test public void flippedTallSubmenuRealignsTopWhenHostMovesUp() throws Exception {
        mount(1280, 800, false);
        instrumentation.runOnMainSync(() -> presentation.getWindow().setLayout(360, 260));
        movePresentation(40, 520);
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
        assertTrue("at bottom " + bottom0 + " " + bottom1, frame.contains(bottom0) && frame.contains(bottom1));
        assertTrue("child should be flipped above row 0 at bottom: p=" + bottom0 + " c=" + bottom1,
                bottom1.top < bottom0.top);

        movePresentation(40, 40);
        Rect live0 = bounds(0), live1 = bounds(1);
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
        Rect fresh0 = bounds(0), fresh1 = bounds(1);
        String msg = "live0=" + live0 + " live1=" + live1 + " fresh0=" + fresh0 + " fresh1=" + fresh1 + " frame=" + frame;
        assertTrue(msg, frame.contains(live0) && frame.contains(live1));
        assertEquals("moving host up must un-flip tall submenu to align top with Row 0 " + msg, fresh1.top, live1.top);
    }

    @Test public void scrollableRootBottomClipAndTallSubmenuOffBottomStayContinuous() throws Exception {
        mount(1280, 800, false);
        // Part 1 (P1-2): Scrollable L0 with small child (preferTop=true); clipping Row 10 by 2px at bottom must not snap -144px.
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
            android.view.SubMenu sub = popup.getMenu().addSubMenu(0, 10, 0, "Sub 10");
            for (int i = 0; i < 4; i++) sub.add("Child " + i);
            for (int i = 11; i < 25; i++) popup.getMenu().add("Row " + i);
            popup.show();
        });
        settle();
        int[] ownerH = {0};
        instrumentation.runOnMainSync(() -> {
            android.widget.ListView lv = windows.lists.get(0);
            lv.getLayoutParams().height = 400;
            lv.requestLayout();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            android.widget.ListView lv = windows.lists.get(0);
            ownerH[0] = lv.getHeight();
            lv.setSelectionFromTop(10, Math.max(0, ownerH[0] - 48));
        });
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(10, 0)));
        settle();
        Rect beforeClip = bounds(1);
        instrumentation.runOnMainSync(() -> windows.lists.get(0).setSelectionFromTop(10, Math.max(0, ownerH[0] - 46)));
        settle();
        Rect afterClip = bounds(1);
        String msg1 = "before=" + beforeClip + " after=" + afterClip + " ownerH=" + ownerH[0];
        assertTrue("2px bottom-clip scroll must track continuously, not snap upward: " + msg1,
                Math.abs(afterClip.top - beforeClip.top) <= 6);

        // Part 2 (P2-1): Tall submenu (l1H > l0H) near bottom: scrolling Row 10 off-bottom must have 0px jump.
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().getItem(10).getSubMenu().close();
            popup.dismiss();
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.leftMargin = 24;
            lp.topMargin = 390;
            anchor.setLayoutParams(lp);
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor);
            popup = new PopupMenu(windows, anchor);
            for (int i = 0; i < 10; i++) popup.getMenu().add("Row " + i);
            android.view.SubMenu tall = popup.getMenu().addSubMenu(0, 10, 0, "Tall 10");
            for (int i = 0; i < 12; i++) tall.add("Tall child " + i);
            for (int i = 11; i < 25; i++) popup.getMenu().add("Row " + i);
            popup.show();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            android.widget.ListView lv = windows.lists.get(0);
            ownerH[0] = lv.getHeight();
            lv.setSelectionFromTop(10, Math.max(0, ownerH[0] - 24));
        });
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(10, 0)));
        settle();
        Rect tallAtEdge = bounds(1);
        instrumentation.runOnMainSync(() -> windows.lists.get(0).setSelection(0));
        settle();
        Rect tallOffBottom = bounds(1);
        String msg2 = "atEdge=" + tallAtEdge + " offBottom=" + tallOffBottom + " root=" + bounds(0);
        assertTrue("tall submenu must stay inside frame " + msg2, frame.contains(tallOffBottom));
        assertEquals("scrolling Row 10 off-bottom must not teleport tall submenu to ownerTop: " + msg2,
                tallAtEdge.top, tallOffBottom.top);
    }

    @Test public void hidingRowAboveOpenSubmenuRealignsChildImmediately() throws Exception {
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
            popup.getMenu().add(0, 100, 0, "Row A");
            popup.getMenu().add(0, 101, 0, "Row B");
            android.view.SubMenu sub = popup.getMenu().addSubMenu(0, 102, 0, "Branch C");
            sub.add("Leaf 1");
            sub.add("Leaf 2");
            popup.getMenu().add(0, 103, 0, "Row D");
            popup.show();
        });
        settle();
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(102, 0)));
        settle();
        Rect beforeHide = bounds(1);
        instrumentation.runOnMainSync(() -> {
            popup.getMenu().findItem(100).setVisible(false);
            windows.remeasure(anchor);
        });
        settle();
        int[] row1Loc = new int[2];
        instrumentation.runOnMainSync(() -> windows.lists.get(0).getChildAt(1).getLocationOnScreen(row1Loc));
        Rect afterHide = bounds(1);
        assertTrue("hiding Row A must move L1 up: before=" + beforeHide + " after=" + afterHide,
                afterHide.top < beforeHide.top);
        assertEquals("L1 must align with Branch C's new index 1", row1Loc[1], afterHide.top);
    }
}
