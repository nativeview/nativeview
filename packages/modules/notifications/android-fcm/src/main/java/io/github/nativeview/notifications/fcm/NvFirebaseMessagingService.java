package io.github.nativeview.notifications.fcm;

import android.content.Context;
import android.content.Intent;
import android.net.Uri;

import com.google.firebase.messaging.FirebaseMessagingService;
import com.google.firebase.messaging.RemoteMessage;

import io.github.nativeview.notifications.NativeNotificationsHost;

/**
 * Forwards FCM callbacks into {@link NativeNotificationsHost}: {@link #onNewToken} reports token
 * rotations ({@code pushTokenChanged}) and {@link #onMessageReceived} reports messages
 * ({@code pushReceived}).
 *
 * A message with a {@code notification} payload is visible: while the app is in the foreground it
 * is shown through the host (honouring the foreground presentation policy); in the background FCM
 * shows it itself: {@link #handleIntent} remembers its payload before Firebase decides, and
 * {@link #onMessageReceived} (foreground delivery) forgets it again, so only the tap on a
 * Firebase-displayed notification is reported by {@link FcmPushTokenProvider#handleLaunchIntent}.
 * A data-only message is silent. The
 * notification id comes from a valid {@code nv_id} data entry, falling back to the message id; the
 * deep link from a valid {@code url} data entry, falling back to the notification's link.
 */
public class NvFirebaseMessagingService extends FirebaseMessagingService {
    @Override
    public void handleIntent(Intent intent) {
        FcmMessages.rememberDelivered(this, intent);
        super.handleIntent(intent);
    }

    @Override
    public void onNewToken(String token) {
        NativeNotificationsHost.onPushTokenRefreshed(this, FcmPushTokenProvider.TRANSPORT_FCM, token);
    }

    @Override
    public void onMessageReceived(RemoteMessage message) {
        FcmMessages.forgetDelivered(this, message);
        forward(this, message, System.currentTimeMillis());
    }

    static void forward(Context context, RemoteMessage message, long receivedUnixMs) {
        final RemoteMessage.Notification n = message.getNotification();
        final Uri link = n != null ? n.getLink() : null;
        NativeNotificationsHost.onRemotePushReceived(
                context,
                FcmMessages.id(message),
                n != null ? n.getTitle() : null,
                n != null ? n.getBody() : null,
                FcmMessages.url(message, link != null ? link.toString() : null),
                n == null,
                message.getData(),
                receivedUnixMs);
    }
}
