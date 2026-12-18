package io.github.nativeview.android.internal;

import android.app.Activity;
import android.content.Context;
import android.os.Build;
import android.view.KeyEvent;
import android.window.BackEvent;
import android.window.OnBackAnimationCallback;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;
import io.github.nativeview.host.AndroidKeys;
import io.github.nativeview.host.CloseKeyPress;
import io.github.nativeview.host.generated.NvSceneFacts;

/**
 * Back as a close request on the runtime's {@code close_target} scene fact
 * ([INV:close-request-single-path]): Back is consumed iff the last frame's fact is non-zero, and
 * reaches the runtime as a plain {@code GoBack} key DOWN + UP, which closes that overlay (hosts
 * never send {@code close} for it). Otherwise Back keeps its system meaning (finish, predictive
 * back-to-home).
 *
 * <p>API 34+: registers an {@link OnBackAnimationCallback} forwarding live predictive-back gesture
 * progress to an optional {@link PredictiveBackListener} (used by {@link NvZoomTransition} to scrub
 * active zoom destinations interactively). API 33: registers {@link OnBackInvokedCallback}. Below 33,
 * and for {@code KEYCODE_ESCAPE} everywhere: uses {@link KeyEvent} forwarding.
 */
public final class NvBackCloseRequest {
    /** Sends one plain key event of Android key {@code keyCode}; returns whether the runtime consumed it. */
    public interface KeySink {
        boolean key(boolean down, int keyCode, int flags);
    }

    /** Receives live Android 14+ (API 34+) predictive-back gesture lifecycle callbacks. */
    public interface PredictiveBackListener {
        void onBackStarted(int swipeEdge);
        void onBackProgressed(float progress, int swipeEdge, float touchX, float touchY);
        void onBackCancelled();
        void onBackInvoked();
    }

    private final KeySink sink;
    private final Activity activity;
    /** API 33+ callback (typed {@code Object} so older runtimes never load the class). */
    private final Object callback;
    private final OnBackInvokedDispatcher dispatcher;
    private PredictiveBackListener predictiveBackListener;
    private boolean registered;
    private int lastCloseTarget;
    private final CloseKeyPress press = new CloseKeyPress();

    public NvBackCloseRequest(Context context, KeySink sink) {
        this.sink = sink;
        this.activity = NvViewStyle.findActivity(context);
        if (Build.VERSION.SDK_INT >= 34 && activity != null) {
            dispatcher = activity.getOnBackInvokedDispatcher();
            callback = Api34.createCallback(this);
        } else if (Build.VERSION.SDK_INT >= 33 && activity != null) {
            dispatcher = activity.getOnBackInvokedDispatcher();
            callback = (OnBackInvokedCallback) this::handleBackInvoked;
        } else {
            dispatcher = null;
            callback = null;
        }
    }

    /** Installs or clears the optional API 34+ predictive-back gesture listener. */
    public void setPredictiveBackListener(PredictiveBackListener listener) {
        this.predictiveBackListener = listener;
    }

    void handleBackInvoked() {
        final PredictiveBackListener listener = predictiveBackListener;
        if (listener != null) listener.onBackInvoked();
        final int target = lastCloseTarget;
        final boolean consumed = onBackPressed(target);
        if (!consumed && target == 0 && activity != null) {
            setRegistered(false);
            activity.finish();
        }
    }

    PredictiveBackListener predictiveBackListener() {
        return predictiveBackListener;
    }

    /** Called after every applied frame with its {@code close_target} and {@code back_handler} facts. */
    public void update(int closeTarget, boolean hasBackHandler) {
        lastCloseTarget = closeTarget;
        setRegistered(closeTarget != 0 || hasBackHandler);
    }

    private void setRegistered(boolean want) {
        if (Build.VERSION.SDK_INT < 33 || dispatcher == null || registered == want) return;
        registered = want;
        if (registered) {
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, (OnBackInvokedCallback) callback);
        } else {
            dispatcher.unregisterOnBackInvokedCallback((OnBackInvokedCallback) callback);
        }
    }

    /** Whether {@code keyCode} is a close key ({@link #onCloseKey} handles it). */
    public static boolean isCloseKey(int keyCode) {
        return NvSceneFacts.isCloseRequestKey(AndroidKeys.key(keyCode, 0));
    }

    /**
     * Forwards a close-key event ({@link #isCloseKey}; {@code flags} its modifiers) and answers
     * whether it is consumed ({@code closeTarget != 0} or runtime returned {@code CONSUMED}).
     */
    public boolean onCloseKey(KeyEvent event, int closeTarget, int flags) {
        final int action = event.getAction();
        if (action != KeyEvent.ACTION_DOWN && action != KeyEvent.ACTION_UP) return false;
        final int code = event.getKeyCode();
        final String key = AndroidKeys.key(code, 0);
        if (action == KeyEvent.ACTION_DOWN) {
            final boolean appConsumed = sink.key(true, code, flags);
            return press.down(key, event.getRepeatCount() > 0, closeTarget, appConsumed);
        }
        final int up = press.up(key);  // an UP without a recorded DOWN is dropped
        if ((up & CloseKeyPress.UP_FORWARD) != 0) sink.key(false, code, flags);
        return (up & CloseKeyPress.UP_CONSUMED) != 0;
    }

    /** Synthesizes a single Back press ({@code GoBack} DOWN + UP) for {@code Activity.onBackPressed()}. */
    public boolean onBackPressed(int closeTarget) {
        final String key = AndroidKeys.key(KeyEvent.KEYCODE_BACK, 0);
        final boolean appConsumed = sink.key(true, KeyEvent.KEYCODE_BACK, 0);
        final boolean consumed = press.down(key, false, closeTarget, appConsumed);
        if ((press.up(key) & CloseKeyPress.UP_FORWARD) != 0) sink.key(false, KeyEvent.KEYCODE_BACK, 0);
        return consumed;
    }

    /** Drops the callback (activity teardown). */
    public void close() {
        predictiveBackListener = null;
        update(0, false);
    }

    /** Isolated API 34+ helper so older Android runtimes never verify {@link BackEvent}. */
    private static final class Api34 {
        static Object createCallback(NvBackCloseRequest owner) {
            return new OnBackAnimationCallback() {
                @Override public void onBackStarted(BackEvent backEvent) {
                    final PredictiveBackListener l = owner.predictiveBackListener();
                    if (l != null) l.onBackStarted(backEvent.getSwipeEdge());
                }

                @Override public void onBackProgressed(BackEvent backEvent) {
                    final PredictiveBackListener l = owner.predictiveBackListener();
                    if (l != null) {
                        l.onBackProgressed(
                                backEvent.getProgress(),
                                backEvent.getSwipeEdge(),
                                backEvent.getTouchX(),
                                backEvent.getTouchY());
                    }
                }

                @Override public void onBackCancelled() {
                    final PredictiveBackListener l = owner.predictiveBackListener();
                    if (l != null) l.onBackCancelled();
                }

                @Override public void onBackInvoked() {
                    owner.handleBackInvoked();
                }
            };
        }
    }
}
