package io.github.nativeview.splash.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.SplashClient
import io.github.nativeview.hybrid.SplashDirectConstants
import io.github.nativeview.hybrid.SplashExit
import io.github.nativeview.hybrid.SplashExitKind
import io.github.nativeview.hybrid.SplashMetrics
import io.github.nativeview.hybrid.SplashProvider
import io.github.nativeview.hybrid.SplashState
import io.github.nativeview.splash.generated.NvSplashPolicy

private class DemoSplashProvider : SplashProvider {
    var prevented = false
    var currentState = SplashState.Visible

    override fun preventAutoHide(surfaceToken: Long) {
        prevented = true
    }

    override fun hide(surfaceToken: Long, exit: SplashExit) {
        currentState = SplashState.Hidden
    }

    override fun state(surfaceToken: Long): SplashState = currentState

    override fun metrics(surfaceToken: Long): SplashMetrics = SplashMetrics(
        visible = currentState != SplashState.Hidden,
        hasIconRect = false,
        viewportWidth = 800f,
        viewportHeight = 600f,
    )
}

private fun runQuickstart(): SplashState {
    // #region quickstart
    val splash = SplashClient()
    splash.preventAutoHide()
    if (splash.metrics().visible) {
        splash.hide(SplashExit(kind = SplashExitKind.Fade, durationMs = NvSplashPolicy.DEFAULT_EXIT_DURATION_MS, scaleX1000 = 1000))
    }
    val state = splash.state()
    // #endregion quickstart
    return state
}

fun main() {
    val provider = DemoSplashProvider()
    NvServiceRegistry.registerProvider(SplashDirectConstants.SERVICE_ID, provider)
    try {
        val state = runQuickstart()
        check(provider.prevented) { "expected preventAutoHide" }
        check(state == SplashState.Hidden) { "expected Hidden, got $state" }
        println("Kotlin SplashClient example passed: $state")
    } finally {
        NvServiceRegistry.clear()
    }
}
