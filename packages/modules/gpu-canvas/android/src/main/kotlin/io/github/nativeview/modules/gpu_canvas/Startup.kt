package io.github.nativeview.modules.gpu_canvas

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.GpuSurfaceDirectConstants

/**
 * Registers the lazy default [AndroidGpuSurfaceHost] factory on [NvServiceRegistry] via
 * `androidx.startup` so `GpuSurfaceClient()` works in any Android app with zero setup.
 */
class GpuCanvasInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        NvServiceRegistry.registerDefaultProviderFactory(GpuSurfaceDirectConstants.SERVICE_ID) {
            AndroidGpuSurfaceHost()
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
