package io.github.nativeview.storage

import android.content.Context
import android.system.Os
import androidx.startup.Initializer
import io.github.nativeview.host.NvDefaultTransportFactory
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.StorageDirectConstants
import java.io.File

/**
 * Registers a lazy module loader via `androidx.startup` so `StorageClient()` sets a default
 * app-private `NV_STORAGE_DATA_DIR`, loads `libnativeview_storage.so`, and attaches the shared
 * runtime transport on first client construction.
 */
class StorageInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        NvServiceRegistry.registerDefaultModuleLoader(StorageDirectConstants.SERVICE_ID) {
            try {
                val dir = File(appCtx.filesDir, "nv-storage")
                dir.mkdirs()
                Os.setenv("NV_STORAGE_DATA_DIR", dir.absolutePath, false)
            } catch (_: Throwable) {
                // Non-Android / Robolectric fallback.
            }
            NvDefaultTransportFactory.ensureRustModuleLoaded("nativeview_storage", "NV_STORAGE_LIB")
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
