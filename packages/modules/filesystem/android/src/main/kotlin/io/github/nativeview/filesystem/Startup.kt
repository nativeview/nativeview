package io.github.nativeview.filesystem

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.FilesystemDirectConstants

/**
 * Registers the default lazy [AndroidFilesystemHost] factory on [NvServiceRegistry] via
 * `androidx.startup` so `FilesystemClient()` works in any Android app with zero setup.
 */
class FilesystemInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val sharedHost = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { AndroidFilesystemHost(appCtx) }
        NvServiceRegistry.registerDefaultProviderFactory(FilesystemDirectConstants.SERVICE_ID) {
            sharedHost.value
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
