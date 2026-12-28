package io.github.nativeview.print

import android.app.Activity
import android.app.Application
import android.content.Context
import android.os.Bundle
import androidx.startup.Initializer
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.PrintDirectConstants
import io.github.nativeview.hybrid.PrintProvider

class PrintInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = PrintDirectConstants.SERVICE_ID
        val app = context.applicationContext as? Application ?: return
        val providers = java.util.WeakHashMap<Activity, PrintProvider>()
        var foreground: Activity? = null
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, state: Bundle?) {
                providers[a] = AndroidPrintHost(a)
                onActivityResumed(a)
            }
            override fun onActivityResumed(a: Activity) {
                val host = providers[a] ?: return
                foreground = a
                NvServiceRegistry.registerProvider(id, host)
            }
            override fun onActivityDestroyed(a: Activity) {
                providers.remove(a)?.cancelActive(0L)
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
