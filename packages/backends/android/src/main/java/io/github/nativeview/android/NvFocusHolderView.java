package io.github.nativeview.android;

import android.content.Context;
import android.graphics.Rect;
import android.view.View;

/**
 * Keeps the native focus while no element should have it.
 *
 * <p>Without touch mode (a hardware keyboard, a TV), a window gives a focus that somebody loses to its first view at once. If
 * that is a text field, the app would hear that people moved there. People never move here: only {@link #take} does.
 */
final class NvFocusHolderView extends View {
    NvFocusHolderView(Context context) {
        super(context);
        setFocusable(false);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    /** Takes the focus, except in touch mode, where nobody gets one that is lost. Returns whether this has it. */
    boolean take() {
        if (isInTouchMode()) return false;
        setFocusable(true);
        if (!isFocused() && !requestFocus()) setFocusable(false);
        return isFocused();
    }

    @Override
    protected void onFocusChanged(boolean gains, int direction, Rect previous) {
        super.onFocusChanged(gains, direction, previous);
        if (!gains) setFocusable(false);
    }
}
