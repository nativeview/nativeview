package io.github.nativeview.app_lifecycle

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.*
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.hybrid.*

class AppLifecycleInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = AppLifecycleDirectConstants.SERVICE_ID
        val hub = NvLocalEventHub()
        val host = lazy {
            AndroidAppLifecycleHost(
                context = context.applicationContext,
                onStateChanged = { s ->
                    val w = WireCodec.Writer(); AppLifecycleStateChangedEvent(s).encodeWire(w)
                    hub.emit(id, AppLifecycleDirectConstants.EVENT_STATE_CHANGED, NvAbi.DIRECT_EVENT_FLAG_RETAINED, w.toByteArray())
                },
                onPageTransition = { t ->
                    val w = WireCodec.Writer(); AppLifecyclePageTransitionEvent(t).encodeWire(w)
                    hub.emit(id, AppLifecycleDirectConstants.EVENT_PAGE_TRANSITION, 0, w.toByteArray())
                },
                onBackgroundTask = { e ->
                    val w = WireCodec.Writer(); AppLifecycleBackgroundTaskEvent(e).encodeWire(w)
                    hub.emit(id, AppLifecycleDirectConstants.EVENT_BACKGROUND_TASK, 0, w.toByteArray())
                },
            )
        }
        NvServiceRegistry.registerDefaultProviderFactory(id) { host.value }
        NvServiceRegistry.registerDefaultEventTransportFactory(id) { host.value; hub }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
