package io.github.nativeview.haptics

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.HapticsDirectConstants

/**
 * Registers the default lazy [AndroidHapticsHost] factory on [NvServiceRegistry] via
 * `androidx.startup` so `HapticsClient()` works in any Android app with zero setup.
 */
class HapticsInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val sharedHost = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { AndroidHapticsHost(appCtx) }
        NvServiceRegistry.registerDefaultProviderFactory(HapticsDirectConstants.SERVICE_ID) {
            sharedHost.value
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
