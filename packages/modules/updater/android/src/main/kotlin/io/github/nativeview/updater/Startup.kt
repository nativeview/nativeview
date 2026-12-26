package io.github.nativeview.updater

import android.content.Context
import android.system.Os
import android.util.Log
import androidx.startup.Initializer
import io.github.nativeview.host.NvDefaultTransportFactory
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.UpdaterDirectConstants
import java.io.FileNotFoundException

/** Registers lazy `nativeview_updater` loading, default `filesDir`, installer package, and embedded config. */
class UpdaterInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        NvServiceRegistry.registerDefaultModuleLoader(UpdaterDirectConstants.SERVICE_ID) {
            runCatching { Os.setenv("NV_ANDROID_INSTALLER_PACKAGE", PlayUpdaterHost.detectInstallerPackage(appCtx) ?: "", true) }
            NvDefaultTransportFactory.ensureRustModuleLoaded("nativeview_updater", "NV_UPDATER_LIB")
            if (!UpdaterNativeBridge.setDefaultDataDir(appCtx.filesDir.absolutePath)) runCatching { Log.e(TAG, "Failed to set updater default data dir") }
            try {
                val cfg = appCtx.assets.open("nv_updater_config.json").use { it.readBytes() }
                if (!UpdaterNativeBridge.setEmbeddedConfigJson(cfg)) runCatching { Log.e(TAG, "Failed to apply embedded nv_updater_config.json") }
            } catch (_: FileNotFoundException) {
            } catch (err: Throwable) { runCatching { Log.e(TAG, "Failed reading assets/nv_updater_config.json", err) } }
        }
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
    private companion object { const val TAG = "NvUpdaterStartup" }
}
