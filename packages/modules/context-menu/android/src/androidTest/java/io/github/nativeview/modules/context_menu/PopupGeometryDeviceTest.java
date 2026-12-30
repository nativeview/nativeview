package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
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
import android.view.View;
import android.widget.FrameLayout;
import android.widget.PopupMenu;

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
    private View anchor;
    private final Rect frame = new Rect();
    private PopupLists windows;
    private PopupMenu popup;
    private MenuItem row;

    private void mount(boolean tablet, boolean right) throws Exception {
        scenario = ActivityScenario.launch(Activity.class);
        scenario.onActivity(activity -> {
            FrameLayout root;
            if (tablet) {
                sink = ImageReader.newInstance(1280, 800, PixelFormat.RGBA_8888, 2);
                sink.setOnImageAvailableListener(reader -> {
                    Image image = reader.acquireLatestImage();
                    if (image != null) image.close();
                }, new Handler(Looper.getMainLooper()));
                display = activity.getSystemService(DisplayManager.class).createVirtualDisplay(
                        "Menu tablet", 1280, 800, 160, sink.getSurface(),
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
        if (tablet) assertEquals(1280, frame.width());
    }

    private void show(String title) throws Exception {
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext());
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().addSubMenu(0, 1, 0, "More").add("Archive project");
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
        instrumentation.runOnMainSync(() -> {
            assertTrue("menu " + i + " missing", windows.lists.size() > i);
            // The content animates from the trigger. Read actual window bounds throughout.
            View list = windows.lists.get(i).getRootView();
            int[] p = new int[2];
            list.getLocationOnScreen(p);
            bounds.set(p[0], p[1], p[0] + list.getWidth(), p[1] + list.getHeight());
        });
        return bounds;
    }

    @After public void close() {
        instrumentation.runOnMainSync(() -> {
            if (popup != null) popup.dismiss();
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
}
