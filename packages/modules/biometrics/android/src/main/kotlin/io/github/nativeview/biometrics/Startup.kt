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
        val providers = NvForegroundProviders<Activity, BiometricsProvider>(id) { it.isFinishing || it.isDestroyed }
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, state: Bundle?) {
                if (a !is androidx.fragment.app.FragmentActivity) return
                providers.add(a, AndroidBiometricsHost(a))
            }
            override fun onActivityResumed(a: Activity) = providers.enter(a)
            override fun onActivityDestroyed(a: Activity) { providers.remove(a) }
            override fun onActivityStarted(a: Activity) = Unit
            override fun onActivityStopped(a: Activity) = Unit
            override fun onActivityPaused(a: Activity) = Unit
            override fun onActivitySaveInstanceState(a: Activity, outState: Bundle) = Unit
        })
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
