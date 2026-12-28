package io.github.nativeview.drag_out

import android.app.Activity
import android.app.Application
import android.content.Context
import android.os.Bundle
import androidx.startup.Initializer
import io.github.nativeview.host.*
import io.github.nativeview.hybrid.*
import java.lang.ref.WeakReference

class DragOutInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = DragOutDirectConstants.SERVICE_ID
        val app = context.applicationContext as? Application ?: return
        var fg = WeakReference<Activity>(null)
        val hub = NvLocalEventHub()
        val host = AndroidDragOutHost({ fg.get()?.window?.decorView }) { ev ->
            val w = WireCodec.Writer(); DragOutSessionChangedEvent(ev).encodeWire(w)
            hub.emit(id, DragOutDirectConstants.EVENT_SESSION_CHANGED, 0, w.toByteArray())
        }
        NvServiceRegistry.registerDefaultEventTransportFactory(id) { hub }
        NvServiceRegistry.registerDefaultProviderFactory(id) { host }
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityResumed(a: Activity) { fg = WeakReference(a) }
            override fun onActivityDestroyed(a: Activity) { if (fg.get() === a) fg = WeakReference(null) }
            override fun onActivityCreated(a: Activity, s: Bundle?) = Unit
            override fun onActivityStarted(a: Activity) = Unit
            override fun onActivityPaused(a: Activity) = Unit
            override fun onActivityStopped(a: Activity) = Unit
            override fun onActivitySaveInstanceState(a: Activity, out: Bundle) = Unit
        })
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
