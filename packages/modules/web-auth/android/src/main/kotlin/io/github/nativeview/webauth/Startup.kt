package io.github.nativeview.webauth

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.WebAuthDirectConstants

/**
 * Registers the default lazy [AndroidWebAuthHost] factory on [NvServiceRegistry] via
 * `androidx.startup` so `WebAuthClient()` works in any Android app with zero setup.
 */
class WebAuthInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val sharedHost = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { AndroidWebAuthHost(appCtx) }
        NvServiceRegistry.registerDefaultProviderFactory(WebAuthDirectConstants.SERVICE_ID) {
            sharedHost.value
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
