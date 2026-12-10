package io.github.nativeview.notifications;

import android.app.RemoteInput;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;

/**
 * Pure framework {@link BroadcastReceiver} (zero AndroidX) for the notification interactions that
 * must not bring the app to the foreground: background ({@code foreground = false}) action buttons,
 * inline {@link RemoteInput} replies, and swipe-dismissals. Body taps and foreground buttons open
 * the launch Activity instead; see {@link NativeNotificationsHost#handleLaunchIntent}.
 */
public final class NotificationActionReceiver extends BroadcastReceiver {
    public static final String ACTION_CLICKED = "io.github.nativeview.notifications.ACTION_CLICKED";
    public static final String ACTION_DISMISSED = "io.github.nativeview.notifications.ACTION_DISMISSED";
    public static final String ACTION_REPLY = "io.github.nativeview.notifications.ACTION_REPLY";
    /** Action of launch-Activity intents created for notification taps. */
    public static final String ACTION_LAUNCH = "io.github.nativeview.notifications.ACTION_LAUNCH";
    public static final String EXTRA_ID = "nv_notification_id";
    public static final String EXTRA_ACTION_INDEX = "nv_notification_action_index";
    public static final String EXTRA_ACTION_ID = "nv_notification_action_id";
    public static final String EXTRA_URL = "nv_notification_url";
    public static final String EXTRA_DATA_KEYS = "nv_notification_data_keys";
    public static final String EXTRA_DATA_VALUES = "nv_notification_data_values";
    public static final String EXTRA_IS_REMOTE = "nv_notification_is_remote";
    /** Whether the interaction opened the app ({@code true} for Activity launches and body taps). */
    public static final String EXTRA_FOREGROUND = "nv_notification_foreground";
    public static final String EXTRA_NONCE = "nv_notification_nonce";
    /** Marks an Activity launch intent produced by a notification tap (cleared once handled). */
    public static final String EXTRA_LAUNCH = "nv_notification_launch";
    /** HMAC-SHA256 over the launch payload (verified and removed by {@code handleLaunchIntent}). */
    public static final String EXTRA_AUTH = "nv_notification_auth";
    public static final int NO_ACTION_INDEX = -1;

    @Override
    public void onReceive(Context context, Intent intent) {
        if (intent == null || intent.getAction() == null) return;
        final String id = intent.getStringExtra(EXTRA_ID);
        if (id == null || id.isEmpty()) return;
        switch (intent.getAction()) {
            case ACTION_CLICKED:
                if (context != null && intent.getIntExtra(EXTRA_ACTION_INDEX, NO_ACTION_INDEX) >= 0) {
                    NotificationIntents.cancelPosted(context, id);
                }
                NotificationIntents.dispatch(intent, NativeNotificationsHost.EVENT_CLICKED, null);
                break;
            case ACTION_REPLY:
                final Bundle results = RemoteInput.getResultsFromIntent(intent);
                final CharSequence reply = results != null ? results.getCharSequence(NotificationIntents.REPLY_KEY) : null;
                // Removing the notification also stops the system's pending-reply spinner.
                if (context != null) NotificationIntents.cancelPosted(context, id);
                NotificationIntents.dispatch(
                        intent,
                        NativeNotificationsHost.EVENT_REPLIED,
                        reply != null ? reply : "");
                break;
            case ACTION_DISMISSED:
                NotificationIntents.dispatch(intent, NativeNotificationsHost.EVENT_DISMISSED, null);
                break;
            default:
                break;
        }
    }
}
