package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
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
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.PopupMenu;
import android.widget.PopupWindow;

import androidx.test.core.app.ActivityScenario;
import androidx.test.platform.app.InstrumentationRegistry;

import org.junit.After;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Shared live-window fixture for Android 15 PopupMenu geometry and move instrumentation tests. */
abstract class PopupDeviceHarness {
    static final String LONG_LABEL = "Move to the shared design workspace";
    final Instrumentation instrumentation = InstrumentationRegistry.getInstrumentation();
    ActivityScenario<Activity> scenario;
    ImageReader sink;
    VirtualDisplay display;
    Presentation presentation;
    PopupWindow panel;
    Dialog dialog;
    View anchor;
    final Rect frame = new Rect();
    PopupLists windows;
    PopupMenu popup;
    MenuItem row;

    final void mount(boolean tablet, boolean right) throws Exception {
        mount(tablet ? 1280 : 0, 800, right);
    }

    final void mount(int width, int height, boolean right) throws Exception {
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
                        DisplayManager.VIRTUAL_DISPLAY_FLAG_PRESENTATION
                                | DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY);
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

    final void show(String title) throws Exception { show(title, "Archive project"); }

    final void show(String title, String childLabel) throws Exception {
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext());
            popup = new PopupMenu(windows, anchor);
            popup.getMenu().addSubMenu(0, 1, 0, "More").add(childLabel);
            row = popup.getMenu().add(title);
            popup.show();
        });
        settle();
    }

    final void answer(String title) throws Exception {
        instrumentation.runOnMainSync(() -> {
            row.setTitle(title);
            windows.remeasure(anchor);
        });
        settle();
    }

    final void openChild() throws Exception {
        instrumentation.runOnMainSync(() -> assertTrue(popup.getMenu().performIdentifierAction(1, 0)));
        settle();
    }

    final void settle() throws Exception {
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

    final Rect bounds(int i) {
        Rect bounds = new Rect();
        instrumentation.runOnMainSync(() -> bounds.set(onScreen(i)));
        return bounds;
    }

    final Rect onScreen(int i) {
        assertTrue("menu " + i + " missing", windows.lists.size() > i);
        View decor = windows.lists.get(i).getRootView();
        int[] p = new int[2];
        decor.getLocationOnScreen(p);
        return new Rect(p[0], p[1], p[0] + decor.getWidth(), p[1] + decor.getHeight());
    }

    final void replaceWindow(int index, Runnable change) throws Exception {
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

    final void placeDialog(int x, int y) {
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

    final void moveDialog(int x) throws Exception {
        instrumentation.runOnMainSync(() -> {
            Window window = dialog.getWindow();
            WindowManager.LayoutParams lp = window.getAttributes();
            lp.x = x;
            window.setAttributes(lp);
        });
        settle();
    }

    final void moveDialog(int x, int y) throws Exception {
        instrumentation.runOnMainSync(() -> {
            Window window = dialog.getWindow();
            WindowManager.LayoutParams lp = window.getAttributes();
            lp.x = x;
            lp.y = y;
            window.setAttributes(lp);
        });
        settle();
    }

    final void movePresentation(int x, int y) throws Exception {
        instrumentation.runOnMainSync(() -> {
            Window window = presentation.getWindow();
            WindowManager.LayoutParams lp = window.getAttributes();
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            lp.x = x;
            lp.y = y;
            window.setAttributes(lp);
        });
        settle();
    }

    final Rect dialogBounds() {
        Rect bounds = new Rect();
        instrumentation.runOnMainSync(() -> {
            View decor = dialog.getWindow().getDecorView();
            int[] p = new int[2];
            decor.getLocationOnScreen(p);
            bounds.set(p[0], p[1], p[0] + decor.getWidth(), p[1] + decor.getHeight());
        });
        return bounds;
    }

    @After public final void close() {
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
}
