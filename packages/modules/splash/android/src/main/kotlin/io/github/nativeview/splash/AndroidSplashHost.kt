package io.github.nativeview.splash

import android.app.Activity
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.SplashProvider
import io.github.nativeview.hybrid.SplashExit
import io.github.nativeview.hybrid.SplashHostBridge
import io.github.nativeview.hybrid.SplashMetrics
import io.github.nativeview.hybrid.SplashState

/**
 * Android Direct-FFI `splash` leaf implementing the generated [SplashProvider] over
 * [NativeSplashHost] (Android 12+ `SplashScreen` + API 24–30 fallback, zero AndroidX).
 */
class AndroidSplashHost(
    val nativeHost: NativeSplashHost,
) : SplashProvider {

    constructor(activity: Activity) : this(NativeSplashHost(activity))

    override fun preventAutoHide(surfaceToken: Long) {
        nativeHost.preventAutoHide()
    }

    override fun hide(surfaceToken: Long, exit: SplashExit) {
        if (!SplashValidator.isValidExit(exit.kind.rawValue, exit.durationMs, exit.scaleX1000)) {
            throw DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "invalid splash exit parameters",
            )
        }
        if (!nativeHost.hide(exit.kind.rawValue, exit.durationMs, exit.scaleX1000)) {
            throw DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "invalid splash exit parameters",
            )
        }
    }

    override fun state(surfaceToken: Long): SplashState = SplashState.fromRaw(nativeHost.state())

    override fun metrics(surfaceToken: Long): SplashMetrics {
        val m = nativeHost.metrics()
        if (!SplashValidator.isValidMetrics(
                m.iconX,
                m.iconY,
                m.iconWidth,
                m.iconHeight,
                m.viewportWidth,
                m.viewportHeight,
            )
        ) {
            throw DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "invalid splash metrics",
            )
        }
        return SplashMetrics(
            visible = m.visible,
            hasIconRect = m.hasIconRect,
            iconX = m.iconX,
            iconY = m.iconY,
            iconWidth = m.iconWidth,
            iconHeight = m.iconHeight,
            viewportWidth = m.viewportWidth,
            viewportHeight = m.viewportHeight,
        )
    }

    companion object {
        /**
         * Creates an [AndroidSplashHost] bound to [nativeHost] and registers it into the native
         * Direct-FFI host ops table via [SplashHostBridge].
         */
        @JvmStatic
        fun registerForActivity(nativeHost: NativeSplashHost): AutoCloseable {
            val host = AndroidSplashHost(nativeHost)
            val reg = SplashHostBridge.register(
                NativeRuntime.registerHostOpsPtr(),
                host,
                NativeRuntime.unregisterHostOpsPtr(),
                NativeRuntime.registerWireBridgePtr(),
            )
            return AutoCloseable {
                reg.close()
            }
        }
    }
}
