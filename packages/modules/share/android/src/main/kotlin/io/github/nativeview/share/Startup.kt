package io.github.nativeview.share

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.ShareDirectConstants

/**
 * Registers the default lazy [AndroidShareHost] factory on [NvServiceRegistry] via
 * `androidx.startup` so `ShareClient()` works in any Android app with zero setup.
 */
class ShareInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val sharedHost = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { AndroidShareHost(appCtx) }
        NvServiceRegistry.registerDefaultProviderFactory(ShareDirectConstants.SERVICE_ID) {
            sharedHost.value
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
