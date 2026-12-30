package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.os.Looper;
import android.view.MotionEvent;
import android.view.View;
import android.view.inspector.WindowInspector;
import android.widget.FrameLayout;
import android.widget.ListView;
import android.widget.PopupMenu;

import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.EventSink;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.Shadows;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;

/** {@link MenuScrub} over a real {@link PopupMenu}: which target each touch sample names. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class MenuScrubTest {
    private static final int REACTION = 77;

    /** Records samples and answers as core does once the threshold is crossed. */
    private static final class Core implements EventSink {
        final EventRingWriter ring = new EventRingWriter(ByteBuffer.allocate(256), 1);
        final EventRingReader reader = new EventRingReader();
        final List<Integer> kinds = new ArrayList<>();
        int node;
        int row;

        @Override
        public int send(FrameHost.EventWriter writer) {
            return sendEx(writer, new int[2]);
        }

        @Override
        public int sendEx(FrameHost.EventWriter writer, int[] out) {
            ring.reset();
            writer.write(ring);
            reader.attach(ring.buffer(), ring.length());
            kinds.add(reader.event(0));
            node = reader.node(0);
            row = reader.payloadU32(0, 4);
            out[1] = node != 0 || row != 0 ? NvRuntimeAbi.POINTER_OUTCOME_TARGETED : 0;
            return NvRuntimeAbi.STATUS_OK;
        }
    }

    private final Core core = new Core();
    private final List<Integer> clicked = new ArrayList<>();
    private FrameLayout trigger;
    private View reaction;
    private PopupMenu popup;
    private MenuScrub scrub;

    @Before
    public void openMenuUnderAHeldFinger() {
        final Activity activity = ActivityController.of(new Activity()).setup().get();
        final FrameLayout root = new FrameLayout(activity);
        trigger = new FrameLayout(activity);
        root.addView(trigger, new FrameLayout.LayoutParams(200, 80));
        final FrameLayout accessory = new FrameLayout(activity);
        reaction = new View(activity);
        reaction.setClickable(true);
        accessory.addView(reaction, new FrameLayout.LayoutParams(40, 40));
        final FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(120, 40);
        lp.leftMargin = 220;
        root.addView(accessory, lp);
        activity.setContentView(root);
        Shadows.shadowOf(Looper.getMainLooper()).idle();

        scrub = new MenuScrub(trigger, new MenuScrub.Accessories() {
            @Override
            public int count() {
                return 1;
            }

            @Override
            public View root(int index) {
                return accessory;
            }

            @Override
            public int nodeIdOf(View view) {
                return view == reaction ? REACTION : 0;
            }
        });
        trigger.setOnTouchListener(scrub);
        touch(MotionEvent.ACTION_DOWN, 10f, 10f);
        scrub.popup = new PopupLists(activity);
        popup = new PopupMenu(scrub.popup, trigger);
        popup.getMenu().add(0, 1, 0, "Reply");
        popup.getMenu().add(0, 2, 0, "Delete").setEnabled(false);
        popup.setOnMenuItemClickListener(item -> clicked.add(item.getItemId()));
        popup.show();
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        scrub.begin(core, 1f);
    }

    private void touch(int action, float x, float y) {
        final MotionEvent ev = MotionEvent.obtain(0L, 16L, action, x, y, 0);
        trigger.dispatchTouchEvent(ev);
        ev.recycle();
    }

    private static ListView menuList() {
        for (View window : WindowInspector.getGlobalWindowViews()) {
            final ListView list = findList(window);
            if (list != null) return list;
        }
        throw new AssertionError("no popup menu list");
    }

    private static ListView findList(View v) {
        if (v instanceof ListView) return (ListView) v;
        if (!(v instanceof android.view.ViewGroup)) return null;
        for (int i = 0; i < ((android.view.ViewGroup) v).getChildCount(); i++) {
            final ListView list = findList(((android.view.ViewGroup) v).getChildAt(i));
            if (list != null) return list;
        }
        return null;
    }

    /** Drags the finger to the middle of {@code target}, wherever its window is. */
    private void dragTo(View target) {
        final int[] to = new int[2];
        final int[] from = new int[2];
        target.getLocationOnScreen(to);
        trigger.getLocationOnScreen(from);
        touch(MotionEvent.ACTION_MOVE, to[0] - from[0] + target.getWidth() / 2f, to[1] - from[1] + target.getHeight() / 2f);
    }

    @Test
    public void namesTheControlUnderTheFingerAndLeavesItsPressToCore() {
        dragTo(reaction);
        assertEquals(REACTION, core.node);
        touch(MotionEvent.ACTION_UP, 0f, 0f);
        assertEquals(List.of(NvAbi.INTERACTION_EVENT_POINTER_DOWN, NvAbi.INTERACTION_EVENT_POINTER_MOVE,
                NvAbi.INTERACTION_EVENT_POINTER_UP), core.kinds);
        assertTrue(clicked.isEmpty());
    }

    @Test
    public void anEnabledRowIsHighlightedAndClickedOnceOnRelease() {
        final ListView list = menuList();
        final View row = list.getChildAt(0);
        dragTo(row);
        assertEquals(0, core.node);
        assertNotEquals(0, core.row);
        final int token = core.row;
        dragTo(row);
        assertEquals("a row keeps its token", token, core.row);
        dragTo(list.getChildAt(1));
        assertEquals("a disabled row is no target", 0, core.row);
        dragTo(row);
        final int[] to = new int[2];
        final int[] from = new int[2];
        row.getLocationOnScreen(to);
        trigger.getLocationOnScreen(from);
        touch(MotionEvent.ACTION_UP, to[0] - from[0] + 5f, to[1] - from[1] + 5f);
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        assertEquals(List.of(1), clicked);
    }

    @Test
    public void aCancelledStreamEndsWithoutActivation() {
        dragTo(menuList().getChildAt(0));
        touch(MotionEvent.ACTION_CANCEL, 0f, 0f);
        assertEquals(Integer.valueOf(NvAbi.INTERACTION_EVENT_POINTER_CANCEL), core.kinds.get(core.kinds.size() - 1));
        final int sent = core.kinds.size();
        touch(MotionEvent.ACTION_UP, 0f, 0f);
        assertEquals("the scrub is over", sent, core.kinds.size());
        assertTrue(clicked.isEmpty());
        assertFalse(core.kinds.contains(NvAbi.INTERACTION_EVENT_POINTER_UP));
    }

    @Test
    public void aSecondFingerEndsWithoutActivation() {
        dragTo(menuList().getChildAt(0));
        final MotionEvent.PointerProperties[] ids = {new MotionEvent.PointerProperties(), new MotionEvent.PointerProperties()};
        final MotionEvent.PointerCoords[] at = {new MotionEvent.PointerCoords(), new MotionEvent.PointerCoords()};
        ids[1].id = 1;
        final MotionEvent ev = MotionEvent.obtain(0L, 16L,
                MotionEvent.ACTION_POINTER_DOWN | (1 << MotionEvent.ACTION_POINTER_INDEX_SHIFT),
                2, ids, at, 0, 0, 1f, 1f, 0, 0, 0, 0);
        trigger.dispatchTouchEvent(ev);
        ev.recycle();
        final int sent = core.kinds.size();
        dragTo(menuList().getChildAt(0));
        touch(MotionEvent.ACTION_UP, 0f, 0f);
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        assertEquals("the scrub is over", sent, core.kinds.size());
        assertTrue(clicked.isEmpty());
    }
}
