package io.github.nativeview.notifications;

import android.util.Log;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CopyOnWriteArrayList;

/**
 * Process-wide bounded FIFO queues and listener fan-out for notification interaction events and
 * inbound remote push messages.
 *
 * Receivers ({@link NotificationActionReceiver}), launch intents, and push transports run without a
 * host instance, so the queues are static; every ingress is sanitized here before it is queued.
 */
public final class NotificationEvents {
    private NotificationEvents() {}

    /** Polled interaction record mirroring {@code NotificationEventRecord}. */
    public static final class Record {
        public final int kind;
        public final String id;
        public final String actionId;
        public final Integer actionIndex;
        public final String replyText;
        public final String url;
        public final List<NotificationContent.DataEntry> data;
        public final boolean isRemote;
        /** {@code true} when the interaction opened the app (body taps, foreground actions). */
        public final boolean foreground;

        Record(
                int kind,
                String id,
                String actionId,
                Integer actionIndex,
                String replyText,
                String url,
                List<NotificationContent.DataEntry> data,
                boolean isRemote,
                boolean foreground) {
            this.kind = kind;
            this.id = id;
            this.actionId = actionId;
            this.actionIndex = actionIndex;
            this.replyText = replyText;
            this.url = url;
            this.data = data;
            this.isRemote = isRemote;
            this.foreground = foreground;
        }
    }

    /** Inbound remote push payload mirroring {@code PushMessageRecord}. */
    public static final class PushMessage {
        public final String id;
        public final String title;
        public final String body;
        public final String url;
        public final boolean silent;
        public final List<NotificationContent.DataEntry> data;
        public final long receivedUnixMs;

        PushMessage(
                String id,
                String title,
                String body,
                String url,
                boolean silent,
                List<NotificationContent.DataEntry> data,
                long receivedUnixMs) {
            this.id = id;
            this.title = title;
            this.body = body;
            this.url = url;
            this.silent = silent;
            this.data = data;
            this.receivedUnixMs = receivedUnixMs;
        }
    }

    /** Push listener notified synchronously on the thread that produced the event. */
    public interface Listener {
        void onNotificationEvent(Record record);

        /** The push token was registered or rotated ({@code token == null} after unregistering). */
        default void onPushTokenChanged(int transport, String token) {}

        /** A remote push payload arrived. */
        default void onPushReceived(PushMessage message) {}
    }

    private static final String TAG = "NvNotifications";
    private static final Object LOCK = new Object();
    private static final ArrayDeque<Record> EVENTS = new ArrayDeque<>();
    private static final ArrayDeque<PushMessage> PUSH = new ArrayDeque<>();
    private static final CopyOnWriteArrayList<Listener> LISTENERS = new CopyOnWriteArrayList<>();

    static void addListener(Listener listener) {
        if (listener != null) LISTENERS.addIfAbsent(listener);
    }

    static void removeListener(Listener listener) {
        if (listener != null) LISTENERS.remove(listener);
    }

    /** Clears both queues without delivering them. */
    public static void clear() {
        synchronized (LOCK) {
            EVENTS.clear();
            PUSH.clear();
        }
    }

    /**
     * Sanitizes and queues one interaction event, then notifies listeners. Invalid ids drop the
     * event; out-of-range action indices, invalid action ids, URLs, and data entries are cleared.
     * {@code url} and {@code data} travel with clicks and replies only. Dismissals are never
     * {@code foreground}; body clicks (no action) always are.
     */
    static Record dispatch(
            int kind,
            String id,
            String actionId,
            Integer actionIndex,
            CharSequence replyText,
            String url,
            List<NotificationContent.DataEntry> data,
            boolean isRemote,
            boolean foreground) {
        if (kind != NativeNotificationsHost.EVENT_CLICKED
                && kind != NativeNotificationsHost.EVENT_DISMISSED
                && kind != NativeNotificationsHost.EVENT_REPLIED) {
            return null;
        }
        if (!NotificationValidator.isValidId(id)) return null;
        final boolean interactive = kind != NativeNotificationsHost.EVENT_DISMISSED;
        final boolean hasAction = interactive
                && actionIndex != null
                && actionIndex >= 0
                && actionIndex < NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS;
        final String validActionId = hasAction && NotificationValidator.isValidActionId(actionId) ? actionId : null;
        final boolean bodyClick = kind == NativeNotificationsHost.EVENT_CLICKED && !hasAction;
        final Record rec = new Record(
                kind,
                id,
                validActionId,
                hasAction ? actionIndex : null,
                kind == NativeNotificationsHost.EVENT_REPLIED ? NotificationValidator.sanitizeReply(replyText) : null,
                interactive && NotificationValidator.isValidUrl(url) ? url : null,
                interactive ? sanitizeData(data) : Collections.emptyList(),
                isRemote,
                interactive && (bodyClick || foreground));
        synchronized (LOCK) {
            boundedAdd(EVENTS, rec);
        }
        fanOut(l -> l.onNotificationEvent(rec));
        return rec;
    }

    /** Sanitizes and queues one inbound remote push, then notifies listeners. */
    static PushMessage dispatchPush(
            String id,
            String title,
            String body,
            String url,
            boolean silent,
            List<NotificationContent.DataEntry> data,
            long receivedUnixMs) {
        final PushMessage msg = new PushMessage(
                id,
                boundedLine(title, NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES),
                boundedBody(body, NvNotificationsPolicy.MAX_NOTIFICATION_BODY_BYTES),
                NotificationValidator.isValidUrl(url) ? url : null,
                silent,
                sanitizeData(data),
                receivedUnixMs);
        synchronized (LOCK) {
            boundedAdd(PUSH, msg);
        }
        fanOut(l -> l.onPushReceived(msg));
        return msg;
    }

    static void notifyTokenChanged(int transport, String token) {
        fanOut(l -> l.onPushTokenChanged(transport, token));
    }

    private interface Delivery {
        void deliver(Listener listener);
    }

    /** Delivers to every listener; one throwing listener neither aborts fan-out nor the caller. */
    private static void fanOut(Delivery delivery) {
        for (Listener l : LISTENERS) {
            try {
                delivery.deliver(l);
            } catch (RuntimeException e) {
                Log.w(TAG, "notification listener threw", e);
            }
        }
    }

    /** Atomically drains queued interaction events in FIFO order. */
    public static List<Record> drainEvents() {
        synchronized (LOCK) {
            return drain(EVENTS);
        }
    }

    /** Atomically drains queued remote push messages in FIFO order. */
    public static List<PushMessage> drainPush() {
        synchronized (LOCK) {
            return drain(PUSH);
        }
    }

    private static <T> void boundedAdd(ArrayDeque<T> queue, T item) {
        if (queue.size() >= NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_EVENTS) {
            queue.removeFirst();
        }
        queue.addLast(item);
    }

    private static <T> List<T> drain(ArrayDeque<T> queue) {
        final List<T> out = new ArrayList<>(queue.size());
        while (!queue.isEmpty()) {
            out.add(queue.removeFirst());
        }
        return out;
    }

    private static String boundedLine(String s, int maxBytes) {
        final String clean = NotificationValidator.sanitizeOptionalLine(s);
        return clean != null ? NotificationValidator.truncateUtf8(clean, maxBytes) : null;
    }

    private static String boundedBody(String s, int maxBytes) {
        if (s == null) return null;
        return NotificationValidator.truncateUtf8(NotificationValidator.sanitizeBody(s), maxBytes);
    }

    /** Keeps valid entries only (first {@code MAX_NOTIFICATION_DATA_ENTRIES}, values truncated). */
    static List<NotificationContent.DataEntry> sanitizeData(List<NotificationContent.DataEntry> data) {
        if (data == null || data.isEmpty()) return Collections.emptyList();
        final List<NotificationContent.DataEntry> out = new ArrayList<>(Math.min(
                data.size(), NvNotificationsPolicy.MAX_NOTIFICATION_DATA_ENTRIES));
        for (NotificationContent.DataEntry e : data) {
            if (out.size() >= NvNotificationsPolicy.MAX_NOTIFICATION_DATA_ENTRIES) break;
            if (e == null || !NotificationValidator.isValidDataKey(e.key) || e.value == null) continue;
            out.add(new NotificationContent.DataEntry(e.key, boundedBody(
                    e.value, NvNotificationsPolicy.MAX_NOTIFICATION_DATA_VALUE_BYTES)));
        }
        return Collections.unmodifiableList(out);
    }

    /**
     * Converts a transport payload map (e.g. FCM {@code RemoteMessage.getData()}) into unsanitized
     * entries; {@link #dispatch} and {@link #dispatchPush} sanitize them.
     */
    static List<NotificationContent.DataEntry> fromMap(Map<String, String> map) {
        if (map == null || map.isEmpty()) return Collections.emptyList();
        final List<NotificationContent.DataEntry> out = new ArrayList<>(map.size());
        for (Map.Entry<String, String> e : map.entrySet()) {
            out.add(new NotificationContent.DataEntry(e.getKey(), e.getValue()));
        }
        return out;
    }
}
