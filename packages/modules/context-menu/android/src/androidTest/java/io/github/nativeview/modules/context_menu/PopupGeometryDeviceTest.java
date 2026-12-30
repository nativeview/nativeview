package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.Dialog;
import android.app.Instrumentation;
import android.app.Presentation;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.MenuItem;
import android.view.MotionEvent;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.PopupMenu;
import android.widget.PopupWindow;

import androidx.test.core.app.ActivityScenario;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Real framework windows, including FLAG_LAYOUT_NO_LIMITS and cascading tablet menus. */
@RunWith(AndroidJUnit4.class)
public final class PopupGeometryDeviceTest {
    private static final String LONG_LABEL = "Move to the shared design workspace";
    private final Instrumentation instrumentation = InstrumentationRegistry.getInstrumentation();
    private ActivityScenario<Activity> scenario;
    private ImageReader sink;
    private VirtualDisplay display;
    private Presentation presentation;
    private PopupWindow panel;
    private Dialog dialog;
    private View anchor;
    private final Rect frame = new Rect();
    private PopupLists windows;
    private PopupMenu popup;
    private MenuItem row;

    private void mount(boolean tablet, boolean right) throws Exception {
        mount(tablet ? 1280 : 0, 800, right);
    }

    private void mount(int width, int height, boolean right) throws Exception {
        scenario = ActivityScenario.launch(Activity.class);
        scenario.onActivity(activity -> {
            FrameLayout root;
            if (width != 0) {
                sink = ImageReader.newInstance(width, height, PixelFormat.RGBA_8888, 2);
                sink.setOnImageAvailableListener(reader -> {
                    Image image = reader.acquireLatestImage();
                    if (image != null) image.close();
                }, new Handler(Looper.getMainLooper()));
                display = activity.getSystemService(DisplayManager.class).createVirtualDisplay(
                        "Menu tablet", width, height, 160, sink.getSurface(),
                        DisplayManager.VIRTUAL_DISPLAY_FLAG_PRESENTATION | DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY);
                presentation = new Presentation(activity, display.getDisplay());
                root = new FrameLayout(presentation.getContext());
                presentation.setContentView(root);
                presentation.show();
            } else {
                root = new FrameLayout(activity);
                activity.setContentView(root);
            }
            int inset = Math.round(16 * root.getResources().getDisplayMetrics().density);
            anchor = new View(root.getContext());
            FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(inset * 3, inset * 3,
                    Gravity.CENTER_VERTICAL | (right ? Gravity.RIGHT : Gravity.LEFT));
            lp.leftMargin = lp.rightMargin = inset;
            root.addView(anchor, lp);
        });
        settle();
        instrumentation.runOnMainSync(() -> anchor.getWindowVisibleDisplayFrame(frame));
        assertTrue("host frame " + frame, frame.width() > 0 && frame.width() <= 4096);
        if (width != 0) assertEquals(width, frame.width());
    }

    private void show(String title) throws Exception { show(title, "Archive project"); }

    private void show(String title, String childLabel) throws Exception {
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext());
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().addSubMenu(0, 1, 0, "More").add(childLabel);
            row = popup.getMenu().add(title);
            popup.show();
        });
        settle();
    }

    private void answer(String title) throws Exception {
        instrumentation.runOnMainSync(() -> {
            row.setTitle(title);
            windows.remeasure(anchor);
        });
        settle();
    }

    private void openChild() throws Exception {
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(1, 0)));
        settle();
    }

    private void settle() throws Exception {
        instrumentation.waitForIdleSync();
        CountDownLatch laidOut = new CountDownLatch(1);
        // Each cascading window can realign its own child during layout. Allow a layout
        // and a committed frame per level before reading their on-screen coordinates.
        instrumentation.runOnMainSync(() -> anchor.postOnAnimation(new Runnable() {
            int levels = windows == null ? 1 : Math.max(1, windows.lists.size());
            @Override public void run() {
                anchor.postOnAnimation(--levels == 0 ? laidOut::countDown : () -> anchor.postOnAnimation(this));
            }
        }));
        assertTrue("waiting for native layouts", laidOut.await(10, TimeUnit.SECONDS));
        instrumentation.waitForIdleSync();
    }

    private Rect bounds(int i) {
        Rect bounds = new Rect();
        instrumentation.runOnMainSync(() -> bounds.set(onScreen(i)));
        return bounds;
    }

    private Rect onScreen(int i) {
        assertTrue("menu " + i + " missing", windows.lists.size() > i);
        View decor = windows.lists.get(i).getRootView();
        int[] p = new int[2];
        decor.getLocationOnScreen(p);
        return new Rect(p[0], p[1], p[0] + decor.getWidth(), p[1] + decor.getHeight());
    }

    @After public void close() {
        instrumentation.runOnMainSync(() -> {
            if (popup != null) {
                if (popup.getMenu().getItem(0).hasSubMenu()) popup.getMenu().getItem(0).getSubMenu().close();
                popup.dismiss();
            }
            if (panel != null) panel.dismiss();
            if (dialog != null) dialog.dismiss();
            if (presentation != null) presentation.dismiss();
            if (display != null) display.release();
            if (sink != null) sink.close();
        });
        if (scenario != null) scenario.close();
    }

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

    private void replaceWindow(int index, Runnable change) throws Exception {
        CountDownLatch gone = new CountDownLatch(1);
        instrumentation.runOnMainSync(() -> {
            windows.lists.get(index).addOnAttachStateChangeListener(new View.OnAttachStateChangeListener() {
                @Override public void onViewAttachedToWindow(View v) {}
                @Override public void onViewDetachedFromWindow(View v) { gone.countDown(); }
            });
            change.run();
        });
        assertTrue("outgoing popup did not finish its exit", gone.await(10, TimeUnit.SECONDS));
        settle();
    }

    private void phoneSubmenu(boolean right, boolean rtl, String label) throws Exception {
        mount(false, right);
        instrumentation.runOnMainSync(() -> anchor.setLayoutDirection(rtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR));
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
        int[] jumps = {0};
        instrumentation.runOnMainSync(() -> anchor.postOnAnimation(new Runnable() {
            int remaining = 108;
            @Override public void run() {
                if (!parent.equals(onScreen(0)) || !child.equals(onScreen(1))) jumps[0]++;
                if (--remaining == 0) { done.countDown(); return; }
                anchor.getRootView().requestLayout();
                windows.lists.get(0).requestLayout();
                anchor.postOnAnimation(this);
            }
        }));
        assertTrue("frame samples", done.await(20, TimeUnit.SECONDS));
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
        int[] jumps = {0};
        instrumentation.runOnMainSync(() -> anchor.postOnAnimation(new Runnable() {
            int remaining = 108;
            @Override public void run() {
                if (!parent.equals(onScreen(0)) || !child.equals(onScreen(1))) jumps[0]++;
                if (--remaining == 0) { done.countDown(); return; }
                anchor.getRootView().requestLayout();
                windows.lists.get(0).requestLayout();
                anchor.postOnAnimation(this);
            }
        }));
        assertTrue("frame samples", done.await(20, TimeUnit.SECONDS));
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

    private void placeDialog(int x, int y) {
        scenario.onActivity(activity -> {
            dialog = new Dialog(activity);
            anchor = new View(dialog.getContext());
            dialog.setContentView(anchor);
            dialog.show();
            Window window = dialog.getWindow();
            window.setLayout(280, 300);
            WindowManager.LayoutParams lp = window.getAttributes();
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            lp.x = x;
            lp.y = y;
            window.setAttributes(lp);
        });
    }

    private void moveDialog(int x) throws Exception {
        instrumentation.runOnMainSync(() -> {
            Window window = dialog.getWindow();
            WindowManager.LayoutParams lp = window.getAttributes();
            lp.x = x;
            window.setAttributes(lp);
        });
        settle();
    }

    private Rect dialogBounds() {
        Rect bounds = new Rect();
        instrumentation.runOnMainSync(() -> {
            View decor = dialog.getWindow().getDecorView();
            int[] p = new int[2];
            decor.getLocationOnScreen(p);
            bounds.set(p[0], p[1], p[0] + decor.getWidth(), p[1] + decor.getHeight());
        });
        return bounds;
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
}
