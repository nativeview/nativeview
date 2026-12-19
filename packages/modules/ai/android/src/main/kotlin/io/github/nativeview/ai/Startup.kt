package io.github.nativeview.ai

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.AiDirectConstants

/**
 * Registers the lazy default [AndroidAiHost] factory on [NvServiceRegistry] via `androidx.startup`
 * so `AiClient()` works in any Android app with zero setup.
 */
class AiInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        NvServiceRegistry.registerDefaultProviderFactory(AiDirectConstants.SERVICE_ID) {
            AndroidAiHost(appCtx)
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
