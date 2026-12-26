package io.github.nativeview.updater

import android.content.Context
import android.system.Os
import androidx.startup.Initializer
import io.github.nativeview.host.NvDefaultTransportFactory
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.UpdaterDirectConstants

/**
 * Registers the lazy `nativeview_updater` module loader via `androidx.startup`, exports the
 * installer package into `NV_ANDROID_INSTALLER_PACKAGE`, and loads `assets/nv_updater_config.json`
 * into Rust before engine creation.
 */
class UpdaterInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        NvServiceRegistry.registerDefaultModuleLoader(UpdaterDirectConstants.SERVICE_ID) {
            runCatching { Os.setenv("NV_ANDROID_INSTALLER_PACKAGE", PlayUpdaterHost.detectInstallerPackage(appCtx) ?: "", true) }
            NvDefaultTransportFactory.ensureRustModuleLoaded("nativeview_updater", "NV_UPDATER_LIB")
            runCatching { appCtx.assets.open("nv_updater_config.json").use { it.readBytes() } }
                .getOrNull()?.let { UpdaterNativeBridge.setEmbeddedConfigJson(it) }
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
