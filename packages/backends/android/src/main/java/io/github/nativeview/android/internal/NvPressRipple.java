package io.github.nativeview.android.internal;

import android.content.res.ColorStateList;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.RippleDrawable;

/**
 * The ripple of a press, and only of that. A plain {@link RippleDrawable} also tints what has the focus or a pointer on
 * it. A tap leaves the focus on a box, so the tint would stay there, and both are for the styles of the box to show.
 */
final class NvPressRipple extends RippleDrawable {
    private static final int[] IDLE = {android.R.attr.state_enabled};
    private static final int[] PRESSED = {android.R.attr.state_enabled, android.R.attr.state_pressed};

    NvPressRipple(ColorStateList color, Drawable mask) {
        super(color, null, mask);
    }

    @Override
    protected boolean onStateChange(int[] states) {
        boolean isEnabled = false, isPressed = false;
        for (final int state : states) {
            isEnabled |= state == android.R.attr.state_enabled;
            isPressed |= state == android.R.attr.state_pressed;
        }
        return super.onStateChange(isEnabled && isPressed ? PRESSED : IDLE);
    }

    /** With a keyboard, Android then marks the focus itself, as on every other box. */
    @Override
    public boolean hasFocusStateSpecified() {
        return false;
    }
}
