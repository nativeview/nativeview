package io.github.nativeview.location

import android.Manifest.permission.*
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.location.*
import android.os.Build.VERSION.SDK_INT
import android.os.*
import androidx.core.content.ContextCompat
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import java.util.*
import java.util.concurrent.*
import java.util.concurrent.atomic.AtomicBoolean

/** OS-backed Android geolocation provider using LocationManager and Fragment permission prompts. */
class AndroidLocationHost(
    context: Context,
    private val onPosition: (Int, LocationFix) -> Unit = { _, _ -> },
    private val onAuthChanged: (AuthorizationStatus) -> Unit = {},
    private val onGeofence: (String, GeofenceTransition, LocationFix) -> Unit = { _, _, _ -> },
    private val requestPermissions: ((Array<String>, (Map<String, Boolean>) -> Unit) -> Boolean)? = null,
) : io.github.nativeview.hybrid.LocationProvider, AutoCloseable {
    private data class AuthReq(val id: Long, val always: Boolean, val cancelled: AtomicBoolean, val onDone: (Int, AuthorizationStatus?) -> Unit)
    private val app = context.applicationContext; private val manager = app.getSystemService(LocationManager::class.java)
    private val main = Handler(Looper.getMainLooper()); private val executor = Executors.newSingleThreadExecutor()
    private val watches = ConcurrentHashMap<Int, Pair<WatchConfig, Location?>>()
    private val fences = ConcurrentHashMap<String, Pair<GeofenceRegion, Boolean?>>()
    private val cancels = ConcurrentHashMap<Long, () -> Unit>(); private val authQueue = ArrayDeque<AuthReq>()
    private var authActive = false; private var lastAuth = AuthorizationStatus.NotDetermined; private var nextWatchId = 1
    @Volatile private var listening = false; @Volatile private var closed = false
    private val listener = LocationListener { loc -> deliver(loc) }

    private fun granted(perm: String) = ContextCompat.checkSelfPermission(app, perm) == PackageManager.PERMISSION_GRANTED
    private fun hasLocPerm() = granted(ACCESS_FINE_LOCATION) || granted(ACCESS_COARSE_LOCATION)

    private fun pickProvider(accuracy: Accuracy): String? {
        val m = manager ?: return null
        val order = when (accuracy) {
            Accuracy.Coarse -> listOf(LocationManager.NETWORK_PROVIDER, LocationManager.PASSIVE_PROVIDER)
            Accuracy.Balanced -> listOf(LocationManager.NETWORK_PROVIDER, LocationManager.GPS_PROVIDER)
            else -> listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER)
        }
        return order.firstOrNull { runCatching { m.isProviderEnabled(it) }.getOrDefault(false) } ?: m.getProviders(true).firstOrNull()
    }

    private fun toFix(l: Location) = LocationFix(
        l.latitude, l.longitude, if (l.hasAltitude()) l.altitude else Double.NaN,
        if (l.hasAccuracy()) l.accuracy.toDouble() else -1.0,
        if (SDK_INT >= 26 && l.hasVerticalAccuracy()) l.verticalAccuracyMeters.toDouble() else -1.0,
        if (l.hasSpeed()) l.speed.toDouble() else -1.0, if (l.hasBearing()) l.bearing.toDouble() else -1.0, l.time,
    )

    private fun toPlacemark(a: Address) = Placemark(
        a.featureName ?: "", a.thoroughfare ?: "", a.locality ?: "",
        a.adminArea ?: "", a.postalCode ?: "", a.countryName ?: "", a.countryCode ?: "",
    )

    private fun deliver(loc: Location) {
        val fix = toFix(loc)
        for ((id, entry) in watches) {
            val (cfg, prev) = entry
            if (cfg.distanceFilterM <= 0.0 || prev == null || prev.distanceTo(loc) >= cfg.distanceFilterM) { watches[id] = cfg to loc; onPosition(id, fix) }
        }
        val dist = FloatArray(1)
        for ((id, entry) in fences) {
            val (reg, wasInside) = entry
            Location.distanceBetween(loc.latitude, loc.longitude, reg.latitude, reg.longitude, dist)
            val inside = dist[0] <= reg.radiusM; fences[id] = reg to inside
            if (inside && wasInside != true && reg.notifyOnEntry) onGeofence(id, GeofenceTransition.Entered, fix)
            else if (!inside && wasInside == true && reg.notifyOnExit) onGeofence(id, GeofenceTransition.Exited, fix)
        }
    }

    @SuppressLint("MissingPermission")
    @Synchronized private fun syncUpdates() {
        val m = manager ?: return
        if (closed || (watches.isEmpty() && fences.isEmpty())) { if (listening) { m.removeUpdates(listener); listening = false }; return }
        val best = watches.values.maxByOrNull { it.first.accuracy.ordinal }?.first?.accuracy ?: Accuracy.Balanced
        val provider = pickProvider(best) ?: return
        val minMs = watches.values.map { it.first.minIntervalMs.toLong() }.filter { it > 0 }.minOrNull() ?: 1000L
        val minDist = watches.values.map { it.first.distanceFilterM.toFloat() }.minOrNull() ?: 0f
        if (listening) m.removeUpdates(listener)
        m.requestLocationUpdates(provider, minMs, minDist, listener, Looper.getMainLooper()); listening = true
    }

    override fun authorizationStatus(surfaceToken: Long): AuthorizationStatus = when {
        manager == null -> AuthorizationStatus.Unsupported; granted(ACCESS_FINE_LOCATION) -> AuthorizationStatus.Granted
        granted(ACCESS_COARSE_LOCATION) -> AuthorizationStatus.Limited; else -> AuthorizationStatus.NotDetermined
    }

    private fun pumpAuth() {
        if (closed || authActive) return
        val req = authQueue.pollFirst() ?: return
        if (req.cancelled.get()) { cancels.remove(req.id); req.onDone(ModStatus.CANCELLED.code, null); pumpAuth(); return }
        val cur = authorizationStatus(0)
        if (cur == AuthorizationStatus.Unsupported || (granted(ACCESS_FINE_LOCATION) && (!req.always || SDK_INT < 29 || granted(ACCESS_BACKGROUND_LOCATION)))) {
            cancels.remove(req.id); req.onDone(ModStatus.OK.code, cur); pumpAuth(); return
        }
        val perms = if (req.always && SDK_INT >= 29 && hasLocPerm() && !granted(ACCESS_BACKGROUND_LOCATION)) arrayOf(ACCESS_BACKGROUND_LOCATION)
        else arrayOf(ACCESS_COARSE_LOCATION, ACCESS_FINE_LOCATION)
        val prompt = requestPermissions ?: run { cancels.remove(req.id); req.onDone(ModStatus.UNSUPPORTED.code, null); pumpAuth(); return }
        authActive = true
        if (!prompt(perms) { _ ->
            main.post {
                authActive = false
                val next = authorizationStatus(0).let { if (it == AuthorizationStatus.NotDetermined) AuthorizationStatus.Denied else it }
                if (next != lastAuth) { lastAuth = next; onAuthChanged(next) }
                if (cancels.remove(req.id) != null) req.onDone(ModStatus.OK.code, next)
                pumpAuth()
            }
        }) { authActive = false; cancels.remove(req.id); req.onDone(ModStatus.UNSUPPORTED.code, null); pumpAuth() }
    }

    override fun requestAuthorization(surfaceToken: Long, requestId: Long, always: Boolean, onDone: (Int, AuthorizationStatus?) -> Unit) {
        val cancelled = AtomicBoolean(false)
        cancels[requestId] = { cancelled.set(true); main.post { authQueue.removeAll { it.id == requestId } } }
        main.post {
            if (closed || cancelled.get()) { cancels.remove(requestId); onDone(ModStatus.CANCELLED.code, null); return@post }
            authQueue.addLast(AuthReq(requestId, always, cancelled, onDone)); pumpAuth()
        }
    }

    @SuppressLint("MissingPermission")
    override fun currentPosition(surfaceToken: Long, requestId: Long, accuracy: Accuracy, timeoutMs: Int, onDone: (Int, LocationFix?) -> Unit) {
        val m = manager ?: return onDone(ModStatus.UNSUPPORTED.code, null)
        if (!hasLocPerm()) return onDone(ModStatus.PERMISSION_DENIED.code, null)
        val provider = pickProvider(accuracy) ?: return onDone(ModStatus.UNSUPPORTED.code, null)
        val settled = AtomicBoolean(false); var timer: Runnable? = null
        fun finish(code: Int, fix: LocationFix?, clean: () -> Unit = {}) {
            if (!settled.compareAndSet(false, true)) return
            timer?.let { main.removeCallbacks(it) }; cancels.remove(requestId); clean(); onDone(code, fix)
        }
        fun armTimeout(clean: () -> Unit) {
            cancels[requestId] = { finish(ModStatus.CANCELLED.code, null, clean) }
            if (timeoutMs > 0) { timer = Runnable { finish(ModStatus.CANCELLED.code, null, clean) }; main.postDelayed(timer!!, timeoutMs.toLong()) }
        }
        if (SDK_INT >= 30) {
            val sig = CancellationSignal(); armTimeout { sig.cancel() }
            m.getCurrentLocation(provider, sig, executor) { loc -> finish(if (loc != null) ModStatus.OK.code else ModStatus.NOT_FOUND.code, loc?.let(::toFix)) }
        } else {
            m.getLastKnownLocation(provider)?.let { onDone(ModStatus.OK.code, toFix(it)); return }
            lateinit var oneShot: LocationListener
            oneShot = LocationListener { loc -> finish(ModStatus.OK.code, toFix(loc)) { m.removeUpdates(oneShot) } }
            armTimeout { m.removeUpdates(oneShot) }; m.requestLocationUpdates(provider, 0L, 0f, oneShot, Looper.getMainLooper())
        }
    }

    @Synchronized override fun startWatch(surfaceToken: Long, config: WatchConfig): Int {
        if (!config.distanceFilterM.isFinite() || config.distanceFilterM < 0.0) throw DirectException(ModStatus.INVALID_ARG.code, "distanceFilterM")
        if (manager == null || pickProvider(config.accuracy) == null) throw DirectException(ModStatus.UNSUPPORTED.code, "no enabled location provider")
        if (!hasLocPerm()) throw DirectException(ModStatus.PERMISSION_DENIED.code, "location permission required")
        val id = nextWatchId++; if (nextWatchId <= 0) nextWatchId = 1; watches[id] = config to null; syncUpdates(); return id
    }

    @Synchronized override fun stopWatch(surfaceToken: Long, watchId: Int) {
        if (watchId == 0) throw DirectException(ModStatus.INVALID_ARG.code, "watchId == 0")
        if (watches.remove(watchId) == null) throw DirectException(ModStatus.NOT_FOUND.code, "unknown watch")
        syncUpdates()
    }

    @Synchronized override fun addGeofence(surfaceToken: Long, region: GeofenceRegion) {
        if (region.id.isBlank() || !region.radiusM.isFinite() || region.radiusM < 1.0 || region.latitude !in -90.0..90.0 ||
            region.longitude !in -180.0..180.0 || (!region.notifyOnEntry && !region.notifyOnExit)) throw DirectException(ModStatus.INVALID_ARG.code, "invalid geofence")
        if (manager == null || pickProvider(Accuracy.Balanced) == null) throw DirectException(ModStatus.UNSUPPORTED.code, "no enabled location provider")
        if (!hasLocPerm()) throw DirectException(ModStatus.PERMISSION_DENIED.code, "location permission required")
        fences[region.id] = region to null; syncUpdates()
    }

    @Synchronized override fun removeGeofence(surfaceToken: Long, id: String) {
        if (id.isBlank()) throw DirectException(ModStatus.INVALID_ARG.code, "empty id")
        if (fences.remove(id) == null) throw DirectException(ModStatus.NOT_FOUND.code, "unknown geofence")
        syncUpdates()
    }

    @Suppress("DEPRECATION")
    override fun reverseGeocode(surfaceToken: Long, requestId: Long, latitude: Double, longitude: Double, onDone: (Int, Placemark?) -> Unit) {
        if (latitude !in -90.0..90.0 || longitude !in -180.0..180.0) return onDone(ModStatus.INVALID_ARG.code, null)
        if (!Geocoder.isPresent()) return onDone(ModStatus.UNSUPPORTED.code, null)
        val settled = AtomicBoolean(false); cancels[requestId] = { settled.set(true) }
        fun reply(code: Int, pm: Placemark?) { if (settled.compareAndSet(false, true)) { cancels.remove(requestId); onDone(code, pm) } }
        val geocoder = Geocoder(app, Locale.getDefault())
        if (SDK_INT >= 33) {
            geocoder.getFromLocation(latitude, longitude, 1, object : Geocoder.GeocodeListener {
                override fun onGeocode(list: MutableList<Address>) { val a = list.firstOrNull(); reply(if (a != null) ModStatus.OK.code else ModStatus.NOT_FOUND.code, a?.let(::toPlacemark)) }
                override fun onError(msg: String?) { reply(ModStatus.IO_ERROR.code, null) }
            })
        } else executor.execute {
            val a = runCatching { geocoder.getFromLocation(latitude, longitude, 1) }.getOrNull()?.firstOrNull()
            reply(if (a != null) ModStatus.OK.code else ModStatus.NOT_FOUND.code, a?.let(::toPlacemark))
        }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) { cancels.remove(requestId)?.invoke() }

    @Synchronized override fun close() {
        closed = true; watches.clear(); fences.clear(); cancels.values.forEach { it.invoke() }; cancels.clear()
        main.post { while (true) { val req = authQueue.pollFirst() ?: break; req.onDone(ModStatus.CANCELLED.code, null) } }; syncUpdates(); executor.shutdownNow()
    }
}
