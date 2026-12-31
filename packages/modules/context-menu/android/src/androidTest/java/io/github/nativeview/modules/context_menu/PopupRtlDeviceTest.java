package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.graphics.Rect;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.PopupMenu;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Live Android 15 tests for real-RTL and explicit Gravity popup alignment and widening. */
@RunWith(AndroidJUnit4.class)
public final class PopupRtlDeviceTest extends PopupDeviceHarness {
    private void showGravity(String title, String childLabel, int gravity) throws Exception {
        instrumentation.runOnMainSync(() -> {
            windows = new PopupLists(anchor.getContext(), anchor, gravity);
            popup = new PopupMenu(windows, anchor, gravity);
            popup.getMenu().addSubMenu(0, 1, 0, "More").add(childLabel);
            row = popup.getMenu().add(title);
            popup.show();
        });
        settle();
    }

    private void setAnchorBox(int left, int top, int width, int height, boolean rtl) throws Exception {
        instrumentation.runOnMainSync(() -> {
            int dir = rtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
            anchor.getRootView().setLayoutDirection(dir);
            anchor.setLayoutDirection(dir);
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) anchor.getLayoutParams();
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            lp.width = width;
            lp.height = height;
            lp.leftMargin = left;
            lp.topMargin = top;
            lp.rightMargin = 0;
            anchor.setLayoutParams(lp);
        });
        settle();
        instrumentation.runOnMainSync(() ->
                assertEquals(rtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR, anchor.getLayoutDirection()));
    }

    @Test public void rtlThreeLevelTabletCascadeStaysStillDuringRelayouts() throws Exception {
        mount(true, true);
        instrumentation.runOnMainSync(() -> {
            anchor.getRootView().setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
            anchor.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
        });
        settle();
        instrumentation.runOnMainSync(() -> {
            assertEquals(View.LAYOUT_DIRECTION_RTL, anchor.getLayoutDirection());
            windows = new PopupLists(anchor.getContext(), anchor);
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

    @Test public void rtlAnchorShiftAndVerticalRelayoutKeepWidenedCascadeAligned() throws Exception {
        mount(1280, 800, false);
        // Test BOTH Gravity.START (right-aligned in RTL) and Gravity.END (left-aligned in RTL) + NO_GRAVITY.
        for (int gravity : new int[]{Gravity.NO_GRAVITY, Gravity.END, Gravity.START}) {
            setAnchorBox(760, 180, 48, 48, true);
            showGravity("Loading…", LONG_LABEL, gravity);
            answer("a".repeat(60));
            setAnchorBox(780, 180, 48, 48, true);
            Rect afterShift = bounds(0);
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
            showGravity("a".repeat(60), LONG_LABEL, gravity);
            Rect fresh = bounds(0);
            String msg = "gravity=" + gravity + " after=" + afterShift + " fresh=" + fresh + " frame=" + frame;
            assertTrue(msg, frame.contains(afterShift));
            assertEquals("widened RTL shift must match fresh " + msg, fresh, afterShift);
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
        }

        // Clamped RTL 2-level cascade under a 2 px vertical anchor tweak must not jump horizontally.
        setAnchorBox(160, 180, 48, 48, true);
        showGravity("Loading…", "b".repeat(60), Gravity.NO_GRAVITY);
        openChild();
        answer("a".repeat(60));
        Rect pBefore = bounds(0), cBefore = bounds(1);
        setAnchorBox(160, 182, 48, 48, true);
        Rect pAfter = bounds(0), cAfter = bounds(1);
        String msg2 = "pBefore=" + pBefore + " cBefore=" + cBefore + " pAfter=" + pAfter + " cAfter=" + cAfter;
        assertTrue(msg2, frame.contains(pAfter) && frame.contains(cAfter));
        assertFalse(msg2, Rect.intersects(pAfter, cAfter));
        assertEquals("2px vertical tweak must not shift RTL cascade horizontally " + msg2, pBefore.left, pAfter.left);
        assertEquals("child stays flush with parent " + msg2, cBefore.left, cAfter.left);
    }

    @Test public void rtlEqualWidthAnchorMatchesFreshOnTabletAndPhone() throws Exception {
        // Measure natural narrow popup width first on tablet, then make anchor that exact width.
        mount(1280, 800, false);
        setAnchorBox(500, 180, 48, 48, true);
        showGravity("Loading…", LONG_LABEL, Gravity.NO_GRAVITY);
        int narrowW = bounds(0).width();
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();

        for (int gravity : new int[]{Gravity.NO_GRAVITY, Gravity.END, Gravity.LEFT}) {
            setAnchorBox(500, 180, narrowW, 48, true);
            showGravity("Loading…", LONG_LABEL, gravity);
            answer("a".repeat(60));
            Rect live = bounds(0);
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
            showGravity("a".repeat(60), LONG_LABEL, gravity);
            Rect fresh = bounds(0);
            assertEquals("tablet equal-width RTL gravity=" + gravity + " live=" + live + " fresh=" + fresh, fresh, live);
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
        }
        close();

        // Phone equal-width RTL anchor.
        mount(false, false);
        setAnchorBox(200, 260, 48, 48, true);
        showGravity("Loading…", LONG_LABEL, Gravity.NO_GRAVITY);
        int phoneNarrowW = bounds(0).width();
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        setAnchorBox(200, 260, phoneNarrowW, 48, true);
        showGravity("Loading…", LONG_LABEL, Gravity.NO_GRAVITY);
        answer("a".repeat(60));
        Rect livePhone = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        showGravity("a".repeat(60), LONG_LABEL, Gravity.NO_GRAVITY);
        Rect freshPhone = bounds(0);
        assertEquals("phone equal-width RTL live=" + livePhone + " fresh=" + freshPhone, freshPhone, livePhone);
    }

    @Test public void rtlEdgeClampedAnchorMovedToCenterMatchesFreshWhenWidened() throws Exception {
        mount(1280, 800, false);
        // Right-edge-clamped NO_GRAVITY RTL anchor moved to center then widened.
        setAnchorBox(1220, 180, 48, 48, true);
        showGravity("Loading…", LONG_LABEL, Gravity.NO_GRAVITY);
        setAnchorBox(500, 180, 48, 48, true);
        answer("a".repeat(60));
        Rect liveRight = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        showGravity("a".repeat(60), LONG_LABEL, Gravity.NO_GRAVITY);
        Rect freshRight = bounds(0);
        assertEquals("right-edge-clamped RTL moved to center " + liveRight + " vs " + freshRight, freshRight, liveRight);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();

        // Left-edge-clamped Gravity.START (right-aligned in RTL) anchor moved to center then widened.
        setAnchorBox(16, 180, 48, 48, true);
        showGravity("Loading…", LONG_LABEL, Gravity.START);
        setAnchorBox(700, 180, 48, 48, true);
        answer("a".repeat(60));
        Rect liveLeft = bounds(0);
        instrumentation.runOnMainSync(() -> popup.dismiss());
        settle();
        showGravity("a".repeat(60), LONG_LABEL, Gravity.START);
        Rect freshLeft = bounds(0);
        assertEquals("left-edge-clamped RTL START moved to center " + liveLeft + " vs " + freshLeft, freshLeft, liveLeft);
    }

    @Test public void ltrEndAndRightGravityKeepRightEdgeFixedWhenWidening() throws Exception {
        mount(1280, 800, false);
        for (int gravity : new int[]{Gravity.END, Gravity.RIGHT}) {
            setAnchorBox(760, 180, 48, 48, false);
            showGravity("Loading…", LONG_LABEL, gravity);
            answer("a".repeat(60));
            Rect live = bounds(0);
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
            showGravity("a".repeat(60), LONG_LABEL, gravity);
            Rect fresh = bounds(0);
            assertEquals("LTR gravity=" + gravity + " live=" + live + " fresh=" + fresh, fresh, live);
            instrumentation.runOnMainSync(() -> popup.dismiss());
            settle();
        }
    }
}
