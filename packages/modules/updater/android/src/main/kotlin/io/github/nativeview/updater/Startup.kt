package io.github.nativeview.updater

import android.content.Context
import android.system.Os
import androidx.startup.Initializer
import io.github.nativeview.host.NvDefaultTransportFactory
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.UpdaterDirectConstants

/**
 * Registers the lazy `nativeview_updater` module loader via `androidx.startup` and exports the
 * detected Play/sideload installer package into `NV_ANDROID_INSTALLER_PACKAGE` for Rust origin
 * detection.
 */
class UpdaterInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        NvServiceRegistry.registerDefaultModuleLoader(UpdaterDirectConstants.SERVICE_ID) {
            try {
                val installer = PlayUpdaterHost.detectInstallerPackage(appCtx) ?: ""
                Os.setenv("NV_ANDROID_INSTALLER_PACKAGE", installer, true)
            } catch (_: Throwable) {
                // Non-Android / Robolectric fallback.
            }
            NvDefaultTransportFactory.ensureRustModuleLoaded("nativeview_updater", "NV_UPDATER_LIB")
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
