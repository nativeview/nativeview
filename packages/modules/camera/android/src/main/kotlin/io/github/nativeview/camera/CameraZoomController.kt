package io.github.nativeview.camera

import com.google.common.util.concurrent.ListenableFuture
import java.util.concurrent.Executor
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.math.abs

/**
 * One delivery lock per session, shared with CameraX when it publishes a replacement camera.
 * Enter it before the host lock, never while holding the host lock. Reads of the last
 * accepted ratio stay available even when a control call is in progress.
 */
internal class CameraZoomController(private val control: Control) {
    // Synchronous pipelines return null. CameraX can also reject a write after submission.
    fun interface Control { fun write(ratio: Float): ListenableFuture<Void>? }

    val lock = ReentrantLock()
    @Volatile var current = 1f
        private set
    @Volatile private var retired = false
    private val appliedRevision = AtomicLong()
    private var revision = 0L
    private var generation = 0L
    private var ramp: ScheduledFuture<*>? = null

    fun reset(ratio: Float) {
        cancel()
        if (ratio != current) invalidate()
        current = ratio
        revision++
    }

    // Detachment must fence queued ticks in every session before waiting for any delivery.
    fun retire() { retired = true }

    fun cancel() {
        generation++
        ramp?.cancel(false)
        ramp = null
    }

    fun invalidate() { appliedRevision.set(0L) }

    fun rebind() {
        invalidate()
        deliver(current)
    }

    fun ensureApplied(ratio: Float) {
        if (appliedRevision.get() == 0L || current != ratio) deliver(ratio)
    }

    fun deliver(ratio: Float) {
        val before = revision
        val future = control.write(ratio)
        // A reentrant setZoom supersedes this write. A reentrant cancellation still
        // needs to retain the step that made it to the camera.
        if (revision != before) return
        current = ratio
        val accepted = ++revision
        appliedRevision.set(accepted)
        future?.addListener({
            // CameraX cancels superseded writes, even for the same ratio. Never take
            // the delivery lock from a completion on CameraX's own executor.
            try {
                future.get()
            } catch (_: Exception) {
                appliedRevision.compareAndSet(accepted, 0L)
            }
        }, direct)
    }

    fun start(
        scheduler: ScheduledExecutorService,
        tickMs: Long,
        request: ClampedZoomRamp,
        onFailure: (RuntimeException) -> Unit,
    ) {
        cancel()
        if (abs(current - request.zoom) <= 1e-4f) {
            ensureApplied(current)
            return
        }
        val expected = generation
        val period = tickMs.coerceAtLeast(1L)
        var lastTick = System.nanoTime()
        var failures = 0
        ramp = scheduler.scheduleAtFixedRate({
            val failure = lock.withLock {
                if (retired || generation != expected) return@scheduleAtFixedRate
                val now = System.nanoTime()
                val seconds = ((now - lastTick) / 1e9).coerceIn(1e-4, 0.5)
                lastTick = now
                val next = CameraPolicySupport.computeExponentialZoomStep(current, request.zoom, request.rate, seconds)
                try {
                    deliver(next)
                    failures = 0
                    if (generation == expected && next == request.zoom) cancel()
                    null
                } catch (error: RuntimeException) {
                    if (generation != expected || ++failures < MAX_FAILURES) return@scheduleAtFixedRate
                    cancel()
                    error
                }
            }
            if (failure != null && !retired) onFailure(failure)
        }, period, period, TimeUnit.MILLISECONDS)
    }

    private companion object {
        const val MAX_FAILURES = 4
        val direct = Executor { it.run() }
    }
}
