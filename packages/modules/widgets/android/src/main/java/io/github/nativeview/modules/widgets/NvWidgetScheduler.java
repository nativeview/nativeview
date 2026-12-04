package io.github.nativeview.modules.widgets;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.appwidget.AppWidgetManager;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.os.PersistableBundle;
import java.util.List;

/**
 * Zero-AndroidX framework {@link JobScheduler} / {@link AlarmManager} widget timeline stepper
 * (API 24+, zero WorkManager).
 *
 * <p>Computes the next timeline step timestamp from {@link WidgetTypes.WidgetTimelineMeta} and
 * schedules a replacement {@link JobInfo} (or {@link AlarmManager} window fallback when
 * {@link JobScheduler} is unavailable) scoped deterministically per {@code appWidgetId}.
 */
public final class NvWidgetScheduler {
    /** Base job id range reserved for NV widget timeline steps to avoid app job id collisions. */
    public static final int JOB_ID_BASE = 0x4E56_0000;
    private static final int JOB_ID_MASK = 0x0000_FFFF;

    static final String EXTRA_WIDGET_ID = "io.github.nativeview.widgets.SCHED_WIDGET_ID";
    static final String EXTRA_WIDGET_KIND = "io.github.nativeview.widgets.SCHED_WIDGET_KIND";
    static final String EXTRA_PROVIDER_CLASS = "io.github.nativeview.widgets.SCHED_PROVIDER_CLASS";
    static final String ACTION_ALARM_STEP = "io.github.nativeview.modules.widgets.ACTION_TIMELINE_STEP";

    /** Minimum scheduling delay (1 second) preventing tight spin-loops on near-term steps. */
    static final long MIN_DELAY_MS = 1_000L;
    /** Minimum backoff (60 seconds) when {@code AFTER_EPOCH_S} arrives in the past to prevent 1 Hz spin loops. */
    static final long MIN_PAST_AFTER_BACKOFF_S = 60L;
    /** Default fallback refresh window (15 minutes) for {@code WidgetReloadPolicy.AT_END}. */
    static final long DEFAULT_AT_END_DELAY_MS = 15L * 60L * 1_000L;
    /** Maximum clamp (30 days in ms) preventing signed {@code long} overflow on huge future epochs. */
    static final long MAX_DELAY_MS = 30L * 24L * 60L * 60L * 1_000L;
    /** Execution flexibility window added to {@code overrideDeadline} for battery-friendly batching. */
    static final long FLEX_WINDOW_MS = 60_000L;

    private NvWidgetScheduler() {}

    /** Deterministic {@link JobScheduler} job id for {@code appWidgetId}. */
    public static int jobIdForWidget(int appWidgetId) {
        return JOB_ID_BASE | (appWidgetId & JOB_ID_MASK);
    }

    /**
     * Computes the next UNIX epoch second when {@code meta} should advance or reload after
     * {@code nowEpochS}, or {@code -1L} when no future wake-up should be scheduled ({@code NEVER}
     * with no remaining future entries).
     */
    public static long computeNextStepEpochS(WidgetTypes.WidgetTimelineMeta meta, long nowEpochS) {
        if (meta == null) return -1L;
        long nextEntryEpoch = Long.MAX_VALUE;
        for (WidgetTypes.WidgetTimelineEntry entry : meta.entries) {
            if (entry.effectiveEpochS > nowEpochS && entry.effectiveEpochS < nextEntryEpoch) {
                nextEntryEpoch = entry.effectiveEpochS;
            }
        }
        final WidgetTypes.WidgetReloadPolicy policy = meta.reloadPolicy;
        if (policy != null && policy.kind == WidgetTypes.WidgetReloadPolicy.Kind.AFTER_EPOCH_S) {
            final long afterTarget = policy.afterEpochS > nowEpochS
                    ? policy.afterEpochS
                    : saturatingAdd(nowEpochS, MIN_PAST_AFTER_BACKOFF_S);
            return Math.min(nextEntryEpoch, afterTarget);
        }
        if (nextEntryEpoch != Long.MAX_VALUE) {
            return nextEntryEpoch;
        }
        if (policy != null && policy.kind == WidgetTypes.WidgetReloadPolicy.Kind.NEVER) {
            return -1L;
        }
        return saturatingAdd(nowEpochS, DEFAULT_AT_END_DELAY_MS / 1_000L);
    }

    /**
     * Schedules the next timeline step for {@code appWidgetId} from {@code meta}, or cancels any
     * pending schedule when no next step exists.
     *
     * @return {@code true} if a future step was scheduled, {@code false} if cancelled or not needed.
     */
    public static boolean scheduleForTimeline(
            Context context,
            int appWidgetId,
            String kind,
            ComponentName providerComponent,
            WidgetTypes.WidgetTimelineMeta meta,
            long nowEpochS) {
        return scheduleForEpochS(
                context, appWidgetId, kind, providerComponent, computeNextStepEpochS(meta, nowEpochS), nowEpochS);
    }

    /** Schedules (or cancels when {@code nextEpochS < 0}) the next timeline step at {@code nextEpochS}. */
    public static boolean scheduleForEpochS(
            Context context,
            int appWidgetId,
            String kind,
            ComponentName providerComponent,
            long nextEpochS,
            long nowEpochS) {
        if (nextEpochS < 0L) {
            cancel(context, appWidgetId);
            return false;
        }
        final long delayMs = saturatingDelayMs(nextEpochS, nowEpochS);
        final long nowWallMs = saturatingMul(nowEpochS, 1_000L);
        return scheduleStep(context, appWidgetId, kind, providerComponent, delayMs, nowWallMs);
    }

    static long saturatingDelayMs(long nextEpochS, long nowEpochS) {
        if (nextEpochS <= nowEpochS) return MIN_DELAY_MS;
        final long deltaS = nextEpochS - nowEpochS;
        if (deltaS >= MAX_DELAY_MS / 1_000L) return MAX_DELAY_MS;
        return Math.max(MIN_DELAY_MS, deltaS * 1_000L);
    }

    private static long saturatingAdd(long a, long b) {
        final long r = a + b;
        return ((a ^ r) & (b ^ r)) < 0L ? Long.MAX_VALUE : r;
    }

    private static long saturatingMul(long a, long b) {
        if (a <= 0L) return 0L;
        return a >= Long.MAX_VALUE / b ? Long.MAX_VALUE : a * b;
    }

    /** Schedules a timeline step {@code delayMs} from {@code nowWallMs} via {@link JobScheduler} (or {@link AlarmManager}). */
    public static boolean scheduleStep(
            Context context,
            int appWidgetId,
            String kind,
            ComponentName providerComponent,
            long delayMs,
            long nowWallMs) {
        if (context == null || appWidgetId == AppWidgetManager.INVALID_APPWIDGET_ID) return false;
        final long clampedDelayMs = Math.max(MIN_DELAY_MS, delayMs);
        final String providerClass = providerComponent != null ? providerComponent.getClassName() : "";

        final JobScheduler scheduler = (JobScheduler) context.getSystemService(Context.JOB_SCHEDULER_SERVICE);
        if (scheduler != null) {
            final PersistableBundle extras = new PersistableBundle();
            extras.putInt(EXTRA_WIDGET_ID, appWidgetId);
            extras.putString(EXTRA_WIDGET_KIND, kind == null ? "" : kind);
            extras.putString(EXTRA_PROVIDER_CLASS, providerClass);

            final JobInfo job = new JobInfo.Builder(
                            jobIdForWidget(appWidgetId),
                            new ComponentName(context, TimelineJobService.class))
                    .setMinimumLatency(clampedDelayMs)
                    .setOverrideDeadline(clampedDelayMs + FLEX_WINDOW_MS)
                    .setExtras(extras)
                    .build();
            return scheduler.schedule(job) == JobScheduler.RESULT_SUCCESS;
        }

        // Fallback to framework AlarmManager when JobScheduler is unavailable.
        final AlarmManager am = (AlarmManager) context.getSystemService(Context.ALARM_SERVICE);
        if (am == null) return false;
        final PendingIntent pi = alarmPendingIntent(context, appWidgetId, kind, providerClass, PendingIntent.FLAG_UPDATE_CURRENT);
        if (pi == null) return false;
        am.setWindow(AlarmManager.RTC, nowWallMs + clampedDelayMs, FLEX_WINDOW_MS, pi);
        return true;
    }

    /** Cancels any pending {@link JobScheduler} job and {@link AlarmManager} wakeup for {@code appWidgetId}. */
    public static void cancel(Context context, int appWidgetId) {
        if (context == null) return;
        final JobScheduler scheduler = (JobScheduler) context.getSystemService(Context.JOB_SCHEDULER_SERVICE);
        if (scheduler != null) {
            scheduler.cancel(jobIdForWidget(appWidgetId));
        }
        final AlarmManager am = (AlarmManager) context.getSystemService(Context.ALARM_SERVICE);
        if (am != null) {
            final PendingIntent pi = alarmPendingIntent(context, appWidgetId, "", "", PendingIntent.FLAG_NO_CREATE);
            if (pi != null) {
                am.cancel(pi);
                pi.cancel();
            }
        }
    }

    /** Cancels schedules for all provided widget ids. */
    public static void cancelAll(Context context, int[] appWidgetIds) {
        if (appWidgetIds == null) return;
        for (int id : appWidgetIds) {
            cancel(context, id);
        }
    }

    /** Inspects whether a {@link JobScheduler} job is currently pending for {@code appWidgetId}. */
    public static boolean isJobScheduled(Context context, int appWidgetId) {
        final JobScheduler scheduler = (JobScheduler) context.getSystemService(Context.JOB_SCHEDULER_SERVICE);
        if (scheduler == null) return false;
        final int targetId = jobIdForWidget(appWidgetId);
        final List<JobInfo> jobs = scheduler.getAllPendingJobs();
        if (jobs == null) return false;
        for (JobInfo info : jobs) {
            if (info.getId() == targetId) return true;
        }
        return false;
    }

    private static PendingIntent alarmPendingIntent(
            Context context, int appWidgetId, String kind, String providerClass, int baseFlag) {
        final Intent intent = new Intent(context, AlarmReceiver.class);
        intent.setAction(ACTION_ALARM_STEP);
        intent.putExtra(EXTRA_WIDGET_ID, appWidgetId);
        intent.putExtra(EXTRA_WIDGET_KIND, kind == null ? "" : kind);
        intent.putExtra(EXTRA_PROVIDER_CLASS, providerClass == null ? "" : providerClass);
        return PendingIntent.getBroadcast(
                context,
                jobIdForWidget(appWidgetId),
                intent,
                baseFlag | PendingIntent.FLAG_IMMUTABLE);
    }

    static void dispatchRefresh(Context context, int appWidgetId, String kind, String providerClass) {
        if (appWidgetId == AppWidgetManager.INVALID_APPWIDGET_ID) return;
        final Intent update = new Intent(AppWidgetManager.ACTION_APPWIDGET_UPDATE);
        if (providerClass != null && !providerClass.isEmpty()) {
            update.setComponent(new ComponentName(context.getPackageName(), providerClass));
        } else {
            update.setPackage(context.getPackageName());
        }
        update.putExtra(AppWidgetManager.EXTRA_APPWIDGET_IDS, new int[] {appWidgetId});
        if (kind != null && !kind.isEmpty()) {
            update.putExtra(EXTRA_WIDGET_KIND, kind);
        }
        context.sendBroadcast(update);
    }

    /** Framework {@link JobService} firing widget timeline refreshes with zero WorkManager dependency. */
    public static final class TimelineJobService extends JobService {
        @Override
        public boolean onStartJob(JobParameters params) {
            final PersistableBundle extras = params.getExtras();
            final int widgetId = extras.getInt(EXTRA_WIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID);
            final String kind = extras.getString(EXTRA_WIDGET_KIND, "");
            final String providerClass = extras.getString(EXTRA_PROVIDER_CLASS, "");
            dispatchRefresh(getApplicationContext(), widgetId, kind, providerClass);
            jobFinished(params, false);
            return false;
        }

        @Override
        public boolean onStopJob(JobParameters params) {
            return false;
        }
    }

    /** Framework {@link BroadcastReceiver} handling {@link AlarmManager} fallback wakeups. */
    public static final class AlarmReceiver extends BroadcastReceiver {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (intent == null) return;
            final int widgetId = intent.getIntExtra(EXTRA_WIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID);
            final String kind = intent.getStringExtra(EXTRA_WIDGET_KIND);
            final String providerClass = intent.getStringExtra(EXTRA_PROVIDER_CLASS);
            dispatchRefresh(context, widgetId, kind, providerClass);
        }
    }
}
