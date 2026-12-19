package io.github.nativeview.linking

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.LinkingDirectConstants

/**
 * Registers the default lazy [AndroidLinkingHost] and [NvLocalEventHub] factories on
 * [NvServiceRegistry] via `androidx.startup` so `LinkingClient()` (methods and `urlReceived`
 * flow) works in any Android app with zero setup.
 */
class LinkingInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val sharedHub = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { NvLocalEventHub() }
        val sharedHost = lazy(LazyThreadSafetyMode.SYNCHRONIZED) {
            AndroidLinkingHost(appCtx) {
                if (sharedHub.isInitialized()) {
                    sharedHub.value.emit(
                        LinkingDirectConstants.SERVICE_ID,
                        LinkingDirectConstants.EVENT_URL_RECEIVED,
                        0,
                        ByteArray(0),
                    )
                }
            }
        }
        NvServiceRegistry.registerDefaultProviderFactory(LinkingDirectConstants.SERVICE_ID) {
            sharedHost.value
        }
        NvServiceRegistry.registerDefaultEventTransportFactory(LinkingDirectConstants.SERVICE_ID) {
            sharedHost.value
            sharedHub.value
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
