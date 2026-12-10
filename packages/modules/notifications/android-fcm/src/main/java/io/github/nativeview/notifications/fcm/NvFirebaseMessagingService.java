package io.github.nativeview.notifications.fcm;

import android.content.Context;
import android.net.Uri;

import com.google.firebase.messaging.FirebaseMessagingService;
import com.google.firebase.messaging.RemoteMessage;

import io.github.nativeview.notifications.NativeNotificationsHost;
import io.github.nativeview.notifications.NotificationValidator;

import java.util.Map;

/**
 * Forwards FCM callbacks into {@link NativeNotificationsHost}: {@link #onNewToken} reports token
 * rotations ({@code pushTokenChanged}) and {@link #onMessageReceived} reports messages
 * ({@code pushReceived}).
 *
 * A message with a {@code notification} payload is visible: while the app is in the foreground it
 * is shown through the host (honouring the foreground presentation policy); in the background FCM
 * shows it itself. A data-only message is silent. The deep link comes from a valid {@code url} data
 * entry, falling back to the notification's link.
 */
public class NvFirebaseMessagingService extends FirebaseMessagingService {
    @Override
    public void onNewToken(String token) {
        NativeNotificationsHost.onPushTokenRefreshed(this, FcmPushTokenProvider.TRANSPORT_FCM, token);
    }

    @Override
    public void onMessageReceived(RemoteMessage message) {
        forward(this, message, System.currentTimeMillis());
    }

    static void forward(Context context, RemoteMessage message, long receivedUnixMs) {
        final RemoteMessage.Notification n = message.getNotification();
        final Map<String, String> data = message.getData();
        String url = data.get("url");
        if (!NotificationValidator.isValidUrl(url) && n != null) {
            final Uri link = n.getLink();
            url = link != null ? link.toString() : null;
        }
        NativeNotificationsHost.onRemotePushReceived(
                context,
                message.getMessageId(),
                n != null ? n.getTitle() : null,
                n != null ? n.getBody() : null,
                url,
                n == null,
                data,
                receivedUnixMs);
    }
}
