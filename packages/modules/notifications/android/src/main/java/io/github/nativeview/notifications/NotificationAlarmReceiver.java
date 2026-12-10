package io.github.nativeview.notifications;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * Receives {@link android.app.AlarmManager} alarms for scheduled notifications: posts the due
 * notification and re-arms repeating daily / weekly / interval schedules.
 */
public final class NotificationAlarmReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (context == null || intent == null || !NotificationScheduler.ACTION_FIRE.equals(intent.getAction())) {
            return;
        }
        final String id = intent.getStringExtra(NotificationActionReceiver.EXTRA_ID);
        if (!NotificationValidator.isValidId(id)) return;
        NotificationScheduler.fire(context, id, System.currentTimeMillis());
    }
}
