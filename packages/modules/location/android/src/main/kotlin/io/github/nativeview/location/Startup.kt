package io.github.nativeview.location

import android.app.*
import android.content.Context
import android.content.pm.PackageManager
import android.os.Bundle
import android.view.View
import androidx.startup.Initializer
import io.github.nativeview.host.*
import io.github.nativeview.hybrid.*

/** Adapter seam for plugging MapLibre or Google Maps native views into `NvMapView`. */
interface AndroidMapAdapter {
    fun create(context: Context, propsBytes: ByteArray): View
    fun update(view: View, propsBytes: ByteArray)
    fun release(view: View) {}
}

object MapAdapterRegistry { @Volatile var adapter: AndroidMapAdapter? = null }

@Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
class LocationPermissionFragment : Fragment() {
    var pending: ((Map<String, Boolean>) -> Unit)? = null
    override fun onCreate(s: Bundle?) { super.onCreate(s); retainInstance = true }
    fun prompt(perms: Array<String>, cb: (Map<String, Boolean>) -> Unit): Boolean { if (pending != null || !isAdded) return false; pending = cb; requestPermissions(perms, 0x4c4f); return true }
    override fun onRequestPermissionsResult(code: Int, permissions: Array<out String>, grantResults: IntArray) {
        if (code != 0x4c4f) return
        val cb = pending; pending = null
        cb?.invoke(permissions.indices.associate { permissions[it] to (it < grantResults.size && grantResults[it] == PackageManager.PERMISSION_GRANTED) })
    }
    override fun onDestroy() { val cb = pending; pending = null; cb?.invoke(emptyMap()); super.onDestroy() }
}

@Suppress("DEPRECATION")
private fun permissionRelay(a: Activity): LocationPermissionFragment? {
    val fm = a.fragmentManager ?: return null
    (fm.findFragmentByTag("nv.location.perm") as? LocationPermissionFragment)?.let { return it }
    fm.beginTransaction().add(LocationPermissionFragment(), "nv.location.perm").commitAllowingStateLoss(); fm.executePendingTransactions()
    return fm.findFragmentByTag("nv.location.perm") as? LocationPermissionFragment
}

@Suppress("DEPRECATION")
class LocationInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = LocationDirectConstants.SERVICE_ID; val hub = NvLocalEventHub(); var active: Activity? = null
        fun track(a: Activity) { if (!a.isFinishing && !a.isDestroyed) active = a }
        (context.applicationContext as? Application)?.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, s: Bundle?) { track(a) }
            override fun onActivityStarted(a: Activity) { track(a) }
            override fun onActivityResumed(a: Activity) { track(a) }
            override fun onActivityDestroyed(a: Activity) { if (active === a) active = null }
            override fun onActivityStopped(a: Activity) = Unit; override fun onActivityPaused(a: Activity) = Unit
            override fun onActivitySaveInstanceState(a: Activity, out: Bundle) = Unit
        })
        fun emit(evId: Int, enc: (WireCodec.Writer) -> Unit) { val w = WireCodec.Writer(); enc(w); hub.emit(id, evId, 0, w.toByteArray()) }
        val host = lazy {
            AndroidLocationHost(context.applicationContext,
                onPosition = { wId, fix -> emit(LocationDirectConstants.EVENT_POSITION) { LocationPositionEvent(wId, fix).encodeWire(it) } },
                onAuthChanged = { st -> emit(LocationDirectConstants.EVENT_AUTHORIZATION_CHANGED) { LocationAuthorizationChangedEvent(st).encodeWire(it) } },
                onGeofence = { fId, tr, fix -> emit(LocationDirectConstants.EVENT_GEOFENCE_EVENT) { LocationGeofenceEventEvent(fId, tr, fix).encodeWire(it) } },
                requestPermissions = { perms, cb ->
                    val a = active ?: return@AndroidLocationHost false; if (a.isFinishing || a.isDestroyed) return@AndroidLocationHost false
                    a.runOnUiThread { if (a.isFinishing || a.isDestroyed) cb(emptyMap()) else if (!runCatching { permissionRelay(a)?.takeIf { it.isAdded }?.prompt(perms, cb) == true }.getOrDefault(false)) cb(emptyMap()) }; true
                })
        }
        NvServiceRegistry.registerDefaultProviderFactory(id) { host.value }
        NvServiceRegistry.registerDefaultEventTransportFactory(id) { host.value; hub }
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
