package io.github.nativeview.android;

import android.content.Context;
import android.graphics.Rect;
import android.os.Build;
import android.view.View;

/**
 * Keeps the native focus while no element should have it.
 *
 * <p>Without touch mode (a hardware keyboard, a TV), and before Android 9 with it as well, a window gives a focus that somebody
 * loses to its first view at once. If that is a text field, the app would hear that people moved there. People never move here:
 * only {@link #take} does.
 */
final class NvFocusHolderView extends View {
    NvFocusHolderView(Context context) {
        super(context);
        setFocusable(false);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    /** Takes the focus, except where nobody gets one that is lost. Returns whether this has it. */
    boolean take() {
        final boolean isTouch = isInTouchMode();
        if (isTouch && !assignsLostFocus()) return false;
        setFocusable(true);
        if (isTouch) setFocusableInTouchMode(true);
        if (!isFocused() && !requestFocus()) setFocusable(false);
        return isFocused();
    }

    /** Android decides by what it is and by what the app is made for ({@code View.sAlwaysAssignFocus}). */
    private boolean assignsLostFocus() {
        return Math.min(Build.VERSION.SDK_INT, getContext().getApplicationInfo().targetSdkVersion) < Build.VERSION_CODES.P;
    }

    @Override
    protected void onFocusChanged(boolean gains, int direction, Rect previous) {
        super.onFocusChanged(gains, direction, previous);
        if (!gains) setFocusable(false);
    }
}
