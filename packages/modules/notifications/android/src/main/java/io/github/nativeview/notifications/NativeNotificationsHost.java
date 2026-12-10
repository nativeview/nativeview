package io.github.nativeview.notifications;

import android.Manifest;
import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * Zero-AndroidX Android host for {@code NotificationsSpec} backed directly by
 * {@link NotificationManager}, {@link NotificationChannel} (API 26+), and
 * {@link Notification.Builder}.
 */
public final class NativeNotificationsHost {
    public static final int STATUS_OK = 0;
    public static final int STATUS_UNSUPPORTED = -2;
    public static final int STATUS_PERMISSION_DENIED = -3;
    public static final int STATUS_INVALID_ARG = -4;
    public static final int STATUS_IO_ERROR = -7;

    public static final int PERM_NOT_DETERMINED = 0;
    public static final int PERM_DENIED = 1;
    public static final int PERM_GRANTED = 2;
    public static final int PERM_PROVISIONAL = 3;

    public static final int URGENCY_LOW = 0;
    public static final int URGENCY_NORMAL = 1;
    public static final int URGENCY_CRITICAL = 2;

    public static final int EVENT_CLICKED = 1;
    public static final int EVENT_DISMISSED = 2;
    public static final int EVENT_REPLIED = 3;

    private static final String PREFS_NAME = "nv_notifications_prefs";
    private static final String KEY_PERM_REQUESTED = "post_notifications_requested";

    private static final String CHANNEL_LOW = "nv_notifications_low";
    private static final String CHANNEL_NORMAL = "nv_notifications_normal";
    private static final String CHANNEL_CRITICAL = "nv_notifications_critical";
    private static final String CHANNEL_SILENT = "nv_notifications_silent";

    /** Polled click/dismiss record mirroring {@code NotificationEventRecord}. */
    public static final class EventRecord {
        public final int kind;
        public final String id;
        public final String actionId;
        public final Integer actionIndex;

        public EventRecord(int kind, String id, String actionId, Integer actionIndex) {
            this.kind = kind;
            this.id = id;
            this.actionId = actionId;
            this.actionIndex = actionIndex;
        }
    }

    /** Optional push listener notified immediately when a notification is clicked or dismissed. */
    public interface EventListener {
        void onNotificationEvent(EventRecord record);
    }

    /** Callback invoked when an asynchronous {@code POST_NOTIFICATIONS} permission request completes. */
    public interface PermissionCallback {
        void onPermissionResult(int permission);
    }

    private static final Object EVENT_LOCK = new Object();
    private static final ArrayDeque<EventRecord> PENDING_EVENTS = new ArrayDeque<>();
    private static volatile EventListener activeEventListener;

    private final Context appContext;
    private final NotificationManager manager;
    private final int smallIconResId;
    private final Object channelLock = new Object();
    private volatile boolean channelsInitialized;
    private volatile boolean disposed;
    private EventListener instanceListener;
    private final Object permLock = new Object();
    private final Map<Integer, PermissionCallback> pendingPermCallbacks = new HashMap<>();

    public NativeNotificationsHost(Context context) {
        this(context, resolveDefaultIcon(context));
    }

    public NativeNotificationsHost(Context context, int smallIconResId) {
        Objects.requireNonNull(context, "context");
        final Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
        this.manager = (NotificationManager) this.appContext.getSystemService(Context.NOTIFICATION_SERVICE);
        this.smallIconResId = smallIconResId != 0 ? smallIconResId : android.R.drawable.ic_dialog_info;
        ensureChannels();
    }

    private static int resolveDefaultIcon(Context context) {
        if (context == null) return android.R.drawable.ic_dialog_info;
        final int appIcon = context.getApplicationInfo() != null ? context.getApplicationInfo().icon : 0;
        return appIcon != 0 ? appIcon : android.R.drawable.ic_dialog_info;
    }

    /** Registers or clears this host's push event listener (cleared automatically by {@link #dispose()}). */
    public void setListener(EventListener listener) {
        synchronized (EVENT_LOCK) {
            if (disposed) {
                if (activeEventListener == this.instanceListener) {
                    activeEventListener = null;
                }
                this.instanceListener = null;
                return;
            }
            if (activeEventListener == this.instanceListener || activeEventListener == null || listener != null) {
                activeEventListener = listener;
            }
            this.instanceListener = listener;
        }
    }

    /** Sets the process-wide push event listener; prefer {@link #setListener(EventListener)} + {@link #dispose()}. */
    public static void setEventListener(EventListener listener) {
        synchronized (EVENT_LOCK) {
            activeEventListener = listener;
        }
    }

    /** Clears queued click/dismiss events without delivering them. */
    public static void clearPendingEvents() {
        synchronized (EVENT_LOCK) {
            PENDING_EVENTS.clear();
        }
    }

    /** Detaches this host's event listener and cancels pending permission callbacks to avoid leaks. */
    public void dispose() {
        disposed = true;
        synchronized (EVENT_LOCK) {
            if (this.instanceListener != null && activeEventListener == this.instanceListener) {
                activeEventListener = null;
            }
            this.instanceListener = null;
        }
        synchronized (permLock) {
            pendingPermCallbacks.clear();
        }
    }

    static void dispatchEvent(int kind, String id, String actionId, Integer actionIndex) {
        if (kind != EVENT_CLICKED && kind != EVENT_DISMISSED && kind != EVENT_REPLIED) return;
        if (!NotificationValidator.isValidId(id)) return;
        final boolean hasAction = kind != EVENT_DISMISSED
                && actionIndex != null
                && actionIndex >= 0
                && actionIndex < NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS;
        final Integer safeAction = hasAction ? actionIndex : null;
        final String safeActionId =
                hasAction && NotificationValidator.isValidActionId(actionId) ? actionId : null;
        final EventRecord rec = new EventRecord(kind, id, safeActionId, safeAction);
        final EventListener listener;
        synchronized (EVENT_LOCK) {
            if (PENDING_EVENTS.size() >= NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_EVENTS) {
                PENDING_EVENTS.removeFirst();
            }
            PENDING_EVENTS.addLast(rec);
            listener = activeEventListener;
        }
        if (listener != null) {
            listener.onNotificationEvent(rec);
        }
    }

    /** Checks notification permission ({@code POST_NOTIFICATIONS} on API 33+ and channel enablement). */
    public int checkPermission() {
        return checkPermission(null);
    }

    /**
     * Checks notification permission, distinguishing unprompted {@link #PERM_NOT_DETERMINED}
     * from {@link #PERM_DENIED} on API 33+.
     */
    public int checkPermission(Activity activity) {
        if (manager == null) return PERM_NOT_DETERMINED;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            final int perm = appContext.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS);
            if (perm != PackageManager.PERMISSION_GRANTED) {
                if (activity != null && activity.shouldShowRequestPermissionRationale(
                        Manifest.permission.POST_NOTIFICATIONS)) {
                    return PERM_DENIED;
                }
                return wasPermissionRequested() ? PERM_DENIED : PERM_NOT_DETERMINED;
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N && !manager.areNotificationsEnabled()) {
            return PERM_DENIED;
        }
        return PERM_GRANTED;
    }

    /**
     * Prompts for {@code POST_NOTIFICATIONS} on API 33+ via {@code activity.requestPermissions}
     * (without retaining {@code activity}). Forward {@link Activity#onRequestPermissionsResult}
     * to {@link #onRequestPermissionsResult(int, String[], int[])}.
     */
    public int requestPermission(Activity activity, int requestCode, PermissionCallback callback) {
        if (manager == null) {
            if (callback != null) callback.onPermissionResult(PERM_NOT_DETERMINED);
            return STATUS_UNSUPPORTED;
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            if (callback != null) callback.onPermissionResult(checkPermission(activity));
            return STATUS_OK;
        }
        if (appContext.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                == PackageManager.PERMISSION_GRANTED) {
            if (callback != null) callback.onPermissionResult(checkPermission(activity));
            return STATUS_OK;
        }
        if (activity == null) {
            if (callback != null) callback.onPermissionResult(checkPermission(null));
            return STATUS_UNSUPPORTED;
        }
        markPermissionRequested();
        if (callback != null && !disposed) {
            synchronized (permLock) {
                pendingPermCallbacks.put(requestCode, callback);
            }
        }
        try {
            activity.requestPermissions(new String[] { Manifest.permission.POST_NOTIFICATIONS }, requestCode);
        } catch (Throwable t) {
            synchronized (permLock) {
                pendingPermCallbacks.remove(requestCode);
            }
            throw t;
        }
        return STATUS_OK;
    }

    /** Removes a cancelled or detached permission request callback to avoid leaks. */
    public void cancelPermissionRequest(int requestCode) {
        synchronized (permLock) {
            pendingPermCallbacks.remove(requestCode);
        }
    }

    /** Completes a pending {@link #requestPermission(Activity, int, PermissionCallback)} request. */
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        final PermissionCallback callback;
        synchronized (permLock) {
            callback = pendingPermCallbacks.remove(requestCode);
        }
        if (callback == null || disposed) return;
        boolean granted = false;
        if (permissions != null && grantResults != null) {
            final int len = Math.min(permissions.length, grantResults.length);
            for (int i = 0; i < len; i++) {
                if (Manifest.permission.POST_NOTIFICATIONS.equals(permissions[i])
                        && grantResults[i] == PackageManager.PERMISSION_GRANTED) {
                    granted = true;
                    break;
                }
            }
        }
        if (granted) {
            callback.onPermissionResult(checkPermission(null));
        } else {
            callback.onPermissionResult(PERM_DENIED);
        }
    }

    /**
     * Displays or replaces the notification identified by {@code id}.
     * Returns a {@code STATUS_*} code matching {@code NvModStatus}.
     */
    @SuppressWarnings("deprecation")
    public int scheduleOrShow(
            String id,
            String title,
            String body,
            String subtitle,
            String tag,
            int urgency,
            boolean silent,
            List<NotificationValidator.Action> actions) {
        if (manager == null) {
            return STATUS_UNSUPPORTED;
        }
        final NotificationValidator.SanitizedRequest clean =
                NotificationValidator.validateAndSanitize(id, title, body, subtitle, tag, actions);
        if (clean == null) {
            return STATUS_INVALID_ARG;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && appContext.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                        != PackageManager.PERMISSION_GRANTED) {
            return STATUS_PERMISSION_DENIED;
        }
        ensureChannels();
        final String channelId = selectChannelId(urgency, silent);

        final Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(appContext, channelId)
                : new Notification.Builder(appContext);

        final String safeId = clean.id;
        final String safeTitle = clean.title;
        final String safeBody = clean.body;
        final String safeSubtitle = clean.subtitle;
        final String safeTag = clean.tag;
        final List<NotificationValidator.Action> safeActions = clean.actions;

        builder.setSmallIcon(smallIconResId)
                .setContentTitle(safeTitle)
                .setContentText(safeBody)
                .setAutoCancel(true)
                .setContentIntent(buildEventPendingIntent(
                        NotificationActionReceiver.ACTION_CLICKED,
                        safeId,
                        null,
                        NotificationActionReceiver.NO_ACTION_INDEX,
                        0))
                .setDeleteIntent(buildEventPendingIntent(
                        NotificationActionReceiver.ACTION_DISMISSED,
                        safeId,
                        null,
                        NotificationActionReceiver.NO_ACTION_INDEX,
                        1));

        if (!safeBody.isEmpty()) {
            builder.setStyle(new Notification.BigTextStyle().bigText(safeBody));
        }
        if (safeSubtitle != null && !safeSubtitle.isEmpty()) {
            builder.setSubText(safeSubtitle);
        }
        if (safeTag != null && !safeTag.isEmpty()) {
            builder.setGroup(safeTag);
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            if (urgency == URGENCY_LOW) {
                builder.setPriority(Notification.PRIORITY_LOW);
            } else if (urgency == URGENCY_CRITICAL) {
                builder.setPriority(Notification.PRIORITY_HIGH);
            } else {
                builder.setPriority(Notification.PRIORITY_DEFAULT);
            }
            if (silent) {
                builder.setSound(null);
            }
        }

        final int count = Math.min(safeActions.size(), NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS);
        for (int i = 0; i < count; i++) {
            final NotificationValidator.Action action = safeActions.get(i);
            final PendingIntent pi = buildEventPendingIntent(
                    NotificationActionReceiver.ACTION_CLICKED,
                    safeId,
                    action.id,
                    i,
                    10 + i);
            builder.addAction(new Notification.Action.Builder(null, action.label, pi).build());
        }

        try {
            manager.notify(safeId, stableNotificationId(safeId), builder.build());
            return STATUS_OK;
        } catch (SecurityException ex) {
            return STATUS_PERMISSION_DENIED;
        }
    }

    /** Cancels a single notification by its deterministic string {@code id}. */
    public int cancel(String id) {
        if (manager == null) return STATUS_UNSUPPORTED;
        if (!NotificationValidator.isValidId(id)) return STATUS_INVALID_ARG;
        manager.cancel(id, stableNotificationId(id));
        return STATUS_OK;
    }

    /** Cancels every active notification owned by this application. */
    public int cancelAll() {
        if (manager == null) return STATUS_UNSUPPORTED;
        manager.cancelAll();
        return STATUS_OK;
    }

    /** Atomically drains all queued click and dismiss events in FIFO order. */
    public List<EventRecord> pollEvents() {
        synchronized (EVENT_LOCK) {
            final List<EventRecord> out = new ArrayList<>(PENDING_EVENTS.size());
            while (!PENDING_EVENTS.isEmpty()) {
                out.add(PENDING_EVENTS.removeFirst());
            }
            return out;
        }
    }

    private boolean wasPermissionRequested() {
        final SharedPreferences prefs = appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
        return prefs != null && prefs.getBoolean(KEY_PERM_REQUESTED, false);
    }

    private void markPermissionRequested() {
        final SharedPreferences prefs = appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
        if (prefs != null) {
            prefs.edit().putBoolean(KEY_PERM_REQUESTED, true).apply();
        }
    }

    private void ensureChannels() {
        if (channelsInitialized || manager == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return;
        synchronized (channelLock) {
            if (channelsInitialized) return;
            createChannelIfMissing(CHANNEL_LOW, "Background Notifications", NotificationManager.IMPORTANCE_LOW, false);
            createChannelIfMissing(CHANNEL_NORMAL, "Notifications", NotificationManager.IMPORTANCE_DEFAULT, false);
            createChannelIfMissing(CHANNEL_CRITICAL, "Urgent Notifications", NotificationManager.IMPORTANCE_HIGH, false);
            createChannelIfMissing(CHANNEL_SILENT, "Silent Notifications", NotificationManager.IMPORTANCE_LOW, true);
            channelsInitialized = true;
        }
    }

    private void createChannelIfMissing(String id, String name, int importance, boolean silent) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return;
        if (manager.getNotificationChannel(id) != null) return;
        final NotificationChannel ch = new NotificationChannel(id, name, importance);
        if (silent) {
            ch.setSound(null, null);
            ch.enableVibration(false);
        }
        manager.createNotificationChannel(ch);
    }

    private static String selectChannelId(int urgency, boolean silent) {
        if (silent) return CHANNEL_SILENT;
        if (urgency == URGENCY_LOW) return CHANNEL_LOW;
        if (urgency == URGENCY_CRITICAL) return CHANNEL_CRITICAL;
        return CHANNEL_NORMAL;
    }

    private PendingIntent buildEventPendingIntent(
            String action,
            String id,
            String actionId,
            int actionIndex,
            int salt) {
        final Intent intent = new Intent(appContext, NotificationActionReceiver.class);
        intent.setAction(action);
        intent.setData(Uri.fromParts("nvnotif", id, Integer.toString(salt)));
        intent.putExtra(NotificationActionReceiver.EXTRA_ID, id);
        intent.putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, actionIndex);
        if (actionId != null) {
            intent.putExtra(NotificationActionReceiver.EXTRA_ACTION_ID, actionId);
        }
        int flags = PendingIntent.FLAG_UPDATE_CURRENT;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            flags |= PendingIntent.FLAG_IMMUTABLE;
        }
        return PendingIntent.getBroadcast(appContext, stableRequestCode(id, salt), intent, flags);
    }

    static int stableNotificationId(String id) {
        return id.hashCode() & 0x7FFFFFFF;
    }

    private static int stableRequestCode(String id, int salt) {
        return ((id.hashCode() * 31) ^ salt) & 0x7FFFFFFF;
    }
}
