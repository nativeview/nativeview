package io.github.nativeview.notifications;

import android.app.AlarmManager;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.io.IOException;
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
 *
 * Every store mutation and its alarm changes happen together under {@link #LOCK}; notifications
 * are posted outside it.
 */
final class NotificationScheduler {
    private NotificationScheduler() {}

    static final String ACTION_FIRE = "io.github.nativeview.notifications.ACTION_ALARM";
    /** An alarm delivered more than this long before its due time is re-armed instead of posted. */
    static final long EARLY_TOLERANCE_MS = 60_000L;
    /** Latest schedulable delivery, relative to now (keeps AlarmManager arithmetic overflow-free). */
    static final long MAX_HORIZON_MS = 100L * 366 * 24 * 60 * 60 * 1000;

    private static final Object LOCK = new Object();

    private static boolean isCalendar(NotificationContent.Trigger t) {
        return t.kind == NotificationContent.TRIGGER_CALENDAR_DAILY
                || t.kind == NotificationContent.TRIGGER_CALENDAR_WEEKLY;
    }

    /** {@code DelaySeconds} period in milliseconds, capped at {@link #MAX_HORIZON_MS}. */
    static long delayMs(NotificationContent.Trigger t) {
        return Math.max(1L, Math.min(t.valueI64, MAX_HORIZON_MS / 1000L) * 1000L);
    }

    private static long clampHorizon(long at, long nowMs) {
        return Math.min(at, nowMs + MAX_HORIZON_MS);
    }

    /** First delivery time for a newly scheduled {@code t} at {@code nowMs}. */
    static long firstFire(NotificationContent.Trigger t, long nowMs, TimeZone tz) {
        switch (t.kind) {
            case NotificationContent.TRIGGER_DELAY_SECONDS:
                return nowMs + delayMs(t);
            case NotificationContent.TRIGGER_UNIX_TIMESTAMP_MS:
                return clampHorizon(t.valueI64, nowMs);
            case NotificationContent.TRIGGER_CALENDAR_DAILY:
            case NotificationContent.TRIGGER_CALENDAR_WEEKLY:
                return nextCalendar(t, nowMs, tz);
            default:
                return nowMs;
        }
    }

    /**
     * Next delivery strictly after {@code nowMs} for a repeating trigger that last fired at
     * {@code previousMs}. Calendar repeats never fire twice on one local date (DST fall-back
     * repeats an hour); interval repeats skip missed periods instead of firing a burst.
     */
    static long nextRepeat(NotificationContent.Trigger t, long previousMs, long nowMs, TimeZone tz) {
        if (t.kind == NotificationContent.TRIGGER_DELAY_SECONDS) {
            final long period = delayMs(t);
            if (previousMs > nowMs) return previousMs;
            final long periods = (nowMs - previousMs) / period + 1;
            return clampHorizon(previousMs + Math.min(periods, MAX_HORIZON_MS / period + 1) * period, nowMs);
        }
        final Calendar nextDay = Calendar.getInstance(tz);
        nextDay.setTimeInMillis(previousMs);
        nextDay.set(nextDay.get(Calendar.YEAR), nextDay.get(Calendar.MONTH), nextDay.get(Calendar.DAY_OF_MONTH) + 1, 0, 0, 0);
        nextDay.set(Calendar.MILLISECOND, 0);
        return nextCalendar(t, Math.max(nowMs, nextDay.getTimeInMillis() - 1), tz);
    }

    /**
     * Next local {@code hour:minute} (on ISO {@code weekday} for weekly triggers) strictly after
     * {@code afterMs}. Every candidate sets the full local date-time from scratch, so a DST switch on
     * an earlier day never shifts later candidates; a time inside a spring-forward gap resolves to
     * the first valid instant after it.
     */
    static long nextCalendar(NotificationContent.Trigger t, long afterMs, TimeZone tz) {
        final Calendar base = Calendar.getInstance(tz);
        base.setTimeInMillis(afterMs);
        final int year = base.get(Calendar.YEAR);
        final int month = base.get(Calendar.MONTH);
        final int day = base.get(Calendar.DAY_OF_MONTH);
        final int targetDow = t.weekday == 7 ? Calendar.SUNDAY : t.weekday + 1;
        final Calendar cal = Calendar.getInstance(tz);
        for (int offset = 0; offset <= 8; offset++) {
            cal.clear();
            cal.set(year, month, day + offset, t.hour, t.minute, 0);
            if (t.kind == NotificationContent.TRIGGER_CALENDAR_WEEKLY && cal.get(Calendar.DAY_OF_WEEK) != targetDow) {
                continue;
            }
            if (cal.getTimeInMillis() > afterMs) return cal.getTimeInMillis();
        }
        throw new IllegalStateException("no calendar occurrence within 8 days");
    }

    /** Whether an exact alarm may be set for {@code t} right now. */
    static boolean canUseExact(AlarmManager am, NotificationContent.Trigger t) {
        if (!t.exact) return false;
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.S || am.canScheduleExactAlarms();
    }

    /** Persists and arms {@code clean}; returns a {@code STATUS_*} code. */
    static int schedule(Context ctx, NotificationContent clean, long nowMs) {
        final NotificationScheduleStore.Entry entry = new NotificationScheduleStore.Entry(
                clean, firstFire(clean.trigger, nowMs, TimeZone.getDefault()));
        synchronized (LOCK) {
            final List<NotificationScheduleStore.Entry> all = NotificationScheduleStore.load(ctx);
            NotificationScheduleStore.Entry evicted = null;
            if (!replace(all, entry)) {
                if (all.size() >= NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_LIST) evicted = all.remove(0);
                all.add(entry);
            }
            if (!save(ctx, all)) return NativeNotificationsHost.STATUS_IO_ERROR;
            if (evicted != null) disarm(ctx, evicted.content.id);
            arm(ctx, entry);
            return NativeNotificationsHost.STATUS_OK;
        }
    }

    /** Cancels the pending alarm and forgets the schedule for {@code id}. */
    static int cancel(Context ctx, String id) {
        synchronized (LOCK) {
            disarm(ctx, id);
            final List<NotificationScheduleStore.Entry> all = NotificationScheduleStore.load(ctx);
            if (indexOf(all, id) < 0) return NativeNotificationsHost.STATUS_OK;
            all.remove(indexOf(all, id));
            return save(ctx, all) ? NativeNotificationsHost.STATUS_OK : NativeNotificationsHost.STATUS_IO_ERROR;
        }
    }

    static int cancelAll(Context ctx) {
        synchronized (LOCK) {
            for (NotificationScheduleStore.Entry e : NotificationScheduleStore.load(ctx)) disarm(ctx, e.content.id);
            return save(ctx, new ArrayList<>()) ? NativeNotificationsHost.STATUS_OK : NativeNotificationsHost.STATUS_IO_ERROR;
        }
    }

    /**
     * Delivers the scheduled notification {@code id} if it is due and advances (repeating) or
     * removes (one-shot) it first, so a duplicate alarm finds nothing due. An alarm arriving well
     * before its due time (wall clock moved back) is re-armed without posting.
     */
    static void fire(Context ctx, String id, long nowMs) {
        final NotificationContent due;
        synchronized (LOCK) {
            final List<NotificationScheduleStore.Entry> all = NotificationScheduleStore.load(ctx);
            final int i = indexOf(all, id);
            if (i < 0) return;
            final NotificationScheduleStore.Entry e = all.get(i);
            if (nowMs + EARLY_TOLERANCE_MS < e.nextFireMs) {
                arm(ctx, e);
                return;
            }
            due = e.content;
            final NotificationScheduleStore.Entry next = advance(e, nowMs);
            if (next != null) all.set(i, next); else all.remove(i);
            save(ctx, all);
            if (next != null) arm(ctx, next); else disarm(ctx, id);
        }
        post(ctx, due);
    }

    /**
     * Re-arms every persisted schedule after boot, app update, a clock or time-zone change, or an
     * exact-alarm permission change, in one store write. With {@code timeZoneChanged}, calendar
     * triggers are first recomputed for the new zone; then overdue entries are delivered once.
     */
    static void restoreAll(Context ctx, long nowMs, boolean timeZoneChanged) {
        final List<NotificationContent> overdue = new ArrayList<>();
        synchronized (LOCK) {
            final TimeZone tz = TimeZone.getDefault();
            final List<NotificationScheduleStore.Entry> kept = new ArrayList<>();
            for (NotificationScheduleStore.Entry e : NotificationScheduleStore.load(ctx)) {
                NotificationScheduleStore.Entry cur = e;
                if (timeZoneChanged && isCalendar(e.content.trigger)) {
                    cur = new NotificationScheduleStore.Entry(e.content, nextCalendar(e.content.trigger, nowMs, tz));
                }
                if (cur.nextFireMs <= nowMs) {
                    overdue.add(cur.content);
                    cur = advance(cur, nowMs);
                }
                if (cur != null) kept.add(cur);
                else disarm(ctx, e.content.id);
            }
            save(ctx, kept);
            for (NotificationScheduleStore.Entry e : kept) arm(ctx, e);
        }
        for (NotificationContent c : overdue) post(ctx, c);
    }

    /** The entry after a delivery at {@code nowMs}: the next repeat, or {@code null} for one-shots. */
    private static NotificationScheduleStore.Entry advance(NotificationScheduleStore.Entry e, long nowMs) {
        if (!e.content.trigger.repeats) return null;
        return new NotificationScheduleStore.Entry(
                e.content, nextRepeat(e.content.trigger, e.nextFireMs, nowMs, TimeZone.getDefault()));
    }

    private static void post(Context ctx, NotificationContent c) {
        final NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        NotificationPoster.post(ctx, nm, c, NotificationPoster.resolveSmallIcon(ctx));
    }

    private static boolean save(Context ctx, List<NotificationScheduleStore.Entry> all) {
        try {
            NotificationScheduleStore.save(ctx, all);
            return true;
        } catch (IOException e) {
            return false;
        }
    }

    private static int indexOf(List<NotificationScheduleStore.Entry> all, String id) {
        for (int i = 0; i < all.size(); i++) {
            if (all.get(i).content.id.equals(id)) return i;
        }
        return -1;
    }

    private static boolean replace(List<NotificationScheduleStore.Entry> all, NotificationScheduleStore.Entry e) {
        final int i = indexOf(all, e.content.id);
        if (i < 0) return false;
        all.set(i, e);
        return true;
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

    private static PendingIntent alarmIntent(Context ctx, String id, int flags) {
        final Intent intent = new Intent(ctx, NotificationAlarmReceiver.class)
                .setAction(ACTION_FIRE)
                .setData(Uri.fromParts("nvalarm", id, null))
                .putExtra(NotificationActionReceiver.EXTRA_ID, id);
        return PendingIntent.getBroadcast(ctx, id.hashCode(), intent, flags | PendingIntent.FLAG_IMMUTABLE);
    }
}
