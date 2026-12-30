package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.graphics.Rect;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowManager;
import android.widget.PopupMenu;
import android.widget.PopupWindow;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Live Android 15 tests for host window moves, static menus without remeasure, and RTL/round-trip cascades. */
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

    @Test public void rtlThreeLevelTabletCascadeStaysStillDuringRelayouts() throws Exception {
        mount(true, true);
        instrumentation.runOnMainSync(() -> {
            anchor.getRootView().setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
            anchor.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
            windows = new PopupLists(anchor.getContext());
            popup = new PopupMenu(windows, anchor);
            android.view.SubMenu branch = popup.getMenu().addSubMenu(0, 1, 0, "Level one");
            branch.addSubMenu(0, 2, 0, "Level two").add("a".repeat(90));
            branch.add("b".repeat(90));
            row = popup.getMenu().add("Loading…");
            popup.show();
        });
        settle();
        openChild();
        instrumentation.runOnMainSync(() ->
                assertTrue(popup.getMenu().getItem(0).getSubMenu().performIdentifierAction(2, 0)));
        settle();
        int[] passX = new int[6];
        instrumentation.runOnMainSync(() -> {
            row.setTitle("c".repeat(90));
            windows.remeasure(anchor);
            for (int i = 0; i < 3; i++) {
                passX[i] = ((WindowManager.LayoutParams) windows.lists.get(i).getRootView().getLayoutParams()).x;
            }
            windows.onGlobalLayout();
            for (int i = 0; i < 3; i++) {
                passX[3 + i] = ((WindowManager.LayoutParams) windows.lists.get(i).getRootView().getLayoutParams()).x;
            }
        });
        settle();
        Rect r0 = bounds(0), r1 = bounds(1), r2 = bounds(2);
        String msg = "pass1=[" + passX[0] + "," + passX[1] + "," + passX[2] + "] pass2=["
                + passX[3] + "," + passX[4] + "," + passX[5] + "] r=" + r0 + "," + r1 + "," + r2 + " frame=" + frame;
        assertEquals(msg, passX[0], passX[3]);
        assertEquals(msg, passX[1], passX[4]);
        assertEquals(msg, passX[2], passX[5]);
        assertTrue(msg, frame.contains(r0) && frame.contains(r1) && frame.contains(r2));
        assertFalse(msg, Rect.intersects(r0, r1) || Rect.intersects(r1, r2) || Rect.intersects(r0, r2));
        CountDownLatch done = new CountDownLatch(1);
        int[] jumps = {0};
        instrumentation.runOnMainSync(() -> anchor.postOnAnimation(new Runnable() {
            int remaining = 72;
            @Override public void run() {
                if (!r0.equals(onScreen(0)) || !r1.equals(onScreen(1)) || !r2.equals(onScreen(2))) jumps[0]++;
                if (--remaining == 0) { done.countDown(); return; }
                anchor.getRootView().requestLayout();
                windows.lists.get(0).requestLayout();
                anchor.postOnAnimation(this);
            }
        }));
        assertTrue("frame samples", done.await(20, TimeUnit.SECONDS));
        assertEquals("RTL 3-level jumps " + msg, 0, jumps[0]);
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
}
