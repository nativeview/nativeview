package io.github.nativeview.print

import android.app.Activity
import android.app.Application
import android.content.Context
import android.os.Bundle
import androidx.startup.Initializer
import io.github.nativeview.host.NvForegroundProviders
import io.github.nativeview.hybrid.PrintDirectConstants
import io.github.nativeview.hybrid.PrintProvider

class PrintInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = PrintDirectConstants.SERVICE_ID
        val app = context.applicationContext as? Application ?: return
        val providers = NvForegroundProviders<Activity, PrintProvider>(id) { it.isFinishing || it.isDestroyed }
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, state: Bundle?) {
                providers.add(a, AndroidPrintHost(a))
            }
            override fun onActivityResumed(a: Activity) = providers.enter(a)
            override fun onActivityDestroyed(a: Activity) { providers.remove(a)?.cancelActive(0L) }
            override fun onActivityStarted(a: Activity) = Unit
            override fun onActivityStopped(a: Activity) = Unit
            override fun onActivityPaused(a: Activity) = Unit
            override fun onActivitySaveInstanceState(a: Activity, outState: Bundle) = Unit
        })
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
