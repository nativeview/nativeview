package io.github.nativeview.splash

import android.app.Activity
import android.app.Application
import android.content.Context
import android.os.Bundle
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.SplashDirectConstants
import io.github.nativeview.hybrid.SplashExit
import io.github.nativeview.hybrid.SplashMetrics
import io.github.nativeview.hybrid.SplashProvider
import io.github.nativeview.hybrid.SplashState

/**
 * Registers a lazy [SplashProvider] backed by [AndroidSplashHost] via `androidx.startup`,
 * automatically binding to the app's launcher [Activity] on creation so `SplashClient()` works
 * with zero setup.
 */
class SplashInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val app = context.applicationContext as? Application
        val delegate = ActivityBoundSplashProvider()
        app?.registerActivityLifecycleCallbacks(
            object : Application.ActivityLifecycleCallbacks {
                override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {
                    delegate.attachIfNeeded(activity)
                }

                override fun onActivityStarted(activity: Activity) = Unit
                override fun onActivityResumed(activity: Activity) = Unit
                override fun onActivityPaused(activity: Activity) = Unit
                override fun onActivityStopped(activity: Activity) = Unit
                override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
                override fun onActivityDestroyed(activity: Activity) = Unit
            },
        )
        NvServiceRegistry.registerDefaultProviderFactory(SplashDirectConstants.SERVICE_ID) {
            delegate
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}

private class ActivityBoundSplashProvider : SplashProvider {
    private val lock = Any()
    private var host: AndroidSplashHost? = null
    private var pendingPreventAutoHide = false

    fun attachIfNeeded(activity: Activity) {
        synchronized(lock) {
            if (host != null) return
            val created = AndroidSplashHost(activity)
            if (pendingPreventAutoHide) {
                created.preventAutoHide(0L)
            }
            host = created
        }
    }

    override fun preventAutoHide(surfaceToken: Long) {
        val cur = synchronized(lock) {
            pendingPreventAutoHide = true
            host
        }
        cur?.preventAutoHide(surfaceToken)
    }

    override fun hide(surfaceToken: Long, exit: SplashExit) {
        val cur = synchronized(lock) {
            pendingPreventAutoHide = false
            host
        }
        cur?.hide(surfaceToken, exit)
    }

    override fun state(surfaceToken: Long): SplashState =
        synchronized(lock) { host }?.state(surfaceToken) ?: SplashState.Hidden

    override fun metrics(surfaceToken: Long): SplashMetrics =
        synchronized(lock) { host }?.metrics(surfaceToken) ?: SplashMetrics(
            visible = false,
            hasIconRect = false,
            iconX = 0f,
            iconY = 0f,
            iconWidth = 0f,
            iconHeight = 0f,
            viewportWidth = 0f,
            viewportHeight = 0f,
        )
}
