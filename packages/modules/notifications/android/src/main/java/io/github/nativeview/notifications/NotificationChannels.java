package io.github.nativeview.notifications;

import android.app.NotificationChannel;
import android.app.NotificationChannelGroup;
import android.app.NotificationManager;
import android.os.Build;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

/**
 * Built-in urgency channels plus app-defined {@link NotificationChannel}s and
 * {@link NotificationChannelGroup}s (API 26+; channels do not exist on API 24–25, where requests
 * fall back to per-notification priority).
 */
public final class NotificationChannels {
    private NotificationChannels() {}

    public static final String CHANNEL_LOW = "nv_notifications_low";
    public static final String CHANNEL_NORMAL = "nv_notifications_normal";
    public static final String CHANNEL_CRITICAL = "nv_notifications_critical";
    public static final String CHANNEL_SILENT = "nv_notifications_silent";
    public static final String CHANNEL_LIVE = "nv_live_updates";

    /** App-defined channel mirroring {@code NotificationChannelSpec}. */
    public static final class Spec {
        public final String id;
        public final String name;
        public final String description;
        public final int urgency;
        public final boolean silent;
        public final boolean vibration;
        public final boolean showBadge;
        public final String groupId;

        public Spec(
                String id,
                String name,
                String description,
                int urgency,
                boolean silent,
                boolean vibration,
                boolean showBadge,
                String groupId) {
            this.id = id;
            this.name = name;
            this.description = description;
            this.urgency = urgency;
            this.silent = silent;
            this.vibration = vibration;
            this.showBadge = showBadge;
            this.groupId = groupId;
        }
    }

    private static final Object LOCK = new Object();
    /** Manager whose built-in channels exist (one cached system-service instance per process). */
    private static volatile NotificationManager readyFor;

    static boolean supported() {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.O;
    }

    static boolean isBuiltIn(String id) {
        return CHANNEL_LOW.equals(id) || CHANNEL_NORMAL.equals(id)
                || CHANNEL_CRITICAL.equals(id) || CHANNEL_SILENT.equals(id)
                || CHANNEL_LIVE.equals(id);
    }

    /** Built-in channel for {@code urgency} / {@code silent} when a request names no channel. */
    static String builtIn(int urgency, boolean silent) {
        if (silent) return CHANNEL_SILENT;
        if (urgency == NativeNotificationsHost.URGENCY_LOW) return CHANNEL_LOW;
        if (urgency == NativeNotificationsHost.URGENCY_CRITICAL) return CHANNEL_CRITICAL;
        return CHANNEL_NORMAL;
    }

    static void ensureBuiltIns(NotificationManager nm) {
        if (readyFor == nm || nm == null || !supported()) return;
        synchronized (LOCK) {
            if (readyFor == nm) return;
            createIfMissing(nm, CHANNEL_LOW, "Background Notifications", null, NotificationManager.IMPORTANCE_LOW, false);
            createIfMissing(nm, CHANNEL_NORMAL, "Notifications", null, NotificationManager.IMPORTANCE_DEFAULT, false);
            createIfMissing(nm, CHANNEL_CRITICAL, "Urgent Notifications", null, NotificationManager.IMPORTANCE_HIGH, false);
            createIfMissing(nm, CHANNEL_SILENT, "Silent Notifications", null, NotificationManager.IMPORTANCE_LOW, true);
            createIfMissing(
                    nm,
                    CHANNEL_LIVE,
                    "Live Updates",
                    "Live progress and ongoing activity updates",
                    NotificationManager.IMPORTANCE_DEFAULT,
                    false);
            readyFor = nm;
        }
    }

    private static void createIfMissing(
            NotificationManager nm, String id, String name, String description, int importance, boolean silent) {
        if (nm.getNotificationChannel(id) != null) return;
        final NotificationChannel ch = new NotificationChannel(id, name, importance);
        if (description != null) ch.setDescription(description);
        if (silent) {
            ch.setSound(null, null);
            ch.enableVibration(false);
        }
        nm.createNotificationChannel(ch);
    }

    static boolean exists(NotificationManager nm, String id) {
        return !supported() || isBuiltIn(id) || nm.getNotificationChannel(id) != null;
    }

    /** Mirrors {@code validate_notification_channel}. */
    static boolean isValid(Spec s) {
        return s != null
                && NotificationValidator.isValidChannelId(s.id)
                && NotificationValidator.validateText(s.name, NvNotificationsPolicy.MAX_NOTIFICATION_CHANNEL_NAME_BYTES, true)
                && NotificationValidator.validateText(
                        s.description, NvNotificationsPolicy.MAX_NOTIFICATION_CHANNEL_DESC_BYTES, false)
                && (s.groupId == null || NotificationValidator.isValidChannelId(s.groupId))
                && s.urgency >= NativeNotificationsHost.URGENCY_LOW
                && s.urgency <= NativeNotificationsHost.URGENCY_CRITICAL;
    }

    /**
     * Creates or updates an app channel. Android lets apps update a channel's name, description,
     * and group after creation; importance, sound, and vibration are owned by the user from then on.
     */
    static int upsert(NotificationManager nm, Spec raw) {
        if (!isValid(raw) || isBuiltIn(raw.id)) return NativeNotificationsHost.STATUS_INVALID_ARG;
        if (nm == null) return NativeNotificationsHost.STATUS_UNSUPPORTED;
        if (!supported()) return NativeNotificationsHost.STATUS_OK;
        final int importance = raw.urgency == NativeNotificationsHost.URGENCY_LOW
                ? NotificationManager.IMPORTANCE_LOW
                : raw.urgency == NativeNotificationsHost.URGENCY_CRITICAL
                        ? NotificationManager.IMPORTANCE_HIGH
                        : NotificationManager.IMPORTANCE_DEFAULT;
        final NotificationChannel ch = new NotificationChannel(
                raw.id, NotificationValidator.sanitizeSingleLine(raw.name), importance);
        ch.setDescription(NotificationValidator.sanitizeOptionalLine(raw.description));
        if (raw.silent) ch.setSound(null, null);
        ch.enableVibration(raw.vibration);
        ch.setShowBadge(raw.showBadge);
        if (raw.groupId != null) {
            // Idempotent: re-creating an existing group only rewrites its (identical) name.
            nm.createNotificationChannelGroup(new NotificationChannelGroup(raw.groupId, raw.groupId));
            ch.setGroup(raw.groupId);
        }
        nm.createNotificationChannel(ch);
        return NativeNotificationsHost.STATUS_OK;
    }

    static int delete(NotificationManager nm, String id) {
        if (!NotificationValidator.isValidChannelId(id) || isBuiltIn(id)) {
            return NativeNotificationsHost.STATUS_INVALID_ARG;
        }
        if (nm == null) return NativeNotificationsHost.STATUS_UNSUPPORTED;
        if (supported()) nm.deleteNotificationChannel(id);
        return NativeNotificationsHost.STATUS_OK;
    }
}
