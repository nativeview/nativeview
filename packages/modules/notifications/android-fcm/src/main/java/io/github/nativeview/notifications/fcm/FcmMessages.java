package io.github.nativeview.notifications.fcm;

import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.text.TextUtils;

import com.google.firebase.messaging.RemoteMessage;

import io.github.nativeview.notifications.NativeNotificationsHost;
import io.github.nativeview.notifications.NotificationValidator;

import java.util.Map;

/**
 * Maps FCM messages onto NativeView notification fields, for messages delivered while the app is in
 * the foreground ({@link NvFirebaseMessagingService#onMessageReceived}) and for taps on
 * notifications Firebase displayed itself while the app was in the background.
 *
 * A background tap launches the app with the message's payload as intent extras
 * ({@code google.message_id}, the sender's data keys, and transport keys such as
 * {@code google.sent_time} and {@code from}) instead of a signed NativeView launch intent. Any app
 * can send such an intent to the exported launch Activity, so a tap is only reported when its
 * message id, notification id, deep link, and data match a message this process received from FCM
 * ({@link #rememberDelivered}), and only once.
 */
final class FcmMessages {
    private FcmMessages() {}

    /** Data key that sets the notification id (defaults to the FCM message id). */
    static final String KEY_ID = "nv_id";
    /** Data key carrying the deep link (defaults to the notification's link). */
    static final String KEY_URL = "url";
    static final String KEY_MESSAGE_ID = "google.message_id";

    private static final String ACTION_RECEIVE = "com.google.android.c2dm.intent.RECEIVE";
    private static final String ACTION_RECEIVE_DIRECT_BOOT = "com.google.firebase.messaging.RECEIVE_DIRECT_BOOT";
    private static final String KEY_MESSAGE_TYPE = "message_type";
    private static final String MESSAGE_TYPE_GCM = "gcm";
    private static final String[] KEYS_NO_UI = {"gcm.n.noui", "gcm.notification.noui"};

    /** One of the host's remote-notification ingress points. */
    private interface Report {
        boolean apply(Context context, String messageId, String id, String url, Map<String, String> data);
    }

    /** {@code nv_id} when it is a valid id, else the FCM message id. */
    static String id(RemoteMessage message) {
        final String nvId = message.getData().get(KEY_ID);
        return NotificationValidator.isValidId(nvId) ? nvId : message.getMessageId();
    }

    /** A valid {@code url} data entry, falling back to {@code link}. */
    static String url(RemoteMessage message, String link) {
        final String url = message.getData().get(KEY_URL);
        return NotificationValidator.isValidUrl(url) ? url : link;
    }

    /**
     * Remembers an inbound FCM message whose {@code notification} payload Firebase displays itself
     * when the app is in the background. Call before Firebase handles the intent.
     */
    static void rememberDelivered(Context context, Intent intent) {
        if (context == null || intent == null) return;
        final String action = intent.getAction();
        if (!ACTION_RECEIVE.equals(action) && !ACTION_RECEIVE_DIRECT_BOOT.equals(action)) return;
        final Bundle extras = intent.getExtras();
        if (extras == null || extras.getString(KEY_MESSAGE_ID) == null) return;
        final String type = extras.getString(KEY_MESSAGE_TYPE);
        if (type != null && !MESSAGE_TYPE_GCM.equals(type)) return;
        for (String key : KEYS_NO_UI) {
            final String noUi = extras.getString(key);
            if ("1".equals(noUi) || "true".equalsIgnoreCase(noUi)) return;
        }
        report(context, new RemoteMessage(extras), NativeNotificationsHost::onRemoteNotificationDelivered);
    }

    /** Forgets a remembered message that FCM handed to {@code onMessageReceived} instead of displaying. */
    static void forgetDelivered(Context context, RemoteMessage message) {
        if (context == null || message == null) return;
        report(context, message, NativeNotificationsHost::onRemoteNotificationRevoked);
    }

    /** Reports the payload a tap on {@code message}'s Firebase-displayed notification will carry. */
    private static void report(Context context, RemoteMessage message, Report report) {
        final RemoteMessage.Notification n = message.getNotification();
        if (n == null) return;
        // Firebase's tap intent carries the link as its data URI unless a click action replaces it.
        final Uri link = TextUtils.isEmpty(n.getClickAction()) ? n.getLink() : null;
        report.apply(context, message.getMessageId(), id(message),
                url(message, link != null ? link.toString() : null), message.getData());
    }

    /**
     * Reports a tap on a Firebase-displayed notification. Consumes and strips the
     * {@code google.message_id} marker; returns {@code true} when a {@code Clicked} event was
     * dispatched. The deep link falls back to the intent's data URI, which Firebase sets to the
     * notification's link.
     */
    static boolean openLaunch(Context context, Intent intent) {
        if (context == null || intent == null) return false;
        final Bundle extras = intent.getExtras();
        final String messageId = extras != null ? extras.getString(KEY_MESSAGE_ID) : null;
        if (messageId == null) return false;
        intent.removeExtra(KEY_MESSAGE_ID);
        final RemoteMessage message = new RemoteMessage(extras);
        return NativeNotificationsHost.onRemoteNotificationOpened(
                context, messageId, id(message), url(message, intent.getDataString()), message.getData());
    }
}
