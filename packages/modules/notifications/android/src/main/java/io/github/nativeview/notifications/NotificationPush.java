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
final class NotificationPush {
    private NotificationPush() {}

    static final int TRANSPORT_NONE = 0;
    static final int TRANSPORT_CUSTOM = 6;

    private static final String PREFS = "nv_notifications_push";
    private static final String KEY_TRANSPORT = "transport";
    private static final String KEY_TOKEN = "token";
    private static final AtomicLong FALLBACK_SEQ = new AtomicLong();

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
        if (p == null) return TRANSPORT_NONE;
        final int t = p.getTransportKind();
        return t > TRANSPORT_NONE && t <= TRANSPORT_CUSTOM ? t : TRANSPORT_CUSTOM;
    }

    private static SharedPreferences prefs(Context ctx) {
        return ctx.getApplicationContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    static String token(Context ctx) {
        return prefs(ctx).getString(KEY_TOKEN, null);
    }

    static int transport(Context ctx) {
        return prefs(ctx).getInt(KEY_TRANSPORT, TRANSPORT_NONE);
    }

    /** Validates and persists a new or rotated token, then notifies listeners. */
    static boolean storeToken(Context ctx, int transport, String token) {
        if (!NotificationValidator.isValidPushToken(token)
                || transport <= TRANSPORT_NONE
                || transport > TRANSPORT_CUSTOM) {
            return false;
        }
        final SharedPreferences p = prefs(ctx);
        final boolean changed = transport != p.getInt(KEY_TRANSPORT, TRANSPORT_NONE)
                || !token.equals(p.getString(KEY_TOKEN, null));
        if (changed) {
            p.edit().putInt(KEY_TRANSPORT, transport).putString(KEY_TOKEN, token).apply();
            NotificationEvents.notifyTokenChanged(transport, token);
        }
        return true;
    }

    static void clearToken(Context ctx) {
        prefs(ctx).edit().clear().apply();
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
                final Context app = ctx.getApplicationContext();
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
