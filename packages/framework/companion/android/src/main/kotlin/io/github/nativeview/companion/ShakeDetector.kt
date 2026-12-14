package io.github.nativeview.companion

import android.content.Context
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import kotlin.math.sqrt

/**
 * Accelerometer (`Sensor.TYPE_ACCELEROMETER`) shake gesture detector triggering the host-isolated
 * Companion Dev Sheet.
 *
 * Requires [requiredPeaks] samples exceeding [thresholdG] within [windowMs], followed by a
 * [cooldownMs] lockout so a single shake triggers the sheet exactly once.
 */
class ShakeDetector(
    private val thresholdG: Float = DEFAULT_THRESHOLD_G,
    private val windowMs: Long = DEFAULT_WINDOW_MS,
    private val cooldownMs: Long = DEFAULT_COOLDOWN_MS,
    private val requiredPeaks: Int = DEFAULT_REQUIRED_PEAKS,
    private val onShake: () -> Unit,
) : SensorEventListener {

    private var windowStartMs: Long = 0L
    private var peakCount: Int = 0
    private var lastTriggerMs: Long = Long.MIN_VALUE

    private var sensorManager: SensorManager? = null
    private var registered: Boolean = false

    /** Starts listening to `TYPE_ACCELEROMETER` on [context] (no-op when hardware is absent). */
    fun start(context: Context): Boolean {
        if (registered) return true
        val mgr = context.getSystemService(Context.SENSOR_SERVICE) as? SensorManager ?: return false
        val accel = mgr.getDefaultSensor(Sensor.TYPE_ACCELEROMETER) ?: return false
        val ok = mgr.registerListener(this, accel, SensorManager.SENSOR_DELAY_UI)
        if (ok) {
            sensorManager = mgr
            registered = true
        }
        return ok
    }

    /** Unregisters from [SensorManager] and resets peak tracking state. */
    fun stop() {
        if (registered) {
            sensorManager?.unregisterListener(this)
            registered = false
        }
        sensorManager = null
        reset()
    }

    /** Resets internal shake-window counters. */
    fun reset() {
        windowStartMs = 0L
        peakCount = 0
    }

    override fun onSensorChanged(event: SensorEvent?) {
        if (event == null || event.sensor?.type != Sensor.TYPE_ACCELEROMETER) return
        val vals = event.values
        if (vals.size < 3) return
        val nowMs = event.timestamp / 1_000_000L
        processSample(vals[0], vals[1], vals[2], nowMs)
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit

    /**
     * Pure deterministic accelerometer sample processor (m/s^2) returning `true` when this sample
     * crossed the shake gesture threshold and invoked [onShake].
     */
    fun processSample(ax: Float, ay: Float, az: Float, nowMs: Long): Boolean {
        if (!ax.isFinite() || !ay.isFinite() || !az.isFinite()) return false
        val gx = ax / GRAVITY_EARTH
        val gy = ay / GRAVITY_EARTH
        val gz = az / GRAVITY_EARTH
        val gForce = sqrt((gx * gx + gy * gy + gz * gz).toDouble()).toFloat()
        if (gForce < thresholdG) return false

        if (lastTriggerMs != Long.MIN_VALUE && nowMs >= lastTriggerMs && (nowMs - lastTriggerMs) < cooldownMs) {
            return false
        }

        if (peakCount == 0 || nowMs < windowStartMs || (nowMs - windowStartMs) > windowMs) {
            windowStartMs = nowMs
            peakCount = 1
        } else {
            peakCount += 1
        }

        if (peakCount >= requiredPeaks) {
            peakCount = 0
            windowStartMs = 0L
            lastTriggerMs = nowMs
            onShake()
            return true
        }
        return false
    }

    companion object {
        const val GRAVITY_EARTH: Float = SensorManager.GRAVITY_EARTH
        const val DEFAULT_THRESHOLD_G: Float = 2.7f
        const val DEFAULT_WINDOW_MS: Long = 500L
        const val DEFAULT_COOLDOWN_MS: Long = 1000L
        const val DEFAULT_REQUIRED_PEAKS: Int = 2
    }
}
