package dev.nve.android;

import android.app.Activity;
import android.os.Build;
import android.view.KeyEvent;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

/**
 * Back as a close request on the runtime's {@code close_target} scene fact
 * ([INV:close-request-single-path]): Back is consumed iff the last frame's fact is non-zero, and
 * reaches the runtime as a plain {@code GoBack} key DOWN + UP, which closes that overlay (hosts
 * never send {@code close} for it). Otherwise Back keeps its system meaning (finish, predictive
 * back-to-home).
 *
 * <p>API 33+ (the manifest opts into {@code enableOnBackInvokedCallback}): an
 * {@link OnBackInvokedCallback} registered exactly while a target exists; the system no longer
 * dispatches {@code KEYCODE_BACK}. Below 33, and for {@code KEYCODE_ESCAPE} everywhere: the key
 * events, consumed iff the DOWN found a target (its UP follows the DOWN's answer: the overlay is
 * closed by then). A consumed Escape also suppresses the platform's {@code ESCAPE -> BACK}
 * fallback key, which would otherwise close a second overlay.
 */
final class NveBackCloseRequest {
    /** Sends one plain key event of Android key {@code keyCode} with {@code NVE_EVENT_FLAG_*}. */
    interface KeySink {
        void key(boolean down, int keyCode, int flags);
    }

    private final KeySink sink;
    /** API 33+ callback (typed {@code Object} so older runtimes never load the class). */
    private final Object callback;
    private final OnBackInvokedDispatcher dispatcher;
    private boolean registered;
    /** The close key whose in-flight press is consumed (decided on its DOWN), else 0. */
    private int consumedKey;

    NveBackCloseRequest(Activity activity, KeySink sink) {
        this.sink = sink;
        if (Build.VERSION.SDK_INT >= 33) {
            dispatcher = activity.getOnBackInvokedDispatcher();
            callback = (OnBackInvokedCallback) () -> {
                sink.key(true, KeyEvent.KEYCODE_BACK, 0);
                sink.key(false, KeyEvent.KEYCODE_BACK, 0);
            };
        } else {
            dispatcher = null;
            callback = null;
        }
    }

    /** Called after every applied frame with its {@code close_target} fact. */
    void update(int closeTarget) {
        if (Build.VERSION.SDK_INT < 33 || registered == (closeTarget != 0)) return;
        registered = closeTarget != 0;
        if (registered) {
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, (OnBackInvokedCallback) callback);
        } else {
            dispatcher.unregisterOnBackInvokedCallback((OnBackInvokedCallback) callback);
        }
    }

    /** Whether {@code keyCode} is a close key ({@link #onCloseKey} handles it). */
    static boolean isCloseKey(int keyCode) {
        return keyCode == KeyEvent.KEYCODE_BACK || keyCode == KeyEvent.KEYCODE_ESCAPE;
    }

    /**
     * Forwards a close-key event ({@link #isCloseKey}; {@code flags} its modifiers) and answers
     * whether it is consumed; {@code closeTarget} is the last frame's fact.
     */
    boolean onCloseKey(KeyEvent event, int closeTarget, int flags) {
        final int action = event.getAction();
        final int code = event.getKeyCode();
        if (action == KeyEvent.ACTION_DOWN && event.getRepeatCount() == 0) consumedKey = closeTarget != 0 ? code : 0;
        final boolean consume = consumedKey == code;
        if (action == KeyEvent.ACTION_DOWN || action == KeyEvent.ACTION_UP) sink.key(action == KeyEvent.ACTION_DOWN, code, flags);
        if (action == KeyEvent.ACTION_UP && consume) consumedKey = 0;
        return consume;
    }

    /** Drops the callback (activity teardown). */
    void close() {
        update(0);
    }
}
