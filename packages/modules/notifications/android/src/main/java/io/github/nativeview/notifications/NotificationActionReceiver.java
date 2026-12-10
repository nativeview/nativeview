package io.github.nativeview.notifications;

import android.app.NotificationManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * Pure framework {@link BroadcastReceiver} (zero AndroidX) forwarding notification tap,
 * action-button, and swipe-dismiss intents into {@link NativeNotificationsHost}.
 */
public final class NotificationActionReceiver extends BroadcastReceiver {
    public static final String ACTION_CLICKED = "io.github.nativeview.notifications.ACTION_CLICKED";
    public static final String ACTION_DISMISSED = "io.github.nativeview.notifications.ACTION_DISMISSED";
    public static final String EXTRA_ID = "nv_notification_id";
    public static final String EXTRA_ACTION_INDEX = "nv_notification_action_index";
    public static final String EXTRA_ACTION_ID = "nv_notification_action_id";
    public static final int NO_ACTION_INDEX = -1;

    @Override
    public void onReceive(Context context, Intent intent) {
        if (intent == null) return;
        final String action = intent.getAction();
        final String id = intent.getStringExtra(EXTRA_ID);
        if (action == null || id == null || id.isEmpty()) return;

        if (ACTION_CLICKED.equals(action)) {
            final int idx = intent.getIntExtra(EXTRA_ACTION_INDEX, NO_ACTION_INDEX);
            if (idx >= 0 && context != null) {
                final NotificationManager manager =
                        (NotificationManager) context.getSystemService(Context.NOTIFICATION_SERVICE);
                if (manager != null) {
                    manager.cancel(id, NativeNotificationsHost.stableNotificationId(id));
                }
            }
            NativeNotificationsHost.dispatchEvent(
                    NativeNotificationsHost.EVENT_CLICKED,
                    id,
                    idx >= 0 ? intent.getStringExtra(EXTRA_ACTION_ID) : null,
                    idx >= 0 ? Integer.valueOf(idx) : null);
        } else if (ACTION_DISMISSED.equals(action)) {
            NativeNotificationsHost.dispatchEvent(
                    NativeNotificationsHost.EVENT_DISMISSED,
                    id,
                    null,
                    null);
        }
    }
}
