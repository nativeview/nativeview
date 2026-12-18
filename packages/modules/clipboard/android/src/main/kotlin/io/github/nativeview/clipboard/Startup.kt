package io.github.nativeview.clipboard

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.ClipboardDirectConstants

/**
 * Registers the default lazy [AndroidClipboardHost] factory on [NvServiceRegistry] via
 * `androidx.startup` so `ClipboardClient()` works in any Android app with zero setup.
 */
class ClipboardInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        NvServiceRegistry.registerDefaultProviderFactory(ClipboardDirectConstants.SERVICE_ID) {
            AndroidClipboardHost(appCtx)
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
