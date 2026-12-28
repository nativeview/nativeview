package io.github.nativeview.sensors

import android.app.*
import android.content.Context
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.startup.Initializer
import io.github.nativeview.host.*
import io.github.nativeview.hybrid.*

@Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
class SensorsPermissionFragment : Fragment() {
    var pending: ((Boolean) -> Unit)? = null
    override fun onCreate(s: Bundle?) { super.onCreate(s); retainInstance = true }
    fun prompt(perm: String, cb: (Boolean) -> Unit): Boolean {
        if (pending != null || !isAdded) return false
        pending = cb; requestPermissions(arrayOf(perm), 0x5345); return true
    }
    override fun onRequestPermissionsResult(code: Int, permissions: Array<out String>, grantResults: IntArray) {
        if (code != 0x5345) return
        val cb = pending; pending = null
        cb?.invoke(grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED)
    }
    override fun onDestroy() { val cb = pending; pending = null; cb?.invoke(false); super.onDestroy() }
}

@Suppress("DEPRECATION")
private fun permissionRelay(a: Activity): SensorsPermissionFragment? {
    val fm = a.fragmentManager ?: return null
    (fm.findFragmentByTag("nv.sensors.perm") as? SensorsPermissionFragment)?.let { return it }
    fm.beginTransaction().add(SensorsPermissionFragment(), "nv.sensors.perm").commitAllowingStateLoss(); fm.executePendingTransactions()
    return fm.findFragmentByTag("nv.sensors.perm") as? SensorsPermissionFragment
}

@Suppress("DEPRECATION")
class SensorsInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = SensorsDirectConstants.SERVICE_ID; val hub = NvLocalEventHub(); var active: Activity? = null
        fun track(a: Activity) { if (!a.isFinishing && !a.isDestroyed) active = a }
        (context.applicationContext as? Application)?.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, s: Bundle?) { track(a) }
            override fun onActivityStarted(a: Activity) { track(a) }
            override fun onActivityResumed(a: Activity) { track(a) }
            override fun onActivityDestroyed(a: Activity) { if (active === a) active = null }
            override fun onActivityStopped(a: Activity) = Unit; override fun onActivityPaused(a: Activity) = Unit
            override fun onActivitySaveInstanceState(a: Activity, out: Bundle) = Unit
        })
        val host = lazy {
            AndroidSensorsHost(context.applicationContext,
                onVec3 = { subId, kind, sample ->
                    val w = WireCodec.Writer(); SensorsVec3Event(subId, kind, sample).encodeWire(w)
                    hub.emit(id, SensorsDirectConstants.EVENT_VEC3, 0, w.toByteArray())
                },
                onAttitude = { subId, sample ->
                    val w = WireCodec.Writer(); SensorsAttitudeEvent(subId, sample).encodeWire(w)
                    hub.emit(id, SensorsDirectConstants.EVENT_ATTITUDE, 0, w.toByteArray())
                },
                onPedometer = { subId, sample ->
                    val w = WireCodec.Writer(); SensorsPedometerEvent(subId, sample).encodeWire(w)
                    hub.emit(id, SensorsDirectConstants.EVENT_PEDOMETER, 0, w.toByteArray())
                },
                requestActivityPermission = { perm, cb ->
                    val a = active ?: return@AndroidSensorsHost false
                    if (a.isFinishing || a.isDestroyed) return@AndroidSensorsHost false
                    a.runOnUiThread {
                        if (a.isFinishing || a.isDestroyed) { cb(false); return@runOnUiThread }
                        val ok = runCatching { val relay = permissionRelay(a); relay != null && relay.isAdded && relay.prompt(perm, cb) }.getOrDefault(false)
                        if (!ok) cb(false)
                    }; true
                })
        }
        NvServiceRegistry.registerDefaultProviderFactory(id) { host.value }
        NvServiceRegistry.registerDefaultEventTransportFactory(id) { host.value; hub }
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
