package io.github.nativeview.notifications;

import android.Manifest;
import android.app.Activity;
import android.app.Notification;
import android.app.NotificationManager;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.os.Build;
import android.service.notification.StatusBarNotification;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Zero-AndroidX, zero-Firebase Android host for {@code NotificationsSpec}: posting through
 * {@link NotificationManager} and {@link Notification.Builder}, app channels, {@code AlarmManager}
 * scheduling with reboot persistence, {@code RemoteInput} replies, launch-Activity taps, and a
 * pluggable {@link PushTokenProvider} for remote push.
 *
 * Forward the launch Activity's {@code onCreate} / {@code onNewIntent} intents to
 * {@link #handleLaunchIntent(Intent)} so body taps and foreground action buttons produce
 * {@code Clicked} events.
 */
public final class NativeNotificationsHost {
    public static final int STATUS_OK = 0;
    public static final int STATUS_UNSUPPORTED = -2;
    public static final int STATUS_PERMISSION_DENIED = -3;
    public static final int STATUS_INVALID_ARG = -4;
    public static final int STATUS_NOT_FOUND = -5;
    public static final int STATUS_CANCELLED = -6;
    public static final int STATUS_IO_ERROR = -7;
    public static final int STATUS_INTERNAL_ERROR = -8;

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

    /** One scheduled notification mirroring {@code PendingNotificationInfo}. */
    public static final class PendingInfo {
        public final String id;
        public final String title;
        public final String channelId;
        public final long nextFireUnixMs;
        public final boolean repeats;

        PendingInfo(String id, String title, String channelId, long nextFireUnixMs, boolean repeats) {
            this.id = id;
            this.title = title;
            this.channelId = channelId;
            this.nextFireUnixMs = nextFireUnixMs;
            this.repeats = repeats;
        }
    }

    /** Callback invoked when an asynchronous {@code POST_NOTIFICATIONS} permission request completes. */
    public interface PermissionCallback {
        void onPermissionResult(int permission);
    }

    private final Context appContext;
    private final NotificationManager manager;
    private final int smallIconResId;
    private final Object listenerLock = new Object();
    private NotificationEvents.Listener listener;
    private volatile boolean disposed;
    private final Object permLock = new Object();
    private final Map<Integer, PermissionCallback> pendingPermCallbacks = new HashMap<>();

    public NativeNotificationsHost(Context context) {
        this(context, 0);
    }

    /** {@code smallIconResId = 0} keeps the last remembered icon (or the app icon). */
    public NativeNotificationsHost(Context context, int smallIconResId) {
        Objects.requireNonNull(context, "context");
        final Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
        this.manager = (NotificationManager) this.appContext.getSystemService(Context.NOTIFICATION_SERVICE);
        if (smallIconResId != 0) NotificationPoster.rememberSmallIcon(this.appContext, smallIconResId);
        this.smallIconResId = smallIconResId != 0 ? smallIconResId : NotificationPoster.resolveSmallIcon(this.appContext);
        NotificationChannels.ensureBuiltIns(manager);
    }

    /** Registers or replaces this host's listener (removed automatically by {@link #dispose()}). */
    public void setListener(NotificationEvents.Listener next) {
        synchronized (listenerLock) {
            NotificationEvents.removeListener(listener);
            listener = disposed ? null : next;
            NotificationEvents.addListener(listener);
        }
    }

    /** Clears queued interaction events and push messages without delivering them. */
    public static void clearPendingEvents() {
        NotificationEvents.clear();
    }

    /** Detaches this host's listener and cancels pending permission callbacks to avoid leaks. */
    public void dispose() {
        synchronized (permLock) {
            disposed = true;
            pendingPermCallbacks.clear();
        }
        setListener(null);
    }

    /** {@code true} on Android 16+ (API 36+) when the app is allowed to post promoted ongoing notifications. */
    public boolean canPostPromotedNotifications() {
        return NotificationLivePlatform.canPostPromotedNotifications(manager);
    }

    // ---- Permission ------------------------------------------------------------------------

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
        if (!NotificationPoster.hasPostPermission(appContext)) {
            if (activity != null && activity.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS)) {
                return PERM_DENIED;
            }
            return wasPermissionRequested() ? PERM_DENIED : PERM_NOT_DETERMINED;
        }
        return manager.areNotificationsEnabled() ? PERM_GRANTED : PERM_DENIED;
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
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || NotificationPoster.hasPostPermission(appContext)) {
            if (callback != null) callback.onPermissionResult(checkPermission(activity));
            return STATUS_OK;
        }
        if (activity == null) {
            if (callback != null) callback.onPermissionResult(checkPermission(null));
            return STATUS_UNSUPPORTED;
        }
        synchronized (permLock) {
            // Checked under the lock dispose() clears callbacks with: no prompt after teardown.
            if (disposed) return STATUS_CANCELLED;
            if (callback != null) pendingPermCallbacks.put(requestCode, callback);
        }
        markPermissionRequested();
        try {
            activity.requestPermissions(new String[] { Manifest.permission.POST_NOTIFICATIONS }, requestCode);
        } catch (Throwable t) {
            cancelPermissionRequest(requestCode);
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

    /**
     * Completes a pending {@link #requestPermission(Activity, int, PermissionCallback)} request.
     * Returns {@code true} when {@code requestCode} belonged to one of this host's requests.
     */
    public boolean onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        final PermissionCallback callback;
        synchronized (permLock) {
            callback = pendingPermCallbacks.remove(requestCode);
        }
        if (callback == null) return false;
        if (disposed) return true;
        boolean granted = false;
        if (permissions != null && grantResults != null) {
            final int len = Math.min(permissions.length, grantResults.length);
            for (int i = 0; i < len && !granted; i++) {
                granted = Manifest.permission.POST_NOTIFICATIONS.equals(permissions[i])
                        && grantResults[i] == PackageManager.PERMISSION_GRANTED;
            }
        }
        callback.onPermissionResult(granted ? checkPermission(null) : PERM_DENIED);
        return true;
    }

    private boolean wasPermissionRequested() {
        return appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).getBoolean(KEY_PERM_REQUESTED, false);
    }

    private void markPermissionRequested() {
        final SharedPreferences prefs = appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
        prefs.edit().putBoolean(KEY_PERM_REQUESTED, true).apply();
    }

    // ---- Posting, scheduling, cancellation ---------------------------------------------------

    /**
     * Validates, sanitizes, and displays {@code request} now, or persists and arms it when it has a
     * scheduled trigger. Replaces any delivered or pending notification with the same id. Returns a
     * {@code STATUS_*} code matching {@code NvModStatus}.
     */
    public int scheduleOrShow(NotificationContent request) {
        if (manager == null) return STATUS_UNSUPPORTED;
        final NotificationContent clean = NotificationValidator.sanitize(request);
        if (clean == null) return STATUS_INVALID_ARG;
        if (!NotificationPoster.hasPostPermission(appContext)) return STATUS_PERMISSION_DENIED;
        // Reject an unknown channel before touching any delivered or pending notification.
        NotificationChannels.ensureBuiltIns(manager);
        if (clean.channelId != null && !NotificationChannels.exists(manager, clean.channelId)) {
            return STATUS_NOT_FOUND;
        }
        if (!clean.isScheduled()) {
            final int cancelled = NotificationScheduler.cancel(appContext, clean.id);
            if (cancelled != STATUS_OK) return cancelled;
            return NotificationPoster.post(appContext, manager, clean, smallIconResId);
        }
        manager.cancel(clean.id, stableNotificationId(clean.id));
        return NotificationScheduler.schedule(appContext, clean, System.currentTimeMillis());
    }

    /** Cancels the delivered notification and any pending schedule identified by {@code id}. */
    public int cancel(String id) {
        if (manager == null) return STATUS_UNSUPPORTED;
        if (!NotificationValidator.isValidId(id)) return STATUS_INVALID_ARG;
        manager.cancel(id, stableNotificationId(id));
        NotificationLiveStore.remove(appContext, id);
        return NotificationScheduler.cancel(appContext, id);
    }

    /** Extra key attached to Android Live Updates posted by {@code nativeview-widgets}. */
    static final String WIDGET_LIVE_UPDATE_EXTRA_ACTIVITY_ID =
            "io.github.nativeview.widgets.EXTRA_ACTIVITY_ID";

    /**
     * Returns {@code true} when {@code sbn} belongs to {@code nativeview-notifications} rather
     * than a sibling module (such as {@code nativeview-widgets} Live Updates) or unrelated package
     * notification.
     */
    static boolean isOwnedStatusBarNotification(StatusBarNotification sbn) {
        if (sbn == null) return false;
        final String tag = sbn.getTag();
        if (!NotificationValidator.isValidId(tag)) return false;
        final Notification notification = sbn.getNotification();
        if (notification != null
                && notification.extras != null
                && notification.extras.containsKey(WIDGET_LIVE_UPDATE_EXTRA_ACTIVITY_ID)) {
            return false;
        }
        return sbn.getId() == stableNotificationId(tag);
    }

    /**
     * Cancels every pending schedule, active live notification, and delivered notification owned by
     * {@code nativeview-notifications}. Leaves sibling modules (such as {@code nativeview-widgets}
     * Live Updates) and unrelated package notifications intact.
     */
    public int cancelAll() {
        if (manager == null) return STATUS_UNSUPPORTED;
        try {
            final StatusBarNotification[] active = manager.getActiveNotifications();
            if (active != null) {
                for (StatusBarNotification sbn : active) {
                    if (isOwnedStatusBarNotification(sbn)) {
                        manager.cancel(sbn.getTag(), sbn.getId());
                    }
                }
            }
        } catch (RuntimeException ignored) {
            // Fall through to cancel tracked live ids and pending schedules below.
        }
        for (String liveId : NotificationLiveStore.clearAndReturnIds(appContext)) {
            if (NotificationValidator.isValidId(liveId)) {
                manager.cancel(liveId, stableNotificationId(liveId));
            }
        }
        return NotificationScheduler.cancelAll(appContext);
    }

    /**
     * Explicitly cancels every notification posted by this application package (including sibling
     * modules such as {@code nativeview-widgets} Live Updates and any other package notifications),
     * plus all {@code nativeview-notifications} pending schedules and live notification tracking.
     */
    public int cancelAllPackage() {
        if (manager == null) return STATUS_UNSUPPORTED;
        manager.cancelAll();
        NotificationLiveStore.clear(appContext);
        return NotificationScheduler.cancelAll(appContext);
    }

    /** Scheduled notifications that have not fired (repeating ones stay listed). */
    public List<PendingInfo> listPending() {
        final List<NotificationScheduleStore.Entry> entries = NotificationScheduleStore.load(appContext);
        final List<PendingInfo> out = new ArrayList<>(entries.size());
        for (NotificationScheduleStore.Entry e : entries) {
            final NotificationContent c = e.content;
            out.add(new PendingInfo(c.id, c.title, c.channelId, e.nextFireMs, c.trigger.repeats));
        }
        return out;
    }

    /** Ids of this host's notifications currently shown in the notification shade (at most {@code MAX_NOTIFICATION_PENDING_LIST}). */
    public List<String> listDelivered() {
        if (manager == null) return Collections.emptyList();
        final StatusBarNotification[] active = manager.getActiveNotifications();
        final int cap = NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_LIST;
        final List<String> out = new ArrayList<>(Math.min(active.length, cap));
        for (StatusBarNotification sbn : active) {
            if (out.size() >= cap) break;
            if (isOwnedStatusBarNotification(sbn)) out.add(sbn.getTag());
        }
        return out;
    }

    // ---- Channels, badge, foreground presentation ------------------------------------------

    public int upsertChannel(NotificationChannels.Spec channel) {
        return NotificationChannels.upsert(manager, channel);
    }

    public int deleteChannel(String channelId) {
        return NotificationChannels.delete(manager, channelId);
    }

    /**
     * Sets the app badge number shown by launchers through {@link Notification#number} on
     * notifications posted from now on ({@code null} / {@code 0} clears it). A request's own
     * {@code badge} overrides and updates the tracked value.
     */
    public int setBadgeCount(Integer count) {
        if (count != null && count < 0) return STATUS_INVALID_ARG;
        NotificationPoster.setBadge(appContext, count != null ? count : 0);
        return STATUS_OK;
    }

    public int badgeCount() {
        return NotificationPoster.badge(appContext);
    }

    /**
     * Controls notifications posted while the app is in the foreground: without a banner or sound
     * they post quietly (no heads-up, no sound); without a banner and list entry they are not shown;
     * without a badge they carry no launcher badge.
     */
    public void setForegroundPresentation(boolean showBanner, boolean playSound, boolean updateBadge, boolean addToList) {
        NotificationPoster.setPresentation((showBanner ? NotificationPoster.PRESENT_BANNER : 0)
                | (playSound ? NotificationPoster.PRESENT_SOUND : 0)
                | (updateBadge ? NotificationPoster.PRESENT_BADGE : 0)
                | (addToList ? NotificationPoster.PRESENT_LIST : 0));
    }

    // ---- Events ------------------------------------------------------------------------------

    /**
     * Dispatches the {@code Clicked} event carried by a notification launch intent (body tap or
     * {@code foreground = true} action button). Call from the launch Activity's {@code onCreate}
     * and {@code onNewIntent}. Each tap dispatches once: re-reading the same intent, Activity
     * recreation, and launches from Recents return {@code false}. Intents that are not NativeView
     * launch intents go to the installed {@link PushTokenProvider#handleLaunchIntent}, which
     * reports taps on notifications the transport displayed itself.
     */
    public boolean handleLaunchIntent(Intent intent) {
        return NotificationIntents.consumeLaunch(appContext, intent);
    }

    /** Atomically drains queued click, reply, and dismiss events in FIFO order. */
    public List<NotificationEvents.Record> pollEvents() {
        return NotificationEvents.drainEvents();
    }

    /** Atomically drains queued inbound remote push messages in FIFO order. */
    public List<NotificationEvents.PushMessage> pollPushMessages() {
        return NotificationEvents.drainPush();
    }

    // ---- Remote push -------------------------------------------------------------------------

    /** Installs the process-wide push transport ({@code null} disables remote push). */
    public static void setPushTokenProvider(PushTokenProvider provider) {
        NotificationPush.setProvider(provider);
    }

    public static PushTokenProvider getPushTokenProvider() {
        return NotificationPush.provider();
    }

    /** Transport kind of the installed provider ({@code 0} = none). */
    public static int pushTransportKind() {
        return NotificationPush.providerTransport();
    }

    /**
     * Reports a new or rotated device token from a push transport (e.g. FCM {@code onNewToken}).
     * Persists it and notifies listeners; returns {@code false} for an invalid token or transport.
     */
    public static boolean onPushTokenRefreshed(Context context, int transport, String token) {
        return NotificationPush.storeToken(context, transport, token);
    }

    /** Process-wide hook invoked for inbound remote push data payloads before default queueing. */
    @FunctionalInterface
    public interface RemotePushDataHandler {
        /** Returns {@code true} if the handler consumed the data payload. */
        boolean handle(Context context, Map<String, String> data);
    }

    private static final CopyOnWriteArrayList<RemotePushDataHandler> remotePushDataHandlers =
            new CopyOnWriteArrayList<>();

    /** Registers a handler for inbound remote push data payloads (e.g. Live Activity updates). */
    public static void addRemotePushDataHandler(RemotePushDataHandler handler) {
        if (handler != null) {
            remotePushDataHandlers.addIfAbsent(handler);
        }
    }

    /** Removes a previously registered {@link RemotePushDataHandler}. */
    public static void removeRemotePushDataHandler(RemotePushDataHandler handler) {
        if (handler != null) {
            remotePushDataHandlers.remove(handler);
        }
    }

    /**
     * Reports an inbound remote push. It is queued for {@link #pollPushMessages()} and delivered to
     * listeners; a non-silent payload with a title is also shown as a notification whose taps carry
     * {@code isRemote = true}. A missing or invalid {@code id} is replaced by a generated one.
     */
    public static NotificationEvents.PushMessage onRemotePushReceived(
            Context context,
            String id,
            String title,
            String body,
            String url,
            boolean silent,
            Map<String, String> data,
            long receivedUnixMs) {
        if (NotificationLivePush.isLivePush(data)
                && NotificationLivePush.handle(context, id, title, body, url, data)) {
            return null;
        }
        if (data != null && !data.isEmpty() && !remotePushDataHandlers.isEmpty()) {
            for (RemotePushDataHandler handler : remotePushDataHandlers) {
                try {
                    if (handler.handle(context, data)) {
                        return null;
                    }
                } catch (RuntimeException ignored) {
                    // Never let an optional push data handler break FCM delivery.
                }
            }
        }
        return NotificationPush.received(context, id, title, body, url, silent, data, receivedUnixMs);
    }

    /**
     * Reports that a push transport displayed a notification itself (outside this host, e.g. FCM
     * while the app is in the background), so one later tap on it is accepted by
     * {@link #onRemoteNotificationOpened} with exactly these values. Call it before the notification
     * is shown, from the thread that delivers the message (the write is synchronous). Returns
     * {@code false} for an invalid {@code messageId} or an already reported payload.
     */
    public static boolean onRemoteNotificationDelivered(
            Context context, String messageId, String id, String url, Map<String, String> data) {
        return NotificationPush.delivered(context, messageId, id, url, data);
    }

    /**
     * Withdraws a payload reported through {@link #onRemoteNotificationDelivered} that will never be
     * tapped as a transport-displayed notification (e.g. the transport handed it to
     * {@link #onRemotePushReceived} instead). Returns {@code true} when it was remembered.
     */
    public static boolean onRemoteNotificationRevoked(
            Context context, String messageId, String id, String url, Map<String, String> data) {
        return NotificationPush.revoked(context, messageId, id, url, data);
    }

    /**
     * Reports a tap on a notification a push transport displayed itself, typically from
     * {@link PushTokenProvider#handleLaunchIntent}. Dispatches a body {@code Clicked} event with
     * {@code isRemote = true} and {@code foreground = true} only when the same
     * {@code messageId}, {@code id}, {@code url}, and {@code data} were reported through
     * {@link #onRemoteNotificationDelivered} and not opened yet, so forged, tampered, and
     * re-delivered launch intents dispatch nothing. {@code id} (falling back to {@code messageId}),
     * {@code url}, and {@code data} are validated like a posted notification's. Never cancels a
     * notification.
     */
    public static boolean onRemoteNotificationOpened(
            Context context, String messageId, String id, String url, Map<String, String> data) {
        return NotificationPush.opened(context, messageId, id, url, data) != null;
    }

    /** Completion of {@link #registerPush} / {@link #unregisterPush}, invoked at most once. */
    public interface PushCallback {
        void onComplete(int status, int transport, String token);
    }

    /**
     * Registers with the installed provider; completes once with the provider's transport and the
     * persisted token, or with a status.
     */
    public void registerPush(PushCallback callback) {
        final PushTokenProvider provider = NotificationPush.provider();
        if (provider == null) {
            callback.onComplete(STATUS_UNSUPPORTED, NotificationPush.TRANSPORT_NONE, null);
            return;
        }
        final int transport = NotificationPush.transportOf(provider);
        final AtomicBoolean done = new AtomicBoolean();
        try {
            provider.registerToken((status, token) -> {
                if (!done.compareAndSet(false, true)) return;
                if (status != STATUS_OK) {
                    callback.onComplete(status < 0 ? status : STATUS_INTERNAL_ERROR, transport, null);
                } else if (!NotificationPush.storeToken(appContext, transport, token)) {
                    callback.onComplete(STATUS_INVALID_ARG, transport, null);
                } else {
                    callback.onComplete(STATUS_OK, transport, token);
                }
            });
        } catch (RuntimeException e) {
            if (done.compareAndSet(false, true)) callback.onComplete(STATUS_INTERNAL_ERROR, transport, null);
        }
    }

    /** Unregisters with the installed provider and forgets the persisted token on success. */
    public void unregisterPush(PushCallback callback) {
        final PushTokenProvider provider = NotificationPush.provider();
        if (provider == null) {
            callback.onComplete(STATUS_UNSUPPORTED, NotificationPush.TRANSPORT_NONE, null);
            return;
        }
        final int transport = NotificationPush.transportOf(provider);
        final AtomicBoolean done = new AtomicBoolean();
        try {
            provider.unregisterToken((status, ignored) -> {
                if (!done.compareAndSet(false, true)) return;
                if (status == STATUS_OK) NotificationPush.clearToken(appContext);
                callback.onComplete(status <= STATUS_OK ? status : STATUS_INTERNAL_ERROR, transport, null);
            });
        } catch (RuntimeException e) {
            if (done.compareAndSet(false, true)) callback.onComplete(STATUS_INTERNAL_ERROR, transport, null);
        }
    }

    /** Persisted registration as one consistent snapshot, or {@code null} when not registered. */
    public NotificationPush.Registration currentPushRegistration() {
        return NotificationPush.current(appContext);
    }

    static int stableNotificationId(String id) {
        return id.hashCode() & 0x7FFFFFFF;
    }
}
