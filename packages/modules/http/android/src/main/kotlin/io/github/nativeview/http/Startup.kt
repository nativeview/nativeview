package io.github.nativeview.http

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvDefaultTransportFactory
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.HttpDirectConstants

/**
 * Registers a lazy module loader via `androidx.startup` so `HttpClient()` loads
 * `libnativeview_http.so` and attaches the shared runtime transport on first client construction.
 */
class HttpInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        NvServiceRegistry.registerDefaultModuleLoader(HttpDirectConstants.SERVICE_ID) {
            NvDefaultTransportFactory.ensureRustModuleLoaded("nativeview_http", "NV_HTTP_LIB")
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
