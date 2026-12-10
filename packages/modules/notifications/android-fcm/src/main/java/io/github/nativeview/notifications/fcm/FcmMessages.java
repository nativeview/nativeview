package io.github.nativeview.notifications.fcm;

import android.content.Context;
import android.content.Intent;
import android.os.Bundle;

import com.google.firebase.messaging.RemoteMessage;

import io.github.nativeview.notifications.NativeNotificationsHost;
import io.github.nativeview.notifications.NotificationValidator;

/**
 * Maps FCM messages onto NativeView notification fields, for messages delivered while the app is in
 * the foreground ({@link NvFirebaseMessagingService#onMessageReceived}) and for taps on
 * notifications Firebase displayed itself while the app was in the background.
 *
 * A background tap launches the app with the message's payload as intent extras
 * ({@code google.message_id}, the sender's data keys, and transport keys such as
 * {@code google.sent_time} and {@code from}) instead of a signed NativeView launch intent. Any app
 * can send such an intent to the exported launch Activity, so a tap is only reported for a message
 * id this process received from FCM ({@link #rememberDelivered}) and only once.
 */
final class FcmMessages {
    private FcmMessages() {}

    /** Data key that sets the notification id (defaults to the FCM message id). */
    static final String KEY_ID = "nv_id";
    /** Data key carrying the deep link (defaults to the notification's link). */
    static final String KEY_URL = "url";
    static final String KEY_MESSAGE_ID = "google.message_id";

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
     * Remembers the message id of an inbound FCM intent that carries a {@code notification}
     * payload, which Firebase displays itself when the app is in the background.
     */
    static void rememberDelivered(Context context, Intent intent) {
        final Bundle extras = intent.getExtras();
        if (extras == null) return;
        final RemoteMessage message = new RemoteMessage(extras);
        if (message.getNotification() != null) {
            NativeNotificationsHost.onRemoteNotificationDelivered(context, message.getMessageId());
        }
    }

    /**
     * Reports a tap on a Firebase-displayed notification. Consumes and strips the
     * {@code google.message_id} marker; returns {@code true} when a {@code Clicked} event was
     * dispatched. The deep link falls back to the intent's data URI, which Firebase sets to the
     * notification's link.
     */
    static boolean openLaunch(Context context, Intent intent) {
        final Bundle extras = intent.getExtras();
        final String messageId = extras != null ? extras.getString(KEY_MESSAGE_ID) : null;
        if (messageId == null) return false;
        intent.removeExtra(KEY_MESSAGE_ID);
        final RemoteMessage message = new RemoteMessage(extras);
        return NativeNotificationsHost.onRemoteNotificationOpened(
                context, messageId, id(message), url(message, intent.getDataString()), message.getData());
    }
}
