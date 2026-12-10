package io.github.nativeview.splash

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HybridSplashHost
import io.github.nativeview.hybrid.SplashExit
import io.github.nativeview.hybrid.SplashMetrics
import io.github.nativeview.hybrid.SplashState

/** Android Direct-FFI `splash` leaf implementing the generated [HybridSplashHost] (`nv codegen abi`). */
class AndroidSplashHost : HybridSplashHost {
    override fun preventAutoHide(surfaceToken: Long) {}

    override fun hide(surfaceToken: Long, exit: SplashExit) {
        if (!SplashValidator.isValidExit(exit.kind.rawValue, exit.durationMs, exit.scaleX1000)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "invalid splash exit parameters",
            )
        }
    }

    override fun state(surfaceToken: Long): SplashState = SplashState.Hidden

    override fun metrics(surfaceToken: Long): SplashMetrics = SplashMetrics()
}
