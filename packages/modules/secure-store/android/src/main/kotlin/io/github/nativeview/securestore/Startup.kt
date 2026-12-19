package io.github.nativeview.securestore

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.SecureStoreDirectConstants

/**
 * Registers the default lazy [AndroidSecureStoreHost] factory on [NvServiceRegistry] via
 * `androidx.startup` so `SecureStoreClient()` works in any Android app with zero setup.
 */
class SecureStoreInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val sharedHost = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { AndroidSecureStoreHost(appCtx) }
        NvServiceRegistry.registerDefaultProviderFactory(SecureStoreDirectConstants.SERVICE_ID) {
            sharedHost.value
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
