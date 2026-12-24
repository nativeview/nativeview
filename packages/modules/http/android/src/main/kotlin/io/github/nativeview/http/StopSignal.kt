package io.github.nativeview.http

import androidx.annotation.VisibleForTesting
import java.io.IOException
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit

/** Why running work has to end, weakest first: a stronger cause replaces a weaker one. */
internal enum class StopCause { TimedOut, Suspended, Paused, Cancelled }

/** Thrown by work that ended because of its [StopSignal]. */
internal class Stopped(val reason: StopCause) : IOException(
    when (reason) {
        StopCause.TimedOut -> "HTTP request timed out"
        StopCause.Suspended -> "HTTP transfer suspended by the system"
        StopCause.Paused -> "HTTP transfer paused"
        StopCause.Cancelled -> "HTTP request cancelled"
    },
)

/** Work that a closing session ends. */
internal fun interface Stoppable {
    fun stop()
}

/**
 * The single way to end a request, stream, or transfer run.
 *
 * Timers, pauses, and cancellations all race here, so the outcome depends on their priority rather
 * than on which thread was first.
 */
internal class StopSignal : Stoppable {
    private val lock = Monitor()
    private val hooks = LinkedHashSet<() -> Unit>()
    private var sealed = false

    @Volatile
    var cause: StopCause? = null
        private set

    override fun stop() = raise(StopCause.Cancelled)

    fun raise(next: StopCause) {
        val toRun: List<() -> Unit>
        lock.hold {
            val current = cause
            if (sealed || (current != null && current >= next)) return
            cause = next
            toRun = if (current == null) hooks.toList() else emptyList()
            lock.wakeAll()
        }
        toRun.forEach { it() }
    }

    fun check() {
        cause?.let { throw Stopped(it) }
    }

    /** Passes the point of no return: throws when already stopped, ignores later stops otherwise. */
    fun seal() = lock.hold {
        check()
        sealed = true
    }

    /** Decides how the work ended: its [error], unless a stop caused it. Later stops have no effect. */
    fun settle(error: Throwable): Throwable = lock.hold {
        sealed = true
        cause?.takeIf { error is IOException }?.let(::Stopped) ?: error
    }

    /** Runs [hook] when the signal is raised, or right away when it already was. */
    fun onStop(hook: () -> Unit) {
        val runNow = lock.hold {
            if (cause == null) hooks.add(hook)
            cause != null
        }
        if (runNow) hook()
    }

    fun removeHook(hook: () -> Unit) {
        lock.hold { hooks.remove(hook) }
    }

    /** Waits up to [millis] and throws [Stopped] as soon as the signal is raised. */
    fun sleep(millis: Long) {
        val until = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(millis)
        lock.hold {
            while (true) {
                check()
                val left = TimeUnit.NANOSECONDS.toMillis(until - System.nanoTime())
                if (left <= 0) return
                lock.await(left)
            }
        }
    }
}

/** Timers raising [StopCause.TimedOut]. What a stop sets off runs on the pool, so it cannot delay other timers. */
internal object Timers {
    private val clock = ScheduledThreadPoolExecutor(1) { task ->
        Thread(task, "nv-http-timer").apply { isDaemon = true }
    }.apply { removeOnCancelPolicy = true }

    @get:VisibleForTesting
    val pending: Int get() = clock.queue.size

    /** `null` for [millis] `0`, which sets no limit. */
    fun expire(signal: StopSignal, millis: Long): ScheduledFuture<*>? =
        if (millis <= 0) null else clock.schedule({ Workers.unbounded.execute { signal.raise(StopCause.TimedOut) } }, millis, TimeUnit.MILLISECONDS)
}
