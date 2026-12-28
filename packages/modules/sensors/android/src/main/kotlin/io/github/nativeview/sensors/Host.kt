package io.github.nativeview.sensors

import android.Manifest.permission.ACTIVITY_RECOGNITION
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Build.VERSION.SDK_INT
import android.os.Handler
import android.os.Looper
import androidx.core.content.ContextCompat
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import java.util.ArrayDeque
import java.util.concurrent.ConcurrentHashMap

/** OS-backed Android SensorManager provider with configurable sampling rate, batching, and cleanup on close. */
class AndroidSensorsHost(
    context: Context,
    private val onVec3: (Int, SensorKind, Vec3Sample) -> Unit = { _, _, _ -> },
    private val onAttitude: (Int, AttitudeSample) -> Unit = { _, _ -> },
    private val onPedometer: (Int, PedometerSample) -> Unit = { _, _ -> },
    private val requestActivityPermission: ((String, (Boolean) -> Unit) -> Boolean)? = null,
) : SensorsProvider, AutoCloseable {
    private data class Sub(val kind: SensorKind, var intervalMs: Int)
    private data class PermReq(val kind: SensorKind, val onDone: (Int, SensorAvailability?) -> Unit)
    private val app = context.applicationContext
    private val manager = app.getSystemService(SensorManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val subs = ConcurrentHashMap<Int, Sub>()
    private val listeners = mutableMapOf<SensorKind, SensorEventListener>()
    private val permQueue = ArrayDeque<PermReq>()
    private var permActive = false
    private var nextSubId = 1
    @Volatile private var closed = false

    private fun sensorFor(kind: SensorKind): Sensor? {
        val m = manager ?: return null
        return when (kind) {
            SensorKind.Accelerometer -> m.getDefaultSensor(Sensor.TYPE_ACCELEROMETER)
            SensorKind.Gyroscope -> m.getDefaultSensor(Sensor.TYPE_GYROSCOPE)
            SensorKind.Magnetometer -> m.getDefaultSensor(Sensor.TYPE_MAGNETIC_FIELD)
            SensorKind.Attitude -> m.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR) ?: m.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR)
            SensorKind.Pedometer -> m.getDefaultSensor(Sensor.TYPE_STEP_COUNTER)
        }
    }

    private fun normalizeInterval(ms: Int): Int {
        if (ms == 0) return 20
        if (ms !in 1..60_000) throw DirectException(ModStatus.INVALID_ARG.code, "intervalMs out of range")
        return ms
    }

    @Synchronized private fun syncKind(kind: SensorKind) {
        val m = manager ?: return
        listeners.remove(kind)?.let { m.unregisterListener(it) }
        if (closed) return
        val minMs = subs.values.filter { it.kind == kind }.minOfOrNull { it.intervalMs } ?: return
        val sensor = sensorFor(kind) ?: return
        val periodUs = (minMs.toLong() * 1000L).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
        val maxLatencyUs = (periodUs.toLong() * 2L).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
        val listener = object : SensorEventListener {
            override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}
            override fun onSensorChanged(event: SensorEvent) {
                val ids = subs.entries.filter { it.value.kind == kind }.map { it.key }
                if (ids.isEmpty()) return
                when (kind) {
                    SensorKind.Accelerometer, SensorKind.Gyroscope, SensorKind.Magnetometer -> {
                        val s = Vec3Sample(event.values[0].toDouble(), event.values[1].toDouble(), event.values[2].toDouble(), event.timestamp)
                        ids.forEach { onVec3(it, kind, s) }
                    }
                    SensorKind.Attitude -> {
                        val q = FloatArray(4); SensorManager.getQuaternionFromVector(q, event.values)
                        val s = AttitudeSample(q[1].toDouble(), q[2].toDouble(), q[3].toDouble(), q[0].toDouble(), event.timestamp)
                        ids.forEach { onAttitude(it, s) }
                    }
                    SensorKind.Pedometer -> {
                        val s = PedometerSample(event.values[0].toLong(), Double.NaN, Double.NaN, event.timestamp)
                        ids.forEach { onPedometer(it, s) }
                    }
                }
            }
        }
        if (m.registerListener(listener, sensor, periodUs, maxLatencyUs)) listeners[kind] = listener
    }

    override fun capabilities(surfaceToken: Long) = SensorCapabilities(
        accelerometer = sensorFor(SensorKind.Accelerometer) != null,
        gyroscope = sensorFor(SensorKind.Gyroscope) != null,
        magnetometer = sensorFor(SensorKind.Magnetometer) != null,
        attitude = sensorFor(SensorKind.Attitude) != null,
        pedometer = sensorFor(SensorKind.Pedometer) != null,
        reserved0 = 0, reserved1 = 0, reserved2 = 0,
    )

    override fun availability(surfaceToken: Long, kind: SensorKind): SensorAvailability {
        if (sensorFor(kind) == null) return SensorAvailability.Unsupported
        if (kind == SensorKind.Pedometer && SDK_INT >= 29 &&
            ContextCompat.checkSelfPermission(app, ACTIVITY_RECOGNITION) != PackageManager.PERMISSION_GRANTED) {
            return SensorAvailability.PermissionRequired
        }
        return SensorAvailability.Available
    }

    private fun pumpPerm() {
        if (closed || permActive) return
        val req = permQueue.pollFirst() ?: return
        val cur = availability(0, req.kind)
        if (cur != SensorAvailability.PermissionRequired || req.kind != SensorKind.Pedometer || SDK_INT < 29) {
            req.onDone(ModStatus.OK.code, cur); pumpPerm(); return
        }
        val prompt = requestActivityPermission
        if (prompt == null) { req.onDone(ModStatus.UNSUPPORTED.code, null); pumpPerm(); return }
        permActive = true
        val launched = prompt(ACTIVITY_RECOGNITION) { granted ->
            main.post {
                permActive = false
                if (!closed) req.onDone(ModStatus.OK.code, if (granted) SensorAvailability.Available else SensorAvailability.Denied)
                pumpPerm()
            }
        }
        if (!launched) { permActive = false; req.onDone(ModStatus.UNSUPPORTED.code, null); pumpPerm() }
    }

    override fun requestPermission(surfaceToken: Long, requestId: Long, kind: SensorKind, onDone: (Int, SensorAvailability?) -> Unit) {
        main.post {
            if (closed) { onDone(ModStatus.CANCELLED.code, null); return@post }
            permQueue.addLast(PermReq(kind, onDone))
            pumpPerm()
        }
    }

    @Synchronized override fun subscribe(surfaceToken: Long, kind: SensorKind, intervalMs: Int): Int {
        val norm = normalizeInterval(intervalMs)
        when (availability(surfaceToken, kind)) {
            SensorAvailability.Unsupported -> throw DirectException(ModStatus.UNSUPPORTED.code, "sensor unsupported")
            SensorAvailability.PermissionRequired, SensorAvailability.Denied -> throw DirectException(ModStatus.PERMISSION_DENIED.code, "sensor permission required")
            SensorAvailability.Available -> {}
        }
        val id = nextSubId++; if (nextSubId <= 0) nextSubId = 1
        subs[id] = Sub(kind, norm)
        syncKind(kind)
        return id
    }

    @Synchronized override fun setInterval(surfaceToken: Long, subscriptionId: Int, intervalMs: Int) {
        if (subscriptionId == 0) throw DirectException(ModStatus.INVALID_ARG.code, "subscriptionId == 0")
        val norm = normalizeInterval(intervalMs)
        val entry = subs[subscriptionId] ?: throw DirectException(ModStatus.NOT_FOUND.code, "unknown subscription")
        entry.intervalMs = norm
        syncKind(entry.kind)
    }

    @Synchronized override fun unsubscribe(surfaceToken: Long, subscriptionId: Int) {
        if (subscriptionId == 0) throw DirectException(ModStatus.INVALID_ARG.code, "subscriptionId == 0")
        val removed = subs.remove(subscriptionId) ?: throw DirectException(ModStatus.NOT_FOUND.code, "unknown subscription")
        syncKind(removed.kind)
    }

    @Synchronized override fun close() {
        closed = true; subs.clear()
        val m = manager; if (m != null) listeners.values.forEach { m.unregisterListener(it) }
        listeners.clear()
        main.post {
            permActive = false
            while (true) { val req = permQueue.pollFirst() ?: break; req.onDone(ModStatus.CANCELLED.code, null) }
        }
    }
}
