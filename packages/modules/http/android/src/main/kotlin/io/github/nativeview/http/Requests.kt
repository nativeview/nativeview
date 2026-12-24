package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.NvHttpPolicy
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpCachePolicy
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpResponse
import io.github.nativeview.http.RequestRules.has
import okhttp3.HttpUrl
import okhttp3.Response
import okio.Buffer
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean

/** Buffered requests and beacons. */
internal class Requests(private val challenges: Challenges) {
    /**
     * Sends [req] and calls [done] exactly once with an `NvModStatus` code. Raising the returned
     * signal cancels the request, also while it still waits for a thread.
     */
    fun send(session: Session, req: HttpRequest, done: (Int, HttpResponse?) -> Unit): StopSignal {
        val signal = StopSignal()
        val plan = plan(session, req, Bodies.prepare(req.body, req.bodySource), TimeLimits.buffered(req))
        val limit = req.maxResponseBytes.unsigned.takeIf { it != 0L }
            ?.coerceAtMost(NvHttpPolicy.MAX_RESPONSE_BYTES.toLong()) ?: NvHttpPolicy.MAX_RESPONSE_BYTES.toLong()
        val policy = policy(session, req)
        session.enter(signal)

        val claimed = AtomicBoolean()
        val deadline = Timers.expire(signal, plan.limits.total)
        fun finish(status: Int, response: HttpResponse?) {
            deadline?.cancel(false)
            session.leave(signal)
            done(status, response)
        }
        var prepared: Exchange? = null
        val exchange = CachedExchange(session, plan, policy, signal) { conditions ->
            Exchange(session, challenges, plan, signal, conditions).also { prepared = it }
        }
        signal.onStop {
            if (claimed.compareAndSet(false, true)) finish(statusOf(Stopped(checkNotNull(signal.cause))), null)
        }
        Workers.requests.execute {
            if (!claimed.compareAndSet(false, true)) return@execute
            val result = runCatching { exchange.send(limit) }
            prepared?.abandon()
            result.fold({ finish(ModStatus.OK.code, it) }, { finish(statusOf(signal.settle(it)), null) })
        }
        return signal
    }

    fun beacon(session: Session, req: HttpRequest): Boolean {
        val payload = when (val source = req.bodySource) {
            null, HttpBodySource.Empty -> req.body.size
            is HttpBodySource.Bytes -> source.value.size
            else -> throw invalid("a beacon takes inline bytes only")
        }
        if (payload > NvHttpPolicy.MAX_BEACON_BYTES) throw invalid("a beacon holds at most ${NvHttpPolicy.MAX_BEACON_BYTES} bytes")
        send(session, req) { _, _ -> }
        return true
    }

    companion object {
        fun plan(
            session: Session,
            req: HttpRequest,
            body: okhttp3.RequestBody?,
            limits: TimeLimits,
        ) = Outgoing(
            url = RequestRules.url(req.url, session.config.schemePolicy),
            method = RequestRules.method(req.method, req.customMethod),
            headers = RequestRules.headers(req.headers, session.config),
            body = body,
            redirectHops = RequestRules.redirectHops(req, session.config),
            limits = limits,
            gate = session.gate,
        )

        /** The headers [plan] goes out with, including those added while sending, as `Vary` may name any. */
        fun sent(session: Session, plan: Outgoing) = plan.headers + listOfNotNull(
            session.cookies?.header(plan.url)?.let { HttpHeader("Cookie", it) },
            HttpHeader("Accept-Encoding", "gzip").takeUnless { plan.headers.has("Accept-Encoding") },
        )

        fun policy(session: Session, req: HttpRequest) = req.cachePolicyOverride ?: session.config.cache.policy

        fun notCached() = unsupported("the response is not in the cache")

        fun finalUrl(url: HttpUrl) = url.newBuilder().fragment(null).build().toString()
    }
}

/** One buffered request answered from the cache where the policy allows it. */
private class CachedExchange(
    private val session: Session,
    private val plan: Outgoing,
    private val policy: HttpCachePolicy,
    private val signal: StopSignal,
    private val exchange: (List<HttpHeader>) -> Exchange,
) {
    fun send(limit: Long): HttpResponse {
        val cache = session.cache
        val requestedUrl = Requests.finalUrl(plan.url)
        val sent = Requests.sent(session, plan)
        val lookup = cache?.lookup(plan.method, requestedUrl, sent, policy) ?: CacheLookup.Miss
        if (lookup is CacheLookup.Hit) {
            signal.check()
            val timeline = Timeline(signal, plan.limits, 0)
            return lookup.response.copy(metrics = timeline.metrics(lookup.response.body.size.toLong(), fromCache = true))
        }
        if (policy == HttpCachePolicy.ReturnCacheDontLoad) throw Requests.notCached()

        val requestedAt = System.currentTimeMillis()
        val stale = lookup as? CacheLookup.Stale
        val exchange = exchange(stale?.conditions.orEmpty())
        return exchange.run { response ->
            val direct = response.request.url == plan.url
            if (stale != null && response.code == 304 && direct) {
                val confirmed = cache!!.confirm(stale.response, Exchange.headers(response))
                cache.store(plan.method, requestedUrl, sent, confirmed, requestedAt, policy)
                confirmed.copy(metrics = exchange.metrics(confirmed.body.size.toLong(), fromCache = true))
            } else {
                val body = read(response, limit)
                val fresh = HttpResponse(
                    status = response.code,
                    headers = Exchange.headers(response),
                    body = body,
                    finalUrl = Requests.finalUrl(response.request.url),
                    protocol = response.protocol.toSpec(),
                    metrics = exchange.metrics(body.size.toLong()),
                )
                // A redirected response describes the target, not the requested URL.
                if (direct || plan.method !in setOf("GET", "HEAD")) {
                    cache?.store(plan.method, requestedUrl, sent, fresh, requestedAt, policy)
                }
                fresh
            }
        }
    }

    private fun read(response: Response, limit: Long): ByteArray {
        val source = checkNotNull(response.body).source()
        val body = Buffer()
        while (source.read(body, CHUNK_BYTES) != -1L) {
            if (body.size > limit) throw IOException("the response is larger than $limit bytes")
        }
        return body.readByteArray()
    }

    private companion object {
        const val CHUNK_BYTES = 64 * 1024L
    }
}
