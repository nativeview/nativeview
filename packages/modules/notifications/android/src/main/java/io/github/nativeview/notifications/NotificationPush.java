package io.github.nativeview.notifications;

import android.app.NotificationManager;
import android.content.Context;
import android.content.SharedPreferences;

import java.util.Map;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Process-wide remote push state: the registered {@link PushTokenProvider}, the persisted current
 * registration (so it survives process death between token rotations), and inbound message
 * delivery into {@link NotificationEvents}.
 */
public final class NotificationPush {
    private NotificationPush() {}

    /** Consistent snapshot of the persisted push registration. */
    public static final class Registration {
        public final int transport;
        public final String token;

        Registration(int transport, String token) {
            this.transport = transport;
            this.token = token;
        }
    }

    static final int TRANSPORT_NONE = 0;
    static final int TRANSPORT_CUSTOM = 6;

    private static final String PREFS = "nv_notifications_push";
    private static final String KEY_TRANSPORT = "transport";
    private static final String KEY_TOKEN = "token";
    private static final AtomicLong FALLBACK_SEQ = new AtomicLong();

    private static final Object LOCK = new Object();
    private static volatile PushTokenProvider provider;

    static void setProvider(PushTokenProvider p) {
        provider = p;
    }

    static PushTokenProvider provider() {
        return provider;
    }

    /** Transport of the registered provider, or {@link #TRANSPORT_NONE}. */
    static int providerTransport() {
        final PushTokenProvider p = provider;
        return p == null ? TRANSPORT_NONE : transportOf(p);
    }

    /** {@code p}'s transport, coerced into the valid {@code PushTransportKind} range. */
    static int transportOf(PushTokenProvider p) {
        final int t = p.getTransportKind();
        return t > TRANSPORT_NONE && t <= TRANSPORT_CUSTOM ? t : TRANSPORT_CUSTOM;
    }

    private static Context app(Context ctx) {
        final Context app = ctx.getApplicationContext();
        return app != null ? app : ctx;
    }

    private static SharedPreferences prefs(Context ctx) {
        return app(ctx).getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** Persisted registration, or {@code null} when not registered. */
    static Registration current(Context ctx) {
        synchronized (LOCK) {
            final SharedPreferences p = prefs(ctx);
            final String token = p.getString(KEY_TOKEN, null);
            return token != null ? new Registration(p.getInt(KEY_TRANSPORT, TRANSPORT_NONE), token) : null;
        }
    }

    /** Validates and persists a new or rotated token, then notifies listeners. */
    static boolean storeToken(Context ctx, int transport, String token) {
        if (!NotificationValidator.isValidPushToken(token)
                || transport <= TRANSPORT_NONE
                || transport > TRANSPORT_CUSTOM) {
            return false;
        }
        final boolean changed;
        synchronized (LOCK) {
            final SharedPreferences p = prefs(ctx);
            changed = transport != p.getInt(KEY_TRANSPORT, TRANSPORT_NONE)
                    || !token.equals(p.getString(KEY_TOKEN, null));
            if (changed) p.edit().putInt(KEY_TRANSPORT, transport).putString(KEY_TOKEN, token).commit();
        }
        if (changed) NotificationEvents.notifyTokenChanged(transport, token);
        return true;
    }

    static void clearToken(Context ctx) {
        synchronized (LOCK) {
            prefs(ctx).edit().clear().commit();
        }
        NotificationEvents.notifyTokenChanged(TRANSPORT_NONE, null);
    }

    /**
     * Queues an inbound push and, for a visible ({@code silent = false}) payload with a title,
     * posts it as a local notification whose taps report {@code isRemote = true}.
     */
    static NotificationEvents.PushMessage received(
            Context ctx,
            String id,
            String title,
            String body,
            String url,
            boolean silent,
            Map<String, String> data,
            long receivedUnixMs) {
        final String safeId = NotificationValidator.isValidId(id)
                ? id
                : "push-" + receivedUnixMs + "-" + FALLBACK_SEQ.incrementAndGet();
        final NotificationEvents.PushMessage msg = NotificationEvents.dispatchPush(
                safeId, title, body, url, silent, NotificationEvents.fromMap(data), receivedUnixMs);
        if (!silent && msg.title != null) {
            final NotificationContent clean = NotificationValidator.sanitize(
                    NotificationContent.builder(msg.id, msg.title)
                            .body(msg.body != null ? msg.body : "")
                            .url(msg.url)
                            .data(msg.data)
                            .remote(true)
                            .build());
            if (clean != null) {
                final Context app = app(ctx);
                NotificationPoster.post(
                        app,
                        (NotificationManager) app.getSystemService(Context.NOTIFICATION_SERVICE),
                        clean,
                        NotificationPoster.resolveSmallIcon(app));
            }
        }
        return msg;
    }
}
