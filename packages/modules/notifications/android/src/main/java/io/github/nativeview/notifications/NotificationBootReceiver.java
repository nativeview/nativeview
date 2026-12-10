package io.github.nativeview.notifications;

import android.app.AlarmManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * Restores persisted scheduled-notification alarms (which the OS drops on reboot and app update)
 * and re-arms them when the wall clock, time zone, or exact-alarm permission changes.
 */
public final class NotificationBootReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (context == null || intent == null || !handles(intent.getAction())) return;
        NotificationScheduler.restoreAll(
                context,
                System.currentTimeMillis(),
                Intent.ACTION_TIMEZONE_CHANGED.equals(intent.getAction()));
    }

    static boolean handles(String action) {
        if (action == null) return false;
        switch (action) {
            case Intent.ACTION_BOOT_COMPLETED:
            case Intent.ACTION_MY_PACKAGE_REPLACED:
            case Intent.ACTION_TIME_CHANGED:
            case Intent.ACTION_TIMEZONE_CHANGED:
            case AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED:
                return true;
            default:
                return false;
        }
    }
}
