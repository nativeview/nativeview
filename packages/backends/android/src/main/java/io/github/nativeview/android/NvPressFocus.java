package io.github.nativeview.android;

import android.content.Context;
import android.view.MotionEvent;
import android.view.ViewConfiguration;

import io.github.nativeview.host.FocusPress;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.OverlayFocusRestore;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * Ends what people edit when they press outside of it, as in a browser ({@link FocusPress}). In touch mode Android leaves the
 * focus, and with it the keyboard, where it is for a press on anything that takes no focus itself.
 *
 * <p>Without a focus in the surface there is nothing to end: Android and
 * {@link io.github.nativeview.android.internal.NvTapFocus} focus what people tap.
 */
final class NvPressFocus {
    private final FocusPress press;
    private final OverlayFocusRestore.FocusHost focus;
    /** What was under the mouse before the app answered the press. */
    private long underMouse;

    NvPressFocus(Context context, OverlayFocusRestore.FocusHost focus) {
        this.press = new FocusPress(tapSlop(context), ViewConfiguration.getLongPressTimeout());
        this.focus = focus;
    }

    /**
     * How far a finger moves in a tap, in pixels. Android scroll views use an integer-truncated {@code abs(delta) > mTouchSlop},
     * while the core compares floats: two pixels more let a scroll view take a drag on its axis before the core does.
     */
    static float tapSlop(Context context) { return ViewConfiguration.get(context).getScaledTouchSlop() + 2f; }

    /** The surface got {@code ev}: neither the app nor the views know of it. A finger that lifts as a press moves the focus. */
    void before(MotionEvent ev, FrameHost surface, float density) {
        final int event = eventOf(ev);
        if (event < 0) return;
        final boolean isOne = event == NvAbi.INTERACTION_EVENT_POINTER_DOWN || event == NvAbi.INTERACTION_EVENT_POINTER_UP;
        final int first = isOne ? ev.getActionIndex() : 0, end = isOne ? first + 1 : ev.getPointerCount();
        for (int i = first; i < end; i++) {
            final int type = NvOverlayPressLayer.pointerTypeOf(ev, i);
            final boolean isPress = press.before(event, ev.getPointerId(i), type, ev.getX(i), ev.getY(i), ev.getEventTime() * 1000L);
            final boolean isMouseDown = type == NvAbi.POINTER_TYPE_MOUSE && event == NvAbi.INTERACTION_EVENT_POINTER_DOWN;
            if (!isPress && !isMouseDown) continue;
            final long hit = surface != null ? surface.pressHit(ev.getX(i) / density, ev.getY(i) / density) : FrameHost.PRESS_HIT_UNKNOWN;
            if (isPress) move(surface, hit);
            else underMouse = hit;
        }
    }

    /** The core answered {@code ev} with the outcome bits {@code outcome} (0: only a native view gets it). */
    void after(MotionEvent ev, int outcome, FrameHost surface) {
        final int event = eventOf(ev);
        if (event < 0) return;
        final int button = NvOverlayPressLayer.isPrimaryPress(ev) ? 0 : 2;
        if (press.after(event, NvOverlayPressLayer.pointerTypeOf(ev, ev.getActionIndex()), button, outcome)) move(surface, underMouse);
    }

    /** A scroll view took the gesture. */
    void taken() {
        press.after(NvAbi.INTERACTION_EVENT_POINTER_MOVE, NvAbi.POINTER_TYPE_TOUCH, 0, NvRuntimeAbi.POINTER_OUTCOME_CONSUMED);
    }

    private void move(FrameHost surface, long hit) {
        final int current = focus.focusedNode();
        if (surface == null || current == 0 || hit == FrameHost.PRESS_HIT_UNKNOWN) return;
        final Integer target = surface.readScene(s -> FocusPress.target(s, (int) hit, current));
        if (target == null || target == current) return;
        if (target == 0 || !focus.focusNode(target)) focus.clearFocus();
    }

    private static int eventOf(MotionEvent ev) {
        switch (ev.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN:
                return NvAbi.INTERACTION_EVENT_POINTER_DOWN;
            case MotionEvent.ACTION_MOVE:
                return NvAbi.INTERACTION_EVENT_POINTER_MOVE;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP:
                return NvAbi.INTERACTION_EVENT_POINTER_UP;
            case MotionEvent.ACTION_CANCEL:
                return NvAbi.INTERACTION_EVENT_POINTER_CANCEL;
            default:
                return -1;
        }
    }
}
