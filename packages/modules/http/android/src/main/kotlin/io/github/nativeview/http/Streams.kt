package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpCachePolicy
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpResponseHead
import io.github.nativeview.hybrid.HttpTransactionMetrics
import okio.Buffer
import okio.BufferedSource
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.atomic.AtomicLong

/** Receives one stream's events on its thread, with no lock held. */
internal interface StreamEvents {
    fun head(streamId: Long, head: HttpResponseHead)

    fun chunk(streamId: Long, bytes: ByteArray, eof: Boolean)

    fun closed(streamId: Long, status: Int, metrics: HttpTransactionMetrics?)
}

/** Response streams that never read more than their consumer has granted. */
internal class Streams(private val challenges: Challenges, private val events: StreamEvents) {
    private class Stream(val signal: StopSignal, val upload: UploadChannel?, var credits: Long, val idleMs: Long) {
        val lock = Monitor()
        var reading = false
        var idleTimer: ScheduledFuture<*>? = null
        fun armIdle() { if (idleMs > 0 && reading && credits > 0 && idleTimer == null) idleTimer = Timers.expire(signal, idleMs) }
    }

    private val open = ConcurrentHashMap<Long, Stream>()
    private val nextId = AtomicLong(1)

    fun open(session: Session, req: HttpRequest, initialCredits: Int): Long {
        val signal = StopSignal()
        val upload = if (req.bodySource == HttpBodySource.Stream) UploadChannel(signal) else null
        // OkHttp's socket readTimeout keeps ticking at 0 credits; keep head bounded and enforce body idle in `pump`.
        val limits = TimeLimits.stream(req).let { if (it.idle > 0) it.copy(head = it.head.takeIf { h -> h > 0 } ?: it.idle, idle = 0) else it }
        val plan = Requests.plan(session, req, Bodies.prepare(req.body, req.bodySource, upload), limits)
        val policy = Requests.policy(session, req)
        // Every stream holds a thread for as long as it stays open.
        if (open.size >= Workers.MAX_REQUESTS) throw failure(ModStatus.IO_ERROR, "too many open streams")
        val stream = Stream(signal, upload, initialCredits.unsigned, req.readTimeoutMs.unsigned)
        session.enter(signal)
        upload?.let { signal.onStop(it::close) }
        val id = nextId.getAndIncrement()
        open[id] = stream
        val exchange = Exchange(session, challenges, plan, signal)
        Workers.unbounded.execute { deliver(id, stream, session, plan, policy, exchange, req.maxResponseBytes.unsigned) }
        return id
    }

    fun grant(id: Long, bytes: Int) {
        val stream = findUnlessEnded(id) ?: return
        stream.lock.hold {
            stream.credits = minOf(stream.credits + bytes.unsigned, Long.MAX_VALUE / 2)
            stream.armIdle()
            stream.lock.wakeAll()
        }
    }

    fun write(id: Long, data: ByteArray, eof: Boolean, done: (Int) -> Unit) {
        val upload = find(id).upload ?: throw invalid("stream $id does not take a pushed body")
        upload.write(data, eof, done)
    }

    fun cancel(id: Long) { findUnlessEnded(id)?.signal?.stop() }

    /**
     * Null for a stream that has ended: a caller cannot know that yet when it grants credits for the
     * last chunk or cancels, so neither is an error.
     */
    private fun findUnlessEnded(id: Long): Stream? = if (id in 1 until nextId.get()) open[id] else find(id)

    private fun find(id: Long) = open[id] ?: throw failure(ModStatus.NOT_FOUND, "no open stream $id")

    private fun deliver(id: Long, stream: Stream, session: Session, plan: Outgoing, policy: HttpCachePolicy, exchange: Exchange, limit: Long) {
        var received = 0L
        var fromCache = false
        val status = try {
            // Streams are never stored, but policies that name the cache still have to be honored.
            val prefersCache = policy == HttpCachePolicy.ReturnCacheElseLoad || policy == HttpCachePolicy.ReturnCacheDontLoad
            val stored = session.cache?.takeIf { prefersCache }?.lookup(plan.method, Requests.finalUrl(plan.url), Requests.sent(session, plan), policy)
            if (stored is CacheLookup.Hit) {
                fromCache = true
                val r = stored.response
                events.head(id, HttpResponseHead(r.status, r.headers, r.finalUrl, r.protocol))
                pump(id, stream, Buffer().write(r.body), limit, timed = false) { received += it }
            } else {
                if (policy == HttpCachePolicy.ReturnCacheDontLoad) throw Requests.notCached()
                exchange.run { response ->
                    events.head(id, HttpResponseHead(response.code, Exchange.headers(response), Requests.finalUrl(response.request.url), response.protocol.toSpec()))
                    pump(id, stream, checkNotNull(response.body).source(), limit, timed = true) { received += it }
                }
            }
            ModStatus.OK.code
        } catch (e: Throwable) {
            statusOf(stream.signal.settle(e))
        }
        exchange.abandon()
        // Producers still waiting for buffer space must not wait forever.
        stream.upload?.close()
        open.remove(id)
        session.leave(stream.signal)
        events.closed(id, status, exchange.metrics(received, fromCache))
    }

    /**
     * Only a complete body ends with an `eof` chunk; every failure skips it. The end needs no
     * credits, so one buffer is read ahead to find it. Per-read idle timeout pauses at 0 credits.
     */
    private fun pump(id: Long, stream: Stream, source: BufferedSource, limit: Long, timed: Boolean, onReceived: (Long) -> Unit) {
        val chunk = Buffer()
        var total = 0L
        fun <T> readTimed(block: () -> T): T {
            if (!timed || stream.idleMs <= 0) return block()
            stream.lock.hold { stream.reading = true; stream.armIdle() }
            return try { block() } finally { stream.lock.hold { stream.reading = false; stream.idleTimer?.cancel(false); stream.idleTimer = null } }
        }
        while (true) {
            val ended = readTimed { source.exhausted() }
            stream.signal.check()
            if (ended) { events.chunk(id, ByteArray(0), true); return }
            // Before waiting for credits, which nobody grants for bytes beyond the limit.
            if (limit != 0L && total >= limit) throw IOException("the response is larger than $limit bytes")
            val grant = minOf(awaitCredits(stream), if (limit == 0L) CHUNK_BYTES else minOf(limit - total, CHUNK_BYTES))
            val count = readTimed { source.read(chunk, grant) }
            stream.signal.check()
            if (count < 0) { events.chunk(id, ByteArray(0), true); return }
            total += count
            stream.lock.hold { stream.credits -= count }
            onReceived(count)
            events.chunk(id, chunk.readByteArray(), false)
        }
    }

    private fun awaitCredits(stream: Stream): Long = stream.lock.holdAwake(stream.signal) {
        while (stream.credits <= 0) { stream.signal.check(); stream.lock.await() }
        stream.credits
    }

    private companion object { const val CHUNK_BYTES = 64 * 1024L }
}
