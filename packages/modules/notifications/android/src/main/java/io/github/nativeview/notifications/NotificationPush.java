package io.github.nativeview.notifications;

import android.app.NotificationManager;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.util.Log;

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
    private static final String TAG = "NvNotifications";
    /**
     * {@link LaunchAuth#remoteTicket}s of notifications a transport displayed itself that were not
     * opened yet. Holds more than Android's per-app limit of 50 posted notifications. Additions are
     * durable: the tap may arrive in a new process.
     */
    private static final KeyRing DELIVERED = new KeyRing(NotificationIntents.PREFS, "remote_delivered", 64, true);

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

    /** Offers a non-NativeView launch intent to the installed provider; a throwing provider declines. */
    static boolean handleLaunchIntent(Context ctx, Intent intent) {
        final PushTokenProvider p = provider;
        if (p == null) return false;
        try {
            return p.handleLaunchIntent(app(ctx), intent);
        } catch (RuntimeException e) {
            Log.w(TAG, "push provider failed to handle a launch intent", e);
            return false;
        }
    }

    /** Remembers a transport-displayed notification's payload so one tap on it can be opened. */
    static boolean delivered(Context ctx, String messageId, String id, String url, Map<String, String> data) {
        return NotificationValidator.isValidId(messageId)
                && DELIVERED.add(app(ctx), LaunchAuth.remoteTicket(app(ctx), messageId, id, url, data));
    }

    /** Forgets a remembered payload (e.g. it was shown through the host after all). */
    static boolean revoked(Context ctx, String messageId, String id, String url, Map<String, String> data) {
        return NotificationValidator.isValidId(messageId)
                && DELIVERED.remove(app(ctx), LaunchAuth.remoteTicket(app(ctx), messageId, id, url, data));
    }

    /**
     * Dispatches a body {@code Clicked} ({@code isRemote}, {@code foreground}) for a tap on a
     * transport-displayed notification. Only a payload previously passed to {@link #delivered} with
     * the same values and not yet opened is accepted: a forged launch intent from another app (which
     * cannot compute a ticket), a genuine message id with a tampered {@code id} / {@code url} /
     * {@code data}, and a re-delivered intent all dispatch nothing. Never cancels a posted
     * notification. An invalid {@code id} falls back to {@code messageId}.
     */
    static NotificationEvents.Record opened(
            Context ctx, String messageId, String id, String url, Map<String, String> data) {
        if (!revoked(ctx, messageId, id, url, data)) return null;
        return NotificationEvents.dispatch(
                NativeNotificationsHost.EVENT_CLICKED,
                NotificationValidator.isValidId(id) ? id : messageId,
                null,
                null,
                null,
                url,
                NotificationEvents.fromMap(data),
                true,
                true);
    }
}
