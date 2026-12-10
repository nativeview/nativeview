package io.github.nativeview.notifications;

import android.app.AlarmManager;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;

import java.util.ArrayList;
import java.util.Calendar;
import java.util.List;
import java.util.TimeZone;

/**
 * {@link AlarmManager}-backed local scheduling for {@link NotificationContent.Trigger}s.
 *
 * Exact alarms ({@code setExactAndAllowWhileIdle}) are used only when the trigger asks for them and
 * the app may schedule them ({@code canScheduleExactAlarms()} on API 31+, which requires the app to
 * declare {@code SCHEDULE_EXACT_ALARM} or {@code USE_EXACT_ALARM}); everything else, including a
 * permission revoked mid-call, falls back to {@code setAndAllowWhileIdle} instead of throwing.
 */
final class NotificationScheduler {
    private NotificationScheduler() {}

    static final String ACTION_FIRE = "io.github.nativeview.notifications.ACTION_ALARM";
    /** An alarm delivered more than this long before its due time is re-armed instead of posted. */
    static final long EARLY_TOLERANCE_MS = 60_000L;

    /** First delivery time for a newly scheduled {@code t} at {@code nowMs}. */
    static long firstFire(NotificationContent.Trigger t, long nowMs, TimeZone tz) {
        switch (t.kind) {
            case NotificationContent.TRIGGER_DELAY_SECONDS:
                return nowMs + t.valueI64 * 1000L;
            case NotificationContent.TRIGGER_UNIX_TIMESTAMP_MS:
                return t.valueI64;
            case NotificationContent.TRIGGER_CALENDAR_DAILY:
            case NotificationContent.TRIGGER_CALENDAR_WEEKLY:
                return nextCalendar(t, nowMs, tz);
            default:
                return nowMs;
        }
    }

    /** Next delivery strictly after {@code nowMs} for a repeating trigger that last fired at {@code previousMs}. */
    static long nextRepeat(NotificationContent.Trigger t, long previousMs, long nowMs, TimeZone tz) {
        if (t.kind == NotificationContent.TRIGGER_DELAY_SECONDS) {
            final long period = t.valueI64 * 1000L;
            if (previousMs > nowMs) return previousMs;
            return previousMs + ((nowMs - previousMs) / period + 1) * period;
        }
        return nextCalendar(t, Math.max(nowMs, previousMs), tz);
    }

    /** Next local {@code hour:minute} (on ISO {@code weekday} for weekly triggers) strictly after {@code afterMs}. */
    static long nextCalendar(NotificationContent.Trigger t, long afterMs, TimeZone tz) {
        final Calendar cal = Calendar.getInstance(tz);
        cal.setTimeInMillis(afterMs);
        cal.set(Calendar.HOUR_OF_DAY, t.hour);
        cal.set(Calendar.MINUTE, t.minute);
        cal.set(Calendar.SECOND, 0);
        cal.set(Calendar.MILLISECOND, 0);
        if (t.kind == NotificationContent.TRIGGER_CALENDAR_WEEKLY) {
            final int target = t.weekday == 7 ? Calendar.SUNDAY : t.weekday + 1;
            final int delta = (target - cal.get(Calendar.DAY_OF_WEEK) + 7) % 7;
            cal.add(Calendar.DAY_OF_MONTH, delta);
            if (cal.getTimeInMillis() <= afterMs) cal.add(Calendar.DAY_OF_MONTH, 7);
        } else if (cal.getTimeInMillis() <= afterMs) {
            cal.add(Calendar.DAY_OF_MONTH, 1);
        }
        return cal.getTimeInMillis();
    }

    /** Persists and arms {@code clean}; returns the delivery time. */
    static long schedule(Context ctx, NotificationContent clean, long nowMs) {
        final long at = firstFire(clean.trigger, nowMs, TimeZone.getDefault());
        final NotificationScheduleStore.Entry entry = new NotificationScheduleStore.Entry(clean, at);
        final NotificationScheduleStore.Entry evicted = NotificationScheduleStore.upsert(ctx, entry);
        if (evicted != null) disarm(ctx, evicted.content.id);
        arm(ctx, entry);
        return at;
    }

    /** Whether an exact alarm may be set for {@code t} right now. */
    static boolean canUseExact(AlarmManager am, NotificationContent.Trigger t) {
        if (!t.exact) return false;
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.S || am.canScheduleExactAlarms();
    }

    /** Sets (or replaces) the alarm for {@code e}; returns {@code true} when it is exact. */
    static boolean arm(Context ctx, NotificationScheduleStore.Entry e) {
        final AlarmManager am = (AlarmManager) ctx.getSystemService(Context.ALARM_SERVICE);
        if (am == null) return false;
        final PendingIntent pi = alarmIntent(ctx, e.content.id, PendingIntent.FLAG_UPDATE_CURRENT);
        if (canUseExact(am, e.content.trigger)) {
            try {
                am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, e.nextFireMs, pi);
                return true;
            } catch (SecurityException revoked) {
                // Exact-alarm access was revoked between the check and the call: degrade below.
            }
        }
        am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, e.nextFireMs, pi);
        return false;
    }

    static void disarm(Context ctx, String id) {
        final PendingIntent pi = alarmIntent(ctx, id, PendingIntent.FLAG_NO_CREATE);
        if (pi == null) return;
        final AlarmManager am = (AlarmManager) ctx.getSystemService(Context.ALARM_SERVICE);
        if (am != null) am.cancel(pi);
        pi.cancel();
    }

    /** Cancels the pending alarm and forgets the schedule for {@code id}. */
    static void cancel(Context ctx, String id) {
        disarm(ctx, id);
        NotificationScheduleStore.remove(ctx, id);
    }

    static void cancelAll(Context ctx) {
        for (NotificationScheduleStore.Entry e : NotificationScheduleStore.clear(ctx)) {
            disarm(ctx, e.content.id);
        }
    }

    private static PendingIntent alarmIntent(Context ctx, String id, int flags) {
        final Intent intent = new Intent(ctx, NotificationAlarmReceiver.class)
                .setAction(ACTION_FIRE)
                .setData(Uri.fromParts("nvalarm", id, null))
                .putExtra(NotificationActionReceiver.EXTRA_ID, id);
        return PendingIntent.getBroadcast(ctx, id.hashCode(), intent, flags | PendingIntent.FLAG_IMMUTABLE);
    }

    /**
     * Delivers the scheduled notification {@code id} and re-arms repeating schedules. An alarm
     * arriving well before its due time (wall clock moved back) is re-armed without posting.
     */
    static void fire(Context ctx, String id, long nowMs) {
        final NotificationScheduleStore.Entry e = NotificationScheduleStore.find(ctx, id);
        if (e == null) return;
        if (nowMs + EARLY_TOLERANCE_MS < e.nextFireMs) {
            arm(ctx, e);
            return;
        }
        deliver(ctx, e, nowMs);
    }

    private static void deliver(Context ctx, NotificationScheduleStore.Entry e, long nowMs) {
        final NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        NotificationPoster.post(ctx, nm, e.content, NotificationPoster.resolveSmallIcon(ctx));
        if (e.content.trigger.repeats) {
            final NotificationScheduleStore.Entry next = new NotificationScheduleStore.Entry(
                    e.content, nextRepeat(e.content.trigger, e.nextFireMs, nowMs, TimeZone.getDefault()));
            NotificationScheduleStore.upsert(ctx, next);
            arm(ctx, next);
        } else {
            disarm(ctx, e.content.id);
            NotificationScheduleStore.remove(ctx, e.content.id);
        }
    }

    /**
     * Re-arms every persisted schedule after boot, app update, a clock / time-zone change, or an
     * exact-alarm permission change. Overdue entries are delivered once; calendar triggers are
     * recomputed against the current local time zone.
     */
    static void restoreAll(Context ctx, long nowMs) {
        final TimeZone tz = TimeZone.getDefault();
        final List<NotificationScheduleStore.Entry> overdue = new ArrayList<>();
        for (NotificationScheduleStore.Entry e : NotificationScheduleStore.load(ctx)) {
            if (e.nextFireMs <= nowMs) {
                overdue.add(e);
                continue;
            }
            final NotificationContent.Trigger t = e.content.trigger;
            final boolean calendar = t.kind == NotificationContent.TRIGGER_CALENDAR_DAILY
                    || t.kind == NotificationContent.TRIGGER_CALENDAR_WEEKLY;
            final long at = calendar ? nextCalendar(t, nowMs, tz) : e.nextFireMs;
            final NotificationScheduleStore.Entry armed = new NotificationScheduleStore.Entry(e.content, at);
            if (at != e.nextFireMs) NotificationScheduleStore.upsert(ctx, armed);
            arm(ctx, armed);
        }
        for (NotificationScheduleStore.Entry e : overdue) {
            deliver(ctx, e, nowMs);
        }
    }
}
