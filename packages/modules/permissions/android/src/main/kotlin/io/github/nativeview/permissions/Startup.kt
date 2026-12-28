package io.github.nativeview.permissions

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.*
import io.github.nativeview.hybrid.*
import android.app.Activity
import android.app.Application
import android.os.Bundle

class PermissionsInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = PermissionsDirectConstants.SERVICE_ID
        val app = context.applicationContext as? Application ?: return
        val providers = java.util.WeakHashMap<Activity, PermissionsProvider>()
        var foreground: Activity? = null
        val hub = NvLocalEventHub()
        NvServiceRegistry.registerDefaultEventTransportFactory(id) { hub }
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, state: Bundle?) {
                if (a !is androidx.activity.ComponentActivity) return
                providers[a] = AndroidPermissionsHost(a) { key, state ->
                    val writer = WireCodec.Writer()
                    PermissionsChangedEvent(key, state).encodeWire(writer)
                    hub.emit(id, PermissionsDirectConstants.EVENT_CHANGED, 0, writer.toByteArray())
                }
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
