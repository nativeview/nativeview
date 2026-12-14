package io.github.nativeview.modules.widgets;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * Zero-AndroidX {@link BroadcastReceiver} for background interactive action buttons on Android
 * Live Update notifications. Emits {@code live_activity_action(activityId, actionId, url)} to
 * {@link NvWidgetsHost} and any registered {@link ActionListener}.
 */
public final class NvLiveUpdateActionReceiver extends BroadcastReceiver {
    public static final String ACTION_LIVE_UPDATE_ACTION =
            "io.github.nativeview.modules.widgets.ACTION_LIVE_UPDATE_ACTION";

    /** Optional process-local listener for Java/Kotlin apps and tests observing Live Update actions. */
    @FunctionalInterface
    public interface ActionListener {
        void onAction(String activityId, String actionId, String url);
    }

    private static volatile ActionListener listener;

    /** Registers (or clears with {@code null}) a Java-side listener for Live Update action taps. */
    public static void setActionListener(ActionListener next) {
        listener = next;
    }

    /** Dispatches a validated action event to both native Direct-FFI and any Java listener. */
    static void dispatchAction(String activityId, String actionId, String url) {
        NvWidgetsHost.notifyLiveActivityAction(activityId, actionId, url);
        final ActionListener cb = listener;
        if (cb != null) {
            cb.onAction(activityId, actionId, url);
        }
    }

    @Override
    public void onReceive(Context context, Intent intent) {
        if (context == null || intent == null) return;
        if (!ACTION_LIVE_UPDATE_ACTION.equals(intent.getAction())) return;

        final String activityId = intent.getStringExtra(NvLiveUpdateManager.EXTRA_ACTIVITY_ID);
        final String actionId = intent.getStringExtra(LiveUpdateIntents.EXTRA_LIVE_ACTION_ID);
        final String url = intent.getStringExtra(LiveUpdateIntents.EXTRA_LIVE_UPDATE_URL);

        if (activityId == null || activityId.trim().isEmpty()
                || actionId == null || actionId.trim().isEmpty()) {
            return;
        }
        dispatchAction(activityId, actionId, url);
    }
}
