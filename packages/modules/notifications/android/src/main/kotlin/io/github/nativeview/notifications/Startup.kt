package io.github.nativeview.notifications

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationsDirectConstants
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import java.nio.charset.StandardCharsets

/**
 * Registers the default lazy [AndroidNotificationsHost] and [NvLocalEventHub] factories on
 * [NvServiceRegistry] via `androidx.startup` so `NotificationsClient()` (methods and event
 * flows) works in any Android app with zero setup.
 */
class NotificationsInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val sharedHost = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { AndroidNotificationsHost(appCtx) }
        val sharedHub = lazy(LazyThreadSafetyMode.SYNCHRONIZED) {
            val hub = NvLocalEventHub()
            NotificationEvents.addListener(
                object : NotificationEvents.Listener {
                    override fun onNotificationEvent(record: NotificationEvents.Record) {
                        if (record.kind == NativeNotificationsHost.EVENT_DISMISSED) {
                            hub.emit(
                                NotificationsDirectConstants.SERVICE_ID,
                                NotificationsDirectConstants.EVENT_DISMISSED,
                                0,
                                record.id.toByteArray(StandardCharsets.UTF_8),
                            )
                        } else {
                            val w = WireCodec.Writer()
                            record.toHybridRecord().encodeWire(w)
                            hub.emit(
                                NotificationsDirectConstants.SERVICE_ID,
                                NotificationsDirectConstants.EVENT_CLICKED,
                                0,
                                w.toByteArray(),
                            )
                        }
                    }

                    override fun onPushTokenChanged(transport: Int, token: String?) {
                        if (token == null) return
                        val w = WireCodec.Writer()
                        PushRegistration(
                            transport = PushTransportKind.fromRaw(transport),
                            token = token,
                        ).encodeWire(w)
                        hub.emit(
                            NotificationsDirectConstants.SERVICE_ID,
                            NotificationsDirectConstants.EVENT_PUSH_TOKEN_CHANGED,
                            1,
                            w.toByteArray(),
                        )
                    }

                    override fun onPushReceived(message: NotificationEvents.PushMessage) {
                        val w = WireCodec.Writer()
                        message.toHybridRecord().encodeWire(w)
                        hub.emit(
                            NotificationsDirectConstants.SERVICE_ID,
                            NotificationsDirectConstants.EVENT_PUSH_RECEIVED,
                            0,
                            w.toByteArray(),
                        )
                    }
                },
            )
            hub
        }
        NvServiceRegistry.registerDefaultProviderFactory(NotificationsDirectConstants.SERVICE_ID) {
            sharedHost.value
        }
        NvServiceRegistry.registerDefaultEventTransportFactory(NotificationsDirectConstants.SERVICE_ID) {
            sharedHost.value
            sharedHub.value
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
