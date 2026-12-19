package io.github.nativeview.appscene

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AppSceneDirectConstants

/**
 * Registers lazy default [AndroidAppSceneHost] + [NvLocalEventHub] factories on
 * [NvServiceRegistry] via `androidx.startup` so `AppSceneClient()` works with zero setup.
 */
class AppSceneInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val hub = NvLocalEventHub()
        NvServiceRegistry.registerDefaultProviderFactory(AppSceneDirectConstants.SERVICE_ID) {
            AndroidAppSceneHost(
                context = appCtx,
                lifecycleEmitter = { _, surfaceId, kind ->
                    val w = WireCodec.Writer()
                    w.putU32(surfaceId); w.putU8(kind.rawValue)
                    hub.emit(
                        AppSceneDirectConstants.SERVICE_ID,
                        AppSceneDirectConstants.EVENT_SURFACE_LIFECYCLE,
                        0,
                        w.toByteArray(),
                    )
                    WireCodec.ModStatus.OK.code
                },
                stateEmitter = { _, surfaceId, state ->
                    val w = WireCodec.Writer()
                    w.putU32(surfaceId); w.putU8(state.rawValue)
                    hub.emit(
                        AppSceneDirectConstants.SERVICE_ID,
                        AppSceneDirectConstants.EVENT_SURFACE_STATE_CHANGED,
                        0,
                        w.toByteArray(),
                    )
                    WireCodec.ModStatus.OK.code
                },
            )
        }
        NvServiceRegistry.registerDefaultEventTransportFactory(AppSceneDirectConstants.SERVICE_ID) {
            hub
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
