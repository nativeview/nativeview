package io.github.nativeview.network

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.*
import io.github.nativeview.hybrid.*
import io.github.nativeview.host.generated.NvAbi

class NetworkInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = NetworkDirectConstants.SERVICE_ID
        val hub = NvLocalEventHub()
        val host = lazy {
            AndroidNetworkHost(context.applicationContext) { snapshot ->
                val writer = WireCodec.Writer()
                NetworkChangedEvent(snapshot).encodeWire(writer)
                hub.emit(id, NetworkDirectConstants.EVENT_CHANGED, NvAbi.DIRECT_EVENT_FLAG_RETAINED, writer.toByteArray())
            }
        }
        NvServiceRegistry.registerDefaultProviderFactory(id) { host.value }
        NvServiceRegistry.registerDefaultEventTransportFactory(id) { host.value; hub }
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
