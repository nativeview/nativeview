package io.github.nativeview.splash.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.SplashClient
import io.github.nativeview.hybrid.SplashDirectConstants
import io.github.nativeview.hybrid.SplashExit
import io.github.nativeview.hybrid.SplashExitKind
import io.github.nativeview.hybrid.SplashMetrics
import io.github.nativeview.hybrid.SplashProvider
import io.github.nativeview.hybrid.SplashState

private class DemoSplashProvider : SplashProvider {
    var prevented = false
    var lastExit: SplashExit? = null
        private set

    override fun preventAutoHide(surfaceToken: Long) {
        prevented = true
    }

    override fun hide(surfaceToken: Long, exit: SplashExit) {
        lastExit = exit
    }

    override fun state(surfaceToken: Long) = if (lastExit == null) SplashState.Visible else SplashState.Hidden

    override fun metrics(surfaceToken: Long): SplashMetrics = SplashMetrics(
        visible = state(surfaceToken) == SplashState.Visible,
        hasIconRect = false,
        viewportWidth = 800f,
        viewportHeight = 600f,
    )
}

fun main() {
    val provider = DemoSplashProvider()
    NvServiceRegistry.registerProvider(SplashDirectConstants.SERVICE_ID, provider)
    try {
        // #region quickstart
        val splash = SplashClient()
        splash.preventAutoHide()
        if (splash.metrics().visible) {
            splash.hide(SplashExit(kind = SplashExitKind.Fade, durationMs = 240, scaleX1000 = 1000))
        }
        val state = splash.state()
        // #endregion quickstart

        check(provider.lastExit == SplashExit(SplashExitKind.Fade, 240, 1000)) { "unexpected exit ${provider.lastExit}" }
        check(provider.prevented) { "expected preventAutoHide" }
        check(state == SplashState.Hidden) { "expected Hidden, got $state" }
        println("Kotlin SplashClient example passed: $state")
    } finally {
        NvServiceRegistry.clear()
    }
}
