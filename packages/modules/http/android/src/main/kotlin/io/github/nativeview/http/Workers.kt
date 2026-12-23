package io.github.nativeview.http

import okhttp3.Dns
import java.net.InetAddress
import java.net.UnknownHostException
import java.util.concurrent.ExecutionException
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.FutureTask
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadFactory
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/** Threads shared by every session; OkHttp calls block one each. */
internal object Workers {
    const val MAX_REQUESTS = 64

    private val names = AtomicInteger()
    private val threads = ThreadFactory { task ->
        Thread(task, "nv-http-${names.incrementAndGet()}").apply { isDaemon = true }
    }

    /** Buffered requests; more than [MAX_REQUESTS] at once wait their turn. */
    val requests: ExecutorService =
        ThreadPoolExecutor(MAX_REQUESTS, MAX_REQUESTS, 30, TimeUnit.SECONDS, LinkedBlockingQueue(), threads)
            .apply { allowCoreThreadTimeOut(true) }

    /** Streams, transfers, and events, which must never wait for one another. */
    val unbounded: ExecutorService = Executors.newCachedThreadPool(threads)
}

/** Looks hosts up on another thread, because the system resolver cannot be interrupted. */
internal object StoppableDns : Dns {
    override fun lookup(hostname: String): List<InetAddress> {
        val signal = Exchange.current()?.signal ?: return Dns.SYSTEM.lookup(hostname)
        val task = FutureTask { Dns.SYSTEM.lookup(hostname) }
        val abandon: () -> Unit = { task.cancel(false) }
        signal.onStop(abandon)
        try {
            Workers.unbounded.execute(task)
            return task.get()
        } catch (e: ExecutionException) {
            throw e.cause as? UnknownHostException ?: UnknownHostException(hostname).apply { initCause(e.cause) }
        } catch (e: java.util.concurrent.CancellationException) {
            throw Stopped(signal.cause ?: StopCause.Cancelled)
        } finally {
            signal.removeHook(abandon)
        }
    }
}

/** Delivers one owner's events in order, on a pool thread and without any lock held. */
internal class OrderedEvents {
    private val queue = ArrayDeque<() -> Unit>()
    private var opened = false
    private var draining = false

    fun post(event: () -> Unit) {
        val start = synchronized(queue) {
            queue.addLast(event)
            claim()
        }
        if (start) Workers.unbounded.execute(::drain)
    }

    /** Starts delivery. Events posted earlier are kept until then, so a rejected owner stays silent. */
    fun open() {
        val start = synchronized(queue) {
            opened = true
            claim()
        }
        if (start) Workers.unbounded.execute(::drain)
    }

    private fun claim() = (opened && !draining && queue.isNotEmpty()).also { if (it) draining = true }

    private fun drain() {
        while (true) {
            val next = synchronized(queue) {
                queue.removeFirstOrNull().also { if (it == null) draining = false }
            } ?: return
            next()
        }
    }
}
