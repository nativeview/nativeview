package io.github.nativeview.modules.context_menu;

import android.os.Build;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inspector.WindowInspector;
import android.widget.AdapterView;
import android.widget.ListView;

import io.github.nativeview.android.NvScrubHaptics;
import io.github.nativeview.host.EventSink;
import io.github.nativeview.host.PointerScrub;
import io.github.nativeview.host.generated.NvAbi;

import java.util.List;

/**
 * Keeps the finger (or mouse button) that opened a {@link android.widget.PopupMenu} scrubbing over
 * it. The touch stream stays with the view it started on, so the popup's rows and the accessory
 * windows are hit-tested here, in screen pixels, on every sample.
 *
 * <p>{@code PopupMenu} keeps its lists private; they are found among the process's windows (API 29+,
 * earlier only accessories are targets) and driven through the hover highlight and item click they
 * already implement for a mouse.
 */
final class MenuScrub implements PointerScrub.Menu, View.OnTouchListener {
    /** Finds accessory controls. */
    interface Accessories {
        int count();

        /** The interactive accessory's root, or {@code null}. */
        View root(int index);

        int nodeIdOf(View view);
    }

    private static final int ROW_BITS = 12;

    private final View trigger;
    private final Accessories accessories;
    private final PointerScrub scrub = new PointerScrub(this);
    private final int[] loc = new int[2];
    private float density = 1f;
    private int pointerId = -1;
    private int pointerType;
    private float lastX;
    private float lastY;
    private int highlightedRow;

    MenuScrub(View trigger, Accessories accessories) {
        this.trigger = trigger;
        this.accessories = accessories;
    }

    /** The menu opened: scrubs with the pointer that is down on the trigger, if any. */
    void begin(EventSink sink, float density) {
        if (pointerId < 0) return;
        this.density = density > 0f ? density : 1f;
        if (trigger.getParent() != null) trigger.getParent().requestDisallowInterceptTouchEvent(true);
        scrub.begin(sink, pointerId, pointerType, now(), dp(lastX), dp(lastY));
    }

    void cancel() {
        scrub.cancel();
    }

    /** Observes the trigger's touch stream without consuming it. */
    @Override
    public boolean onTouch(View v, MotionEvent ev) {
        final int action = ev.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            pointerId = ev.getPointerId(0);
            final int tool = ev.getToolType(0);
            pointerType = tool == MotionEvent.TOOL_TYPE_MOUSE ? NvAbi.POINTER_TYPE_MOUSE
                    : tool == MotionEvent.TOOL_TYPE_STYLUS ? NvAbi.POINTER_TYPE_PEN : NvAbi.POINTER_TYPE_TOUCH;
        } else if (action == MotionEvent.ACTION_POINTER_DOWN) {
            scrub.secondPointer(ev.getPointerId(ev.getActionIndex()), now(ev));
        }
        final int index = ev.findPointerIndex(pointerId);
        if (index < 0) return false;
        v.getLocationOnScreen(loc);
        lastX = loc[0] + ev.getX(index);
        lastY = loc[1] + ev.getY(index);
        final boolean lifted = action == MotionEvent.ACTION_UP
                || (action == MotionEvent.ACTION_POINTER_UP && index == ev.getActionIndex());
        if (lifted) {
            pointerId = -1;
            scrub.up(now(ev), dp(lastX), dp(lastY));
        } else if (action == MotionEvent.ACTION_CANCEL) {
            pointerId = -1;
            scrub.cancel();
        } else if (action == MotionEvent.ACTION_MOVE) {
            scrub.move(now(ev), dp(lastX), dp(lastY));
        }
        return false;
    }

    private float dp(float px) {
        return px / density;
    }

    private static long now() {
        return android.os.SystemClock.uptimeMillis() * 1000L;
    }

    private static long now(MotionEvent ev) {
        return ev.getEventTime() * 1000L;
    }

    @Override
    public void hitTest(float x, float y, PointerScrub.Target out) {
        final float px = x * density;
        final float py = y * density;
        for (int i = accessories.count() - 1; i >= 0; i--) {
            final View root = accessories.root(i);
            if (root == null) continue;
            out.nodeId = controlAt(root, px, py);
            if (out.nodeId != 0) return;
        }
        out.row = rowAt(px, py);
    }

    /** The node of the deepest enabled clickable view under the point (0: none). */
    private int controlAt(View v, float px, float py) {
        if (v.getVisibility() != View.VISIBLE || !v.isEnabled() || !contains(v, px, py)) return 0;
        if (v instanceof ViewGroup) {
            final ViewGroup group = (ViewGroup) v;
            for (int i = group.getChildCount() - 1; i >= 0; i--) {
                final int node = controlAt(group.getChildAt(i), px, py);
                if (node != 0) return node;
            }
        }
        return v.isClickable() ? accessories.nodeIdOf(v) : 0;
    }

    private boolean contains(View v, float px, float py) {
        v.getLocationOnScreen(loc);
        return px >= loc[0] && px < loc[0] + v.getWidth() && py >= loc[1] && py < loc[1] + v.getHeight();
    }

    /** {@code window index << ROW_BITS | position + 1} of the enabled row under the point. */
    private int rowAt(float px, float py) {
        if (Build.VERSION.SDK_INT < 29) return 0;
        final List<View> windows = WindowInspector.getGlobalWindowViews();
        for (int w = windows.size() - 1; w >= 0; w--) {
            final ListView list = menuList(windows.get(w));
            if (list == null || !contains(list, px, py)) continue;
            final int position = list.pointToPosition((int) (px - loc[0]), (int) (py - loc[1]));
            // The row's view carries the item's state; the menu adapter reports every row enabled.
            final View row = position == AdapterView.INVALID_POSITION ? null : rowView(list, position);
            return row != null && row.isEnabled() ? (w << ROW_BITS) | (position + 1) : 0;
        }
        return 0;
    }

    /** The framework menu list of a popup window ({@code MenuPopupWindow.MenuDropDownListView}). */
    private static ListView menuList(View v) {
        if (v instanceof ListView && v.getClass().getName().endsWith("MenuDropDownListView")) return (ListView) v;
        if (!(v instanceof ViewGroup)) return null;
        final ViewGroup group = (ViewGroup) v;
        for (int i = 0; i < group.getChildCount(); i++) {
            final ListView list = menuList(group.getChildAt(i));
            if (list != null) return list;
        }
        return null;
    }

    private static ListView listOf(int row) {
        if (row == 0 || Build.VERSION.SDK_INT < 29) return null;
        final List<View> windows = WindowInspector.getGlobalWindowViews();
        final int w = row >>> ROW_BITS;
        return w < windows.size() ? menuList(windows.get(w)) : null;
    }

    private static View rowView(ListView list, int position) {
        return list.getChildAt(position - list.getFirstVisiblePosition());
    }

    private static int positionOf(int row) {
        return (row & ((1 << ROW_BITS) - 1)) - 1;
    }

    @Override
    public void highlightRow(int row) {
        final ListView previous = listOf(highlightedRow);
        final ListView list = listOf(row);
        highlightedRow = row;
        if (previous != null && previous != list) hover(previous, MotionEvent.ACTION_HOVER_EXIT, -1);
        if (list != null) hover(list, MotionEvent.ACTION_HOVER_MOVE, positionOf(row));
    }

    /** Moves the list's mouse highlight to the middle of {@code position} (negative: off it). */
    private static void hover(ListView list, int action, int position) {
        final View row = position < 0 ? null : rowView(list, position);
        final float x = row == null ? -1f : row.getLeft() + row.getWidth() * 0.5f;
        final float y = row == null ? -1f : row.getTop() + row.getHeight() * 0.5f;
        final long t = android.os.SystemClock.uptimeMillis();
        final MotionEvent ev = MotionEvent.obtain(t, t, action, x, y, 0);
        ev.setSource(InputDevice.SOURCE_MOUSE);
        list.dispatchGenericMotionEvent(ev);
        ev.recycle();
    }

    @Override
    public void activateRow(int row) {
        final ListView list = listOf(row);
        final int position = positionOf(row);
        if (list == null || list.getAdapter() == null || position >= list.getAdapter().getCount()) return;
        list.performItemClick(rowView(list, position), position, list.getAdapter().getItemId(position));
    }

    @Override
    public void selectionHaptic() {
        NvScrubHaptics.selection(trigger);
    }

    @Override
    public void impactHaptic() {
        NvScrubHaptics.impact(trigger);
    }
}
