package io.github.nativeview.biometrics

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.*
import io.github.nativeview.hybrid.*
import android.app.Activity
import android.app.Application
import android.os.Bundle

class BiometricsInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = BiometricsDirectConstants.SERVICE_ID
        val app = context.applicationContext as? Application ?: return
        val providers = java.util.WeakHashMap<Activity, BiometricsProvider>()
        var foreground: Activity? = null
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, state: Bundle?) {
                if (a !is androidx.fragment.app.FragmentActivity) return
                providers[a] = AndroidBiometricsHost(a)
                onActivityResumed(a)
            }
            override fun onActivityResumed(a: Activity) {
                val host = providers[a] ?: return
                foreground = a
                NvServiceRegistry.registerProvider(id, host)
            }
            override fun onActivityDestroyed(a: Activity) {
                providers.remove(a)
                if (foreground === a) {
                    foreground = null
                    NvServiceRegistry.unregisterProvider(id)
                }
            }
            override fun onActivityStarted(a: Activity) = Unit
            override fun onActivityStopped(a: Activity) = Unit
            override fun onActivityPaused(a: Activity) = Unit
            override fun onActivitySaveInstanceState(a: Activity, outState: Bundle) = Unit
        })
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
