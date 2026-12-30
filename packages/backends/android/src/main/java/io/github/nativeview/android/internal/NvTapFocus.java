package io.github.nativeview.android.internal;

import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewParent;

/**
 * Focuses what a finger taps. Android spends the tap that focuses a touch-focusable view on the focus and drops its click,
 * so the view takes the focus before it handles the release.
 *
 * <p>The surface does that {@linkplain #before before} its app hears of the release, as a browser focuses before the click:
 * what the app focuses in answer, such as the field of a new row, keeps the focus.
 */
public final class NvTapFocus {
    /** The view every touch passes before the views in it and before the app. */
    public interface Surface {
        NvTapFocus tapFocus();
    }

    private View pressed;
    private int finger;
    private boolean released;

    /** The surface got {@code ev}: neither its views nor the app know of it. */
    public void before(MotionEvent ev) {
        final int action = ev.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) pressed = null;
        if (action != MotionEvent.ACTION_UP && action != MotionEvent.ACTION_POINTER_UP) return;
        final View v = pressed;
        if (v == null || ev.getPointerId(ev.getActionIndex()) != finger) return;
        released = true;
        if (canFocus(v) && v.isAttachedToWindow() && !v.isFocused()) v.requestFocus();
    }

    /**
     * Hands {@code ev} to {@code v} before the view handles it. {@code true} if the tap focused the view already and the app
     * moved the focus since: the view would take it back, so it is not touch-focusable until {@link #handled}.
     */
    public static boolean touched(View v, MotionEvent ev) {
        final NvTapFocus tap = canFocus(v) ? of(v) : null;
        if (tap == null) return false;
        switch (ev.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                tap.pressed = v;
                tap.finger = ev.getPointerId(0);
                tap.released = false;
                return false;
            case MotionEvent.ACTION_MOVE:
                if (tap.pressed == v && !tap.isOver(v, ev)) tap.pressed = null;
                return false;
            case MotionEvent.ACTION_CANCEL:
                tap.pressed = null;
                return false;
            case MotionEvent.ACTION_UP:
                if (tap.pressed != v || !tap.released || v.isFocused()) return false;
                v.setFocusableInTouchMode(false);
                return true;
            default:
                return false;
        }
    }

    /** {@code v} handled the event that {@link #touched} answered with {@code hidden}: returns {@code result}. */
    public static boolean handled(View v, boolean hidden, boolean result) {
        if (hidden) v.setFocusableInTouchMode(true);
        return result;
    }

    private static boolean canFocus(View v) {
        return v.isClickable() && v.isEnabled() && v.isFocusableInTouchMode();
    }

    private static NvTapFocus of(View v) {
        ViewParent p = v.getParent();
        while (p != null && !(p instanceof Surface)) p = p.getParent();
        return p != null ? ((Surface) p).tapFocus() : null;
    }

    /** As far around {@code v} as Android still takes it for a press. */
    private boolean isOver(View v, MotionEvent ev) {
        final int i = ev.findPointerIndex(finger);
        if (i < 0) return true;
        final float slop = ViewConfiguration.get(v.getContext()).getScaledTouchSlop();
        final float x = ev.getX(i), y = ev.getY(i);
        return x >= -slop && y >= -slop && x < v.getWidth() + slop && y < v.getHeight() + slop;
    }
}
