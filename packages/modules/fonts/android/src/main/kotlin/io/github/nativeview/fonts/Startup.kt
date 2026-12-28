package io.github.nativeview.fonts

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.FontsDirectConstants

class FontsInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = FontsDirectConstants.SERVICE_ID
        val host = lazy { AndroidFontsHost(context.applicationContext) }
        NvServiceRegistry.registerDefaultProviderFactory(id) { host.value }
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
