package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Dialog;
import android.graphics.Rect;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.PopupMenu;
import android.widget.PopupWindow;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Real framework windows, including FLAG_LAYOUT_NO_LIMITS and cascading tablet menus. */
@RunWith(AndroidJUnit4.class)
public final class PopupGeometryDeviceTest extends PopupDeviceHarness {
    @Test public void rightEdgeOnPhone() throws Exception { phone(LONG_LABEL, true); }
    @Test public void sixtyCharactersOnPhone() throws Exception { phone("a".repeat(60), false); }
    @Test public void oneHundredTwentyCharactersOnPhone() throws Exception { phone("a".repeat(120), false); }

    private void phone(String title, boolean right) throws Exception {
        mount(false, right);
        show("Loading…");
        Rect initial = bounds(0);
        answer(title);
        Rect live = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        show(title);
        Rect fresh = bounds(0);
        String message = "initial=" + initial + ", live=" + live + ", fresh=" + fresh + ", frame=" + frame;
        assertTrue(message, fresh.width() > initial.width());
        assertTrue(message, frame.contains(live));
        assertEquals(message, fresh.width(), live.width());
        assertEquals(message, fresh.left, live.left);
    }

    @Test public void leftOpeningChildFollowsItsWideningParent() throws Exception { tablet(true, true); }
    @Test public void rightOpeningChildFollowsItsWideningParent() throws Exception { tablet(false, true); }
    @Test public void leftChildOpenedAfterAnswerStaysBesideParent() throws Exception { tablet(true, false); }
    @Test public void rightChildOpenedAfterAnswerStaysBesideParent() throws Exception { tablet(false, false); }

    private void tablet(boolean right, boolean alreadyOpen) throws Exception {
        mount(true, right);
        show("Loading…");
        Rect original = bounds(0);
        if (alreadyOpen) openChild();
        answer(LONG_LABEL);
        if (!alreadyOpen) openChild();
        Rect parent = bounds(0), child = bounds(1);
        String message = "original=" + original + ", parent=" + parent + ", child=" + child + ", frame=" + frame;
        assertTrue(message, parent.width() > original.width());
        assertTrue(message, frame.contains(parent) && frame.contains(child));
        assertFalse(message, Rect.intersects(parent, child));
        assertEquals(message, right ? parent.left : parent.right, right ? child.right : child.left);
    }

    @Test public void wideNestedMenusShareTheAvailableWidth() throws Exception {
        mount(true, false);
        instrumentation.runOnMainSync(() -> {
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
        answer("c".repeat(90));
        Rect root = bounds(0), branch = bounds(1), child = bounds(2);
        String message = "menus " + root + ", " + branch + ", " + child + " in " + frame;
        assertTrue(message, frame.contains(root) && frame.contains(branch) && frame.contains(child));
        assertFalse(message, Rect.intersects(root, branch) || Rect.intersects(branch, child) || Rect.intersects(root, child));
    }

    private void phoneSubmenu(boolean right, boolean rtl, String label) throws Exception {
        mount(false, right);
        instrumentation.runOnMainSync(() -> {
            int dir = rtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
            anchor.getRootView().setLayoutDirection(dir);
            anchor.setLayoutDirection(dir);
        });
        settle();
        instrumentation.runOnMainSync(() ->
                assertEquals(rtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR, anchor.getLayoutDirection()));
        show("Loading…", label);
        answer(LONG_LABEL);
        replaceWindow(0, () -> assertTrue(popup.getMenu().performIdentifierAction(1, 0)));
        Rect updated = bounds(0);
        replaceWindow(0, () -> popup.getMenu().getItem(0).getSubMenu().close());
        show(LONG_LABEL, label);
        replaceWindow(0, () -> assertTrue(popup.getMenu().performIdentifierAction(1, 0)));
        Rect fresh = bounds(0);
        assertEquals("post-fade bounds of " + label, fresh, updated);
    }

    @Test public void shortLeft() throws Exception { phoneSubmenu(false, false, "Save"); }
    @Test public void shortRight() throws Exception { phoneSubmenu(true, false, "Save"); }
    @Test public void longLeft() throws Exception { phoneSubmenu(false, false, LONG_LABEL); }
    @Test public void longRight() throws Exception { phoneSubmenu(true, false, LONG_LABEL); }
    @Test public void shortLeftRtl() throws Exception { phoneSubmenu(false, true, "Save"); }
    @Test public void shortRightRtl() throws Exception { phoneSubmenu(true, true, "Save"); }
    @Test public void longLeftRtl() throws Exception { phoneSubmenu(false, true, LONG_LABEL); }
    @Test public void longRightRtl() throws Exception { phoneSubmenu(true, true, LONG_LABEL); }

    @Test public void siblingReplacesThePreviousColumnWithoutAGap() throws Exception {
        mount(true, false);
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext());
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().addSubMenu(0, 1, 0, "One").add("Archive project");
            popup.getMenu().addSubMenu(0, 2, 0, "Two").add("Save");
            row = popup.getMenu().add("Loading…");
            popup.show();
        });
        settle();
        answer("Done");
        openChild();
        replaceWindow(1, () -> {
            MotionEvent outside = MotionEvent.obtain(0, 1, MotionEvent.ACTION_OUTSIDE, -1, -1, 0);
            windows.lists.get(1).getRootView().dispatchTouchEvent(outside);
            outside.recycle();
            assertTrue(popup.getMenu().performIdentifierAction(2, 0));
        });
        Rect parent = bounds(0), child = bounds(1);
        assertEquals("after switching " + parent + " and " + child, parent.right, child.left);
    }

    @Test public void portraitTabletRetainsFrameworkDialogWidth() throws Exception {
        mount(800, 1280, false);
        String label = "a".repeat(60);
        show(label);
        Rect before = bounds(0);
        assertTrue("tablet title should exceed half the display " + before, before.width() > 400);
        answer(label + "!");
        assertTrue("tablet menu shrank from " + before + " to " + bounds(0), bounds(0).width() >= before.width());
    }

    @Test public void cascadeStaysStillDuringAppRelayouts() throws Exception {
        mount(true, false);
        show("Loading…");
        openChild();
        answer(LONG_LABEL);
        Rect parent = bounds(0), child = bounds(1);
        CountDownLatch done = new CountDownLatch(1);
        java.util.concurrent.atomic.AtomicBoolean cancelled = new java.util.concurrent.atomic.AtomicBoolean();
        int[] jumps = {0};
        try {
            instrumentation.runOnMainSync(() -> anchor.postOnAnimation(new Runnable() {
                int remaining = 108;
                @Override public void run() {
                    if (cancelled.get()) return;
                    if (!parent.equals(onScreen(0)) || !child.equals(onScreen(1))) jumps[0]++;
                    if (--remaining == 0) { done.countDown(); return; }
                    anchor.getRootView().requestLayout();
                    windows.lists.get(0).requestLayout();
                    anchor.postOnAnimation(this);
                }
            }));
            assertTrue("frame samples", done.await(45, TimeUnit.SECONDS));
        } finally {
            cancelled.set(true);
        }
        assertEquals("misaligned frames during 108 layouts", 0, jumps[0]);
    }

    @Test public void tallFlippedSubmenuStaysInsideTheFrame() throws Exception {
        mount(true, false);
        instrumentation.runOnMainSync(() -> {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.gravity = Gravity.BOTTOM | Gravity.LEFT;
            lp.bottomMargin = lp.leftMargin;
            anchor.setLayoutParams(lp);
        });
        settle();
        instrumentation.runOnMainSync(() -> anchor.getWindowVisibleDisplayFrame(frame));
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext());
            popup = new PopupMenu(windows, anchor);
            row = popup.getMenu().add("Loading…");
            android.view.SubMenu more = popup.getMenu().addSubMenu(0, 1, 0, "More");
            for (int i = 0; i < 8; i++) more.add(LONG_LABEL);
            popup.show();
        });
        settle();
        openChild();
        answer(LONG_LABEL);
        Rect parent = bounds(0), child = bounds(1);
        String message = "parent=" + parent + " child=" + child + " frame=" + frame;
        assertTrue(message, frame.contains(parent) && frame.contains(child));
        assertTrue(message, child.height() > parent.height() / 2);
        CountDownLatch done = new CountDownLatch(1);
        java.util.concurrent.atomic.AtomicBoolean cancelled = new java.util.concurrent.atomic.AtomicBoolean();
        int[] jumps = {0};
        try {
            instrumentation.runOnMainSync(() -> anchor.postOnAnimation(new Runnable() {
                int remaining = 108;
                @Override public void run() {
                    if (cancelled.get()) return;
                    if (!parent.equals(onScreen(0)) || !child.equals(onScreen(1))) jumps[0]++;
                    if (--remaining == 0) { done.countDown(); return; }
                    anchor.getRootView().requestLayout();
                    windows.lists.get(0).requestLayout();
                    anchor.postOnAnimation(this);
                }
            }));
            assertTrue("frame samples", done.await(45, TimeUnit.SECONDS));
        } finally {
            cancelled.set(true);
        }
        assertEquals("misaligned frames during 108 layouts " + message, 0, jumps[0]);
    }

    @Test public void popupPanelIsNotTheApplicationWindowOrigin() throws Exception {
        mount(false, true);
        instrumentation.runOnMainSync(() -> {
            View content = new View(anchor.getContext());
            panel = new PopupWindow(content, 120, 100, false);
            panel.showAtLocation(anchor, Gravity.TOP | Gravity.LEFT, frame.width() / 2, frame.centerY());
            anchor = content;
        });
        checkOffsetAnchor();
    }

    @Test public void dialogOriginIsRespected() throws Exception {
        mount(false, false);
        scenario.onActivity(activity -> {
            dialog = new Dialog(activity);
            anchor = new View(dialog.getContext());
            dialog.setContentView(anchor);
            dialog.show();
            dialog.getWindow().setLayout(280, 300);
        });
        checkOffsetAnchor();
    }

    private void checkOffsetAnchor() throws Exception {
        settle();
        show("Loading…");
        answer("a".repeat(60));
        Rect updated = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        show("a".repeat(60));
        Rect fresh = bounds(0);
        assertTrue("outside frame " + updated + " in " + frame, frame.contains(updated));
        assertEquals("offset anchor " + fresh + " vs " + updated, fresh.left, updated.left);
        assertEquals(fresh.width(), updated.width());
    }

    @Test public void exitingRootReopenAndDismissCleansUpOriginProbeOnApi35() throws Exception {
        // P2-1 live Android 15: dismissing an active popup while an earlier popup is still attached
        // with FLAG_NOT_TOUCHABLE must clear originProbe with zero WindowInspector leaks.
        mount(false, false);
        scenario.onActivity(activity -> {
            dialog = new Dialog(activity);
            anchor = new View(dialog.getContext());
            dialog.setContentView(anchor);
            dialog.show();
            dialog.getWindow().setLayout(280, 300);
        });
        settle();
        View[] firstRoot = new View[1], firstProbe = new View[1], secondProbe = new View[1];
        PopupMenu[] second = new PopupMenu[1];
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor) {
                @Override boolean forceOriginProbe() { return true; }
            };
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().add("First");
            popup.show();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            firstRoot[0] = windows.lists.get(0).getRootView();
            firstProbe[0] = windows.originProbe;
            assertTrue("first originProbe attached", firstProbe[0] != null && firstProbe[0].isAttachedToWindow());
            android.view.WindowManager.LayoutParams lp0 =
                    (android.view.WindowManager.LayoutParams) firstRoot[0].getLayoutParams();
            lp0.flags |= android.view.WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            windows.onGlobalLayout();
            assertTrue("probe cleared when first popup begins exit", windows.originProbe == null);
            second[0] = new PopupMenu(windows, anchor);
            second[0].getMenu().add("Second");
            second[0].show();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            secondProbe[0] = windows.originProbe;
            assertTrue("second originProbe attached", secondProbe[0] != null && secondProbe[0].isAttachedToWindow());
            second[0].dismiss();
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            assertTrue("originProbe cleared even while exiting first popup remains attached", windows.originProbe == null);
            java.util.List<View> globals = android.view.inspector.WindowInspector.getGlobalWindowViews();
            assertFalse("first probe must not leak", globals.contains(firstProbe[0]));
            assertFalse("second probe must not leak", globals.contains(secondProbe[0]));
        });
    }
}
