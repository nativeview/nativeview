package io.github.nativeview.camera

import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import kotlin.math.abs

/**
 * One monitor per session, shared with CameraX when it publishes a replacement camera.
 * Enter it before the host lock, never while holding the host lock. Reads of the last
 * accepted ratio stay available even when a control call is in progress.
 */
internal class CameraZoomController(private val control: Control) {
    fun interface Control { fun write(ratio: Float) }

    @Volatile var current = 1f
        private set
    private var applied = false
    private var revision = 0L
    private var generation = 0L
    private var ramp: ScheduledFuture<*>? = null

    fun reset(ratio: Float) {
        cancel()
        if (ratio != current) applied = false
        current = ratio
        revision++
    }

    fun cancel() {
        generation++
        ramp?.cancel(false)
        ramp = null
    }

    // A rebind may run immediately during setActive or later on the main executor.
    // Always write to a fresh control. Coalesce the host replay only after success.
    fun rebind() {
        applied = false
        deliver(current)
    }

    fun ensureApplied(ratio: Float) {
        if (!applied || current != ratio) deliver(ratio)
    }

    fun deliver(ratio: Float) {
        val before = revision
        control.write(ratio)
        // A reentrant setZoom supersedes this write. A reentrant cancellation still
        // needs to retain the step that made it to the camera.
        if (revision == before) {
            current = ratio
            applied = true
            revision++
        }
    }

    fun start(scheduler: ScheduledExecutorService, tickMs: Long, request: ClampedZoomRamp) {
        cancel()
        if (abs(current - request.zoom) <= 1e-4f) return
        val expected = generation
        val period = tickMs.coerceAtLeast(1L)
        var lastTick = System.nanoTime()
        ramp = scheduler.scheduleAtFixedRate({
            synchronized(this) {
                if (generation != expected) return@synchronized
                val now = System.nanoTime()
                val seconds = ((now - lastTick) / 1e9).coerceIn(1e-4, 0.5)
                lastTick = now
                val next = CameraPolicySupport.computeExponentialZoomStep(current, request.zoom, request.rate, seconds)
                try {
                    deliver(next)
                } catch (_: RuntimeException) {
                    // Escaping a periodic task suppresses every subsequent tick, including
                    // a retry of the final step. Keep the last accepted ratio instead.
                    return@synchronized
                }
                if (generation == expected && next == request.zoom) cancel()
            }
        }, period, period, TimeUnit.MILLISECONDS)
    }
}
