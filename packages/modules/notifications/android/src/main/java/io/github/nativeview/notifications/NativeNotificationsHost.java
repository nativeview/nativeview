package io.github.nativeview.notifications;

import android.Manifest;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;

/**
 * Zero-AndroidX Android host for {@code NotificationsSpec} backed directly by
 * {@link NotificationManager}, {@link NotificationChannel} (API 26+), and
 * {@link Notification.Builder}.
 */
public final class NativeNotificationsHost {
    public static final int PERM_NOT_DETERMINED = 0;
    public static final int PERM_DENIED = 1;
    public static final int PERM_GRANTED = 2;
    public static final int PERM_PROVISIONAL = 3;

    public static final int URGENCY_LOW = 0;
    public static final int URGENCY_NORMAL = 1;
    public static final int URGENCY_CRITICAL = 2;

    public static final int EVENT_CLICKED = 1;
    public static final int EVENT_DISMISSED = 2;

    private static final String CHANNEL_LOW = "nv_notifications_low";
    private static final String CHANNEL_NORMAL = "nv_notifications_normal";
    private static final String CHANNEL_CRITICAL = "nv_notifications_critical";
    private static final String CHANNEL_SILENT = "nv_notifications_silent";

    /** Polled click/dismiss record mirroring {@code NotificationEventRecord}. */
    public static final class EventRecord {
        public final int kind;
        public final String id;
        public final Integer actionIndex;

        public EventRecord(int kind, String id, Integer actionIndex) {
            this.kind = kind;
            this.id = id;
            this.actionIndex = actionIndex;
        }
    }

    /** Optional push listener notified immediately when a notification is clicked or dismissed. */
    public interface EventListener {
        void onNotificationEvent(EventRecord record);
    }

    private static final Object EVENT_LOCK = new Object();
    private static final ArrayDeque<EventRecord> PENDING_EVENTS = new ArrayDeque<>();
    private static volatile EventListener eventListener;

    private final Context appContext;
    private final NotificationManager manager;
    private final int smallIconResId;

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

    public static void setEventListener(EventListener listener) {
        eventListener = listener;
    }

    static void dispatchEvent(int kind, String id, Integer actionIndex) {
        final EventRecord rec = new EventRecord(kind, id, actionIndex);
        synchronized (EVENT_LOCK) {
            if (PENDING_EVENTS.size() >= NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_EVENTS) {
                PENDING_EVENTS.removeFirst();
            }
            PENDING_EVENTS.addLast(rec);
        }
        final EventListener listener = eventListener;
        if (listener != null) {
            listener.onNotificationEvent(rec);
        }
    }

    /** Checks notification permission ({@code POST_NOTIFICATIONS} on API 33+ and channel enablement). */
    public int checkPermission() {
        if (manager == null) return PERM_DENIED;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            final int perm = appContext.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS);
            if (perm != PackageManager.PERMISSION_GRANTED) {
                return PERM_DENIED;
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N && !manager.areNotificationsEnabled()) {
            return PERM_DENIED;
        }
        return PERM_GRANTED;
    }

    /** Displays or replaces the notification identified by {@code id}. */
    @SuppressWarnings("deprecation")
    public void scheduleOrShow(
            String id,
            String title,
            String body,
            String subtitle,
            String tag,
            int urgency,
            boolean silent,
            List<String> actionLabels) {
        if (manager == null || id == null || id.isEmpty() || title == null || title.isEmpty()) {
            throw new IllegalArgumentException("invalid notification request");
        }
        ensureChannels();
        final String channelId = selectChannelId(urgency, silent);

        final Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(appContext, channelId)
                : new Notification.Builder(appContext);

        builder.setSmallIcon(smallIconResId)
                .setContentTitle(title)
                .setContentText(body != null ? body : "")
                .setAutoCancel(true)
                .setContentIntent(buildEventPendingIntent(
                        NotificationActionReceiver.ACTION_CLICKED,
                        id,
                        NotificationActionReceiver.NO_ACTION_INDEX,
                        stableRequestCode(id, 0)))
                .setDeleteIntent(buildEventPendingIntent(
                        NotificationActionReceiver.ACTION_DISMISSED,
                        id,
                        NotificationActionReceiver.NO_ACTION_INDEX,
                        stableRequestCode(id, 1)));

        if (subtitle != null && !subtitle.isEmpty()) {
            builder.setSubText(subtitle);
        }
        if (tag != null && !tag.isEmpty()) {
            builder.setGroup(tag);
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

        if (actionLabels != null) {
            final int count = Math.min(actionLabels.size(), 4);
            for (int i = 0; i < count; i++) {
                final String label = actionLabels.get(i);
                if (label == null || label.isEmpty()) continue;
                final PendingIntent pi = buildEventPendingIntent(
                        NotificationActionReceiver.ACTION_CLICKED,
                        id,
                        i,
                        stableRequestCode(id, 10 + i));
                builder.addAction(new Notification.Action.Builder(null, label, pi).build());
            }
        }

        manager.notify(id, stableNotificationId(id), builder.build());
    }

    /** Cancels a single notification by its deterministic string {@code id}. */
    public void cancel(String id) {
        if (manager == null || id == null || id.isEmpty()) return;
        manager.cancel(id, stableNotificationId(id));
    }

    /** Cancels every active notification owned by this application. */
    public void cancelAll() {
        if (manager == null) return;
        manager.cancelAll();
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

    private void ensureChannels() {
        if (manager == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return;
        createChannelIfMissing(CHANNEL_LOW, "Background Notifications", NotificationManager.IMPORTANCE_LOW, false);
        createChannelIfMissing(CHANNEL_NORMAL, "Notifications", NotificationManager.IMPORTANCE_DEFAULT, false);
        createChannelIfMissing(CHANNEL_CRITICAL, "Urgent Notifications", NotificationManager.IMPORTANCE_HIGH, false);
        createChannelIfMissing(CHANNEL_SILENT, "Silent Notifications", NotificationManager.IMPORTANCE_LOW, true);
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
            int actionIndex,
            int requestCode) {
        final Intent intent = new Intent(appContext, NotificationActionReceiver.class);
        intent.setAction(action);
        intent.putExtra(NotificationActionReceiver.EXTRA_ID, id);
        intent.putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, actionIndex);
        int flags = PendingIntent.FLAG_UPDATE_CURRENT;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            flags |= PendingIntent.FLAG_IMMUTABLE;
        }
        return PendingIntent.getBroadcast(appContext, requestCode, intent, flags);
    }

    private static int stableNotificationId(String id) {
        return id.hashCode() & 0x7FFFFFFF;
    }

    private static int stableRequestCode(String id, int salt) {
        return ((id.hashCode() * 31) ^ salt) & 0x7FFFFFFF;
    }
}
