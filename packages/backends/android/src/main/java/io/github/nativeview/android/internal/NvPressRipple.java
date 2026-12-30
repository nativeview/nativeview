package io.github.nativeview.android.internal;

import android.content.res.ColorStateList;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.RippleDrawable;
import android.util.StateSet;
import android.view.View;

/**
 * The ripple of a press, and the tint of the focus for people with a keyboard. A plain {@link RippleDrawable} also tints
 * what has the focus after a touch, or a pointer on it. A tap leaves the focus on a box, so the tint would stay there.
 */
final class NvPressRipple extends RippleDrawable {
    private static final int[] IDLE = {android.R.attr.state_enabled};
    private static final int[] FOCUSED = {
        android.R.attr.state_enabled, android.R.attr.state_focused, android.R.attr.state_window_focused,
    };
    private static final int[] PRESSED = {android.R.attr.state_enabled, android.R.attr.state_pressed};

    private final View box;

    NvPressRipple(View box, ColorStateList color, Drawable mask) {
        super(color, null, mask);
        this.box = box;
    }

    @Override
    protected boolean onStateChange(int[] states) {
        boolean isEnabled = false, isFocused = false, isPressed = false, isInFront = false;
        for (final int state : states) {
            isEnabled |= state == android.R.attr.state_enabled;
            isFocused |= state == android.R.attr.state_focused;
            isPressed |= state == android.R.attr.state_pressed;
            isInFront |= state == android.R.attr.state_window_focused;
        }
        final int[] shown;
        if (!isEnabled) shown = StateSet.NOTHING;
        else if (isPressed) shown = PRESSED;
        else shown = isFocused && isInFront && box != null && !box.isInTouchMode() ? FOCUSED : IDLE;
        return super.onStateChange(shown);
    }
}
