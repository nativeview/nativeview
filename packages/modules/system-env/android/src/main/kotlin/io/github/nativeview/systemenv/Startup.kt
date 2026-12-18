package io.github.nativeview.systemenv

import android.content.ComponentCallbacks
import android.content.Context
import android.content.res.Configuration
import androidx.startup.Initializer
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.SystemEnvDirectConstants

/**
 * Registers the default lazy [AndroidSystemEnvHost] and [NvLocalEventHub] factories on
 * [NvServiceRegistry] via `androidx.startup` so `SystemEnvClient()` (both methods and
 * `themeChanged` / `localeChanged` flows) works in any Android app with zero setup.
 */
class SystemEnvInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val sharedHost = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { AndroidSystemEnvHost(appCtx) }
        val sharedHub = lazy(LazyThreadSafetyMode.SYNCHRONIZED) {
            val host = sharedHost.value
            val hub = NvLocalEventHub()
            host.attachLocalEventHub(hub)
            appCtx.registerComponentCallbacks(
                object : ComponentCallbacks {
                    override fun onConfigurationChanged(newConfig: Configuration) {
                        host.onConfigurationChanged(newConfig)
                    }

                    @Deprecated("ComponentCallbacks legacy callback")
                    override fun onLowMemory() = Unit
                },
            )
            host.emitCurrentSnapshots()
            hub
        }
        NvServiceRegistry.registerDefaultProviderFactory(SystemEnvDirectConstants.SERVICE_ID) {
            sharedHost.value
        }
        NvServiceRegistry.registerDefaultEventTransportFactory(SystemEnvDirectConstants.SERVICE_ID) {
            sharedHub.value
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
