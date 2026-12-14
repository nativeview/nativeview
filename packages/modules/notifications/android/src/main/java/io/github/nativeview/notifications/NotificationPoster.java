package io.github.nativeview.notifications;

import android.Manifest;
import android.app.ActivityManager;
import android.app.Notification;
import android.app.NotificationManager;
import android.app.RemoteInput;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.drawable.Icon;
import android.os.Build;
import android.os.Bundle;

import java.util.List;

/**
 * Turns a sanitized {@link NotificationContent} into a posted {@link Notification}: channel
 * selection, foreground presentation policy, badge number, actions with {@link RemoteInput}
 * replies, and bounded image attachments. Stateless apart from the process-wide presentation
 * policy and the persisted badge / small-icon preferences, so {@link NotificationAlarmReceiver} and
 * push transports post exactly like {@link NativeNotificationsHost}.
 */
final class NotificationPoster {
    private NotificationPoster() {}

    static final int PRESENT_BANNER = 1;
    static final int PRESENT_SOUND = 1 << 1;
    static final int PRESENT_BADGE = 1 << 2;
    static final int PRESENT_LIST = 1 << 3;
    static final int PRESENT_ALL = PRESENT_BANNER | PRESENT_SOUND | PRESENT_BADGE | PRESENT_LIST;

    private static final String PREFS = "nv_notifications_prefs";
    private static final String KEY_BADGE = "badge_count";
    private static final String KEY_SMALL_ICON = "small_icon";
    static final String QUIET_GROUP = "nv_notifications_quiet";

    private static volatile int presentation = PRESENT_ALL;

    static void setPresentation(int flags) {
        presentation = flags;
    }

    static int presentation() {
        return presentation;
    }

    private static SharedPreferences prefs(Context ctx) {
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** Tracked app badge count ({@code 0} = none). */
    static int badge(Context ctx) {
        return prefs(ctx).getInt(KEY_BADGE, 0);
    }

    static void setBadge(Context ctx, int count) {
        prefs(ctx).edit().putInt(KEY_BADGE, Math.max(0, count)).apply();
    }

    /** Persists {@code resId} by resource name so alarm/boot receivers post with the same icon. */
    static void rememberSmallIcon(Context ctx, int resId) {
        try {
            final String name = ctx.getResources().getResourceName(resId);
            if (!name.equals(prefs(ctx).getString(KEY_SMALL_ICON, null))) {
                prefs(ctx).edit().putString(KEY_SMALL_ICON, name).apply();
            }
        } catch (Resources.NotFoundException ignored) {
            // Not a real resource: keep the default icon resolution.
        }
    }

    static int resolveSmallIcon(Context ctx) {
        final String name = prefs(ctx).getString(KEY_SMALL_ICON, null);
        if (name != null) {
            final int id = ctx.getResources().getIdentifier(name, null, null);
            if (id != 0) return id;
        }
        final int appIcon = ctx.getApplicationInfo() != null ? ctx.getApplicationInfo().icon : 0;
        return appIcon != 0 ? appIcon : android.R.drawable.ic_dialog_info;
    }

    static boolean hasPostPermission(Context ctx) {
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU
                || ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED;
    }

    static boolean isAppInForeground() {
        final ActivityManager.RunningAppProcessInfo info = new ActivityManager.RunningAppProcessInfo();
        ActivityManager.getMyMemoryState(info);
        return info.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND;
    }

    /** Posts {@code c} (already sanitized) and returns a {@code NativeNotificationsHost.STATUS_*}. */
    @SuppressWarnings("deprecation")
    static int post(Context ctx, NotificationManager nm, NotificationContent c, int smallIcon) {
        if (nm == null) return NativeNotificationsHost.STATUS_UNSUPPORTED;
        if (!hasPostPermission(ctx)) return NativeNotificationsHost.STATUS_PERMISSION_DENIED;
        NotificationChannels.ensureBuiltIns(nm);
        if (c.channelId != null && !NotificationChannels.exists(nm, c.channelId)) {
            return NativeNotificationsHost.STATUS_NOT_FOUND;
        }
        if (c.live != null) {
            return postLive(ctx, nm, c, smallIcon);
        }
        final int policy = isAppInForeground() ? presentation : PRESENT_ALL;
        if ((policy & (PRESENT_BANNER | PRESENT_LIST)) == 0) {
            // Foreground policy hides both banner and list entry: deliver nothing visible.
            return NativeNotificationsHost.STATUS_OK;
        }
        if (c.badge != null && (policy & PRESENT_BADGE) != 0) setBadge(ctx, c.badge);
        final NotificationMedia.Picture picture = NotificationMedia.load(ctx, c);
        try {
            nm.notify(c.id, NativeNotificationsHost.stableNotificationId(c.id), build(ctx, c, smallIcon, policy, picture));
            return NativeNotificationsHost.STATUS_OK;
        } catch (SecurityException ex) {
            return NativeNotificationsHost.STATUS_PERMISSION_DENIED;
        } catch (RuntimeException tooLarge) {
            // e.g. TransactionTooLargeException rethrown by NotificationManager: retry without media.
            if (picture == null) return NativeNotificationsHost.STATUS_IO_ERROR;
            try {
                nm.notify(c.id, NativeNotificationsHost.stableNotificationId(c.id), build(ctx, c, smallIcon, policy, null));
                return NativeNotificationsHost.STATUS_OK;
            } catch (RuntimeException again) {
                return NativeNotificationsHost.STATUS_IO_ERROR;
            }
        }
    }

    @SuppressWarnings("deprecation")
    private static Notification build(
            Context ctx, NotificationContent c, int smallIcon, int policy, NotificationMedia.Picture picture) {
        final boolean quiet = c.silent || (policy & PRESENT_BANNER) == 0 || (policy & PRESENT_SOUND) == 0;
        final String channelId = c.channelId != null ? c.channelId : NotificationChannels.builtIn(c.urgency, quiet);

        final Notification.Builder b = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(ctx, channelId)
                : new Notification.Builder(ctx);
        final long nonce = NotificationIntents.newNonce();
        b.setSmallIcon(smallIcon)
                .setContentTitle(c.title)
                .setContentText(c.body)
                .setAutoCancel(true)
                .setContentIntent(NotificationIntents.body(ctx, c, nonce))
                .setDeleteIntent(NotificationIntents.dismiss(ctx, c, nonce));
        if (c.subtitle != null) b.setSubText(c.subtitle);
        if (c.tag != null) b.setGroup(c.tag);
        if (quiet && c.channelId != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            // An app channel owns its sound: silence this one post the way NotificationCompat does,
            // as a grouped child that only alerts through a (never posted) summary.
            if (c.tag == null) b.setGroup(QUIET_GROUP);
            b.setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY);
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            b.setPriority(c.urgency == NativeNotificationsHost.URGENCY_LOW
                    ? Notification.PRIORITY_LOW
                    : c.urgency == NativeNotificationsHost.URGENCY_CRITICAL && !quiet
                            ? Notification.PRIORITY_HIGH
                            : Notification.PRIORITY_DEFAULT);
            if (quiet) b.setSound(null);
        }
        applyBadge(ctx, b, c, policy);
        applyStyle(b, c, picture);
        for (int i = 0; i < c.actions.size(); i++) {
            b.addAction(buildAction(ctx, c, i, nonce));
        }
        return b.build();
    }

    private static void applyBadge(Context ctx, Notification.Builder b, NotificationContent c, int policy) {
        if ((policy & PRESENT_BADGE) == 0) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) b.setBadgeIconType(Notification.BADGE_ICON_NONE);
            return;
        }
        final int number = c.badge != null ? c.badge : badge(ctx);
        if (number > 0) b.setNumber(number);
    }

    private static void applyStyle(Notification.Builder b, NotificationContent c, NotificationMedia.Picture picture) {
        if (picture == null) {
            if (!c.body.isEmpty()) b.setStyle(new Notification.BigTextStyle().bigText(c.body));
            return;
        }
        b.setLargeIcon(picture.largeIcon);
        final Notification.BigPictureStyle style = new Notification.BigPictureStyle()
                .bigLargeIcon((Bitmap) null)
                .setSummaryText(c.body);
        if (picture.icon != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            style.bigPicture(picture.icon);
        } else {
            style.bigPicture(picture.bitmap);
        }
        b.setStyle(style);
    }

    private static Notification.Action buildAction(Context ctx, NotificationContent c, int index, long nonce) {
        final NotificationContent.Action a = c.actions.get(index);
        final Notification.Action.Builder ab =
                new Notification.Action.Builder(null, a.label, NotificationIntents.action(ctx, c, index, nonce));
        if (a.isTextInput()) {
            ab.addRemoteInput(new RemoteInput.Builder(NotificationIntents.REPLY_KEY)
                    .setLabel(a.inputPlaceholder != null ? a.inputPlaceholder : a.label)
                    .build());
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                ab.setSemanticAction(Notification.Action.SEMANTIC_ACTION_REPLY);
            }
        } else if (a.destructive && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            ab.setSemanticAction(Notification.Action.SEMANTIC_ACTION_DELETE);
        }
        return ab.build();
    }

    private static final Object LIVE_POST_LOCK = new Object();

    private static int postLive(Context ctx, NotificationManager nm, NotificationContent c, int smallIcon) {
        synchronized (LIVE_POST_LOCK) {
            final NotificationContent.Live live = c.live;
            final NotificationLiveStore.RevCheck revCheck = NotificationLiveStore.checkRev(ctx, nm, c.id, live.rev);
            if (revCheck == NotificationLiveStore.RevCheck.STALE) {
                return NativeNotificationsHost.STATUS_OK;
            }
            final int notifId = NativeNotificationsHost.stableNotificationId(c.id);
            if (live.isEnded()) {
                long timeoutAfterMs = 0L;
                if (live.dismissAfterEpochS != null) {
                    final long delayMs = NotificationLivePlatform.saturatingDelayMs(
                            live.dismissAfterEpochS, NotificationLivePlatform.nowMs());
                    if (delayMs <= 0L) {
                        nm.cancel(c.id, notifId);
                        NotificationLiveStore.remove(ctx, c.id);
                        return NativeNotificationsHost.STATUS_OK;
                    }
                    timeoutAfterMs = delayMs;
                }
                try {
                    nm.notify(c.id, notifId, buildLiveEnded(ctx, c, smallIcon, timeoutAfterMs));
                    NotificationLiveStore.recordActive(ctx, nm, c.id, live.rev);
                    return NativeNotificationsHost.STATUS_OK;
                } catch (SecurityException ex) {
                    return NativeNotificationsHost.STATUS_PERMISSION_DENIED;
                } catch (RuntimeException ex) {
                    return NativeNotificationsHost.STATUS_IO_ERROR;
                }
            }
            final boolean isUpdate = revCheck == NotificationLiveStore.RevCheck.UPDATE;
            try {
                nm.notify(c.id, notifId, buildLiveActive(ctx, c, smallIcon, isUpdate));
                NotificationLiveStore.recordActive(ctx, nm, c.id, live.rev);
                return NativeNotificationsHost.STATUS_OK;
            } catch (SecurityException ex) {
                return NativeNotificationsHost.STATUS_PERMISSION_DENIED;
            } catch (RuntimeException ex) {
                return NativeNotificationsHost.STATUS_IO_ERROR;
            }
        }
    }

    @SuppressWarnings("deprecation")
    private static Notification buildLiveActive(
            Context ctx, NotificationContent c, int smallIcon, boolean isUpdate) {
        final NotificationContent.Live live = c.live;
        final String channelId = c.channelId != null ? c.channelId : NotificationChannels.CHANNEL_LIVE;
        final Notification.Builder b = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(ctx, channelId)
                : new Notification.Builder(ctx);
        final long nonce = NotificationIntents.newNonce();
        b.setSmallIcon(smallIcon)
                .setContentTitle(c.title)
                .setContentText(c.body)
                .setOngoing(true)
                .setAutoCancel(false)
                .setOnlyAlertOnce(isUpdate || c.silent)
                .setGroupSummary(false)
                .setContentIntent(NotificationIntents.body(ctx, c, nonce))
                .setDeleteIntent(NotificationIntents.dismiss(ctx, c, nonce));
        if (c.subtitle != null) b.setSubText(c.subtitle);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationLivePlatform.Api26Impl.setColorized(b, false);
        }
        final NotificationContent.LiveProgress prog = live.progress;
        if (prog != null && prog.accentRgba != null) {
            b.setColor(NotificationContent.packedRgbaToArgb(prog.accentRgba));
        }
        if (live.timer != null) {
            b.setWhen(live.timer.targetUnixMs)
                    .setShowWhen(true)
                    .setUsesChronometer(true)
                    .setChronometerCountDown(live.timer.countDown);
        }

        final boolean isApi36Plus =
                NotificationLivePlatform.effectiveSdkInt() >= NotificationLivePlatform.API_LEVEL_ANDROID_16;
        final Bundle extras = new Bundle();
        extras.putLong(NotificationLivePlatform.EXTRA_LIVE_REV, live.rev);
        if (live.kind != null) {
            extras.putString(NotificationLivePlatform.EXTRA_LIVE_KIND, live.kind);
        }
        if (isApi36Plus) {
            extras.putBoolean(NotificationLivePlatform.EXTRA_REQUEST_PROMOTED_ONGOING, true);
        }
        b.addExtras(extras);

        final boolean hasProgress = prog != null && prog.value != null && Float.isFinite(prog.value);
        final float clamped = hasProgress ? NotificationLivePlatform.clamp01(prog.value) : 0f;
        if (isApi36Plus) {
            final NotificationLivePlatform.Api36Adapter api36 = NotificationLivePlatform.api36Adapter();
            if (prog != null) {
                final List<NotificationLivePlatform.ResolvedSegment> segments =
                        NotificationLivePlatform.resolveSegmentsForProgressStyle(prog);
                final int progressMax;
                if (!segments.isEmpty()) {
                    int total = 0;
                    for (NotificationLivePlatform.ResolvedSegment seg : segments) total += seg.length;
                    progressMax = total;
                } else {
                    progressMax = hasProgress ? NotificationLivePlatform.PROGRESS_MAX_DEFAULT : 100;
                }
                final List<NotificationLivePlatform.ResolvedPoint> points =
                        NotificationLivePlatform.resolvePointsForProgressStyle(prog, progressMax);
                final int progressValue = hasProgress ? Math.round(clamped * progressMax) : 0;
                final boolean indeterminate = !hasProgress;
                final Boolean styledByProgress = prog.fillByProgress;
                Icon trackerIcon = null;
                Icon startIcon = null;
                Icon endIcon = null;
                if (prog.icons != null) {
                    trackerIcon = NotificationLivePlatform.resolveIcon(ctx, prog.icons.tracker);
                    startIcon = NotificationLivePlatform.resolveIcon(ctx, prog.icons.start);
                    endIcon = NotificationLivePlatform.resolveIcon(ctx, prog.icons.end);
                }
                api36.applyProgressStyle(
                        b, segments, points, hasProgress, progressValue, indeterminate,
                        styledByProgress, trackerIcon, startIcon, endIcon);
            } else if (!c.body.isEmpty()) {
                b.setStyle(new Notification.BigTextStyle().bigText(c.body));
            }
            if (live.compactLabel != null) {
                api36.applyShortCriticalText(b, live.compactLabel);
            }
        } else {
            if (prog != null) {
                if (hasProgress) {
                    b.setProgress(
                            NotificationLivePlatform.PROGRESS_MAX_DEFAULT,
                            Math.round(clamped * NotificationLivePlatform.PROGRESS_MAX_DEFAULT),
                            false);
                } else {
                    b.setProgress(NotificationLivePlatform.PROGRESS_MAX_DEFAULT, 0, true);
                }
            }
            if (!c.body.isEmpty()) {
                b.setStyle(new Notification.BigTextStyle().bigText(c.body));
            }
        }

        for (int i = 0; i < c.actions.size(); i++) {
            b.addAction(buildAction(ctx, c, i, nonce));
        }
        return b.build();
    }

    @SuppressWarnings("deprecation")
    private static Notification buildLiveEnded(
            Context ctx, NotificationContent c, int smallIcon, long timeoutAfterMs) {
        final NotificationContent.Live live = c.live;
        final String channelId = c.channelId != null ? c.channelId : NotificationChannels.CHANNEL_LIVE;
        final Notification.Builder b = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(ctx, channelId)
                : new Notification.Builder(ctx);
        final long nonce = NotificationIntents.newNonce();
        b.setSmallIcon(smallIcon)
                .setContentTitle(c.title)
                .setContentText(c.body)
                .setOngoing(false)
                .setAutoCancel(true)
                .setOnlyAlertOnce(true)
                .setGroupSummary(false)
                .setContentIntent(NotificationIntents.body(ctx, c, nonce))
                .setDeleteIntent(NotificationIntents.dismiss(ctx, c, nonce));
        if (c.subtitle != null) b.setSubText(c.subtitle);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationLivePlatform.Api26Impl.setColorized(b, false);
            if (timeoutAfterMs > 0L) {
                NotificationLivePlatform.Api26Impl.setTimeoutAfter(b, timeoutAfterMs);
            }
        }
        final NotificationContent.LiveProgress prog = live.progress;
        if (prog != null && prog.accentRgba != null) {
            b.setColor(NotificationContent.packedRgbaToArgb(prog.accentRgba));
        }
        if (prog != null && prog.value != null && Float.isFinite(prog.value)) {
            b.setProgress(
                    NotificationLivePlatform.PROGRESS_MAX_DEFAULT,
                    Math.round(NotificationLivePlatform.clamp01(prog.value) * NotificationLivePlatform.PROGRESS_MAX_DEFAULT),
                    false);
        }
        if (!c.body.isEmpty()) {
            b.setStyle(new Notification.BigTextStyle().bigText(c.body));
        }
        final Bundle extras = new Bundle();
        extras.putLong(NotificationLivePlatform.EXTRA_LIVE_REV, live.rev);
        if (live.kind != null) {
            extras.putString(NotificationLivePlatform.EXTRA_LIVE_KIND, live.kind);
        }
        b.addExtras(extras);
        for (int i = 0; i < c.actions.size(); i++) {
            b.addAction(buildAction(ctx, c, i, nonce));
        }
        return b.build();
    }
}
