package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.AuthChallenge
import io.github.nativeview.hybrid.HttpAuthChallengeKind
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpTransactionMetrics
import okhttp3.Call
import okhttp3.Credentials
import okhttp3.Headers
import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.Route
import java.io.IOException
import java.util.concurrent.TimeUnit

/** A validated request, ready to be sent. */
internal class Outgoing(
    val url: HttpUrl,
    val method: String,
    val headers: List<HttpHeader>,
    val body: RequestBody?,
    /** `null` hands 3xx responses to the caller. */
    val redirectHops: Long?,
    val limits: TimeLimits,
    val gate: NetworkGate,
    val onSent: ((Long) -> Unit)? = null,
    /** Called before waiting for a permitted network and once there is one. */
    val onWaiting: () -> Unit = {},
    val onAdmitted: () -> Unit = {},
)

/**
 * Sends one request within its time limits, following redirects and answering challenges.
 *
 * OkHttp's own redirect handling is off: it keeps cookies and ranges across origins, replays bodies
 * the session cannot, and has a fixed hop limit. The clock starts when the exchange is created.
 */
internal class Exchange(
    private val session: Session,
    private val challenges: Challenges,
    private val request: Outgoing,
    val signal: StopSignal,
    /** Cache validators. They only concern the requested URL, so a redirect drops them. */
    private val conditions: List<HttpHeader> = emptyList(),
) {
    /** What answers a challenge. The header is computed per request, as Digest covers its method and URL. */
    private class Answer(val scheme: AuthScheme, val credential: Credential)


    private val client: OkHttpClient = session.client.newBuilder()
        .readTimeout(request.limits.idle, TimeUnit.MILLISECONDS)
        // A peer that stops reading fails like one that stops sending.
        .writeTimeout(TimeLimits.transfer(0).idle, TimeUnit.MILLISECONDS)
        .socketFactory(request.gate.sockets)
        .apply { if (request.limits.connect > 0) connectTimeout(request.limits.connect, TimeUnit.MILLISECONDS) }
        .build()
    private val timeline = Timeline(signal, request.limits, client.connectTimeoutMillis.toLong())
    private val deadline = Timers.expire(signal, request.limits.total)
    private val startedAt = System.nanoTime()
    private var tunnelFailures = 0
    private var proxyFailures = 0
    private var originFailures = 0

    @Volatile
    private var call: Call? = null

    fun metrics(decodedBytes: Long, fromCache: Boolean = false): HttpTransactionMetrics = timeline.metrics(decodedBytes, fromCache)

    /** Ends the timers of an exchange that never runs. */
    fun abandon() {
        deadline?.cancel(false)
        timeline.close()
    }

    /** Calls [consume] with the final response and closes it. Throws [Stopped] once the signal is raised. */
    fun <T> run(consume: (Response) -> T): T {
        val cancelCall: () -> Unit = { call?.cancel() }
        val outer = active.get()
        active.set(this)
        signal.onStop(cancelCall)
        try {
            return open().use(consume)
        } catch (e: IOException) {
            // Cancelling a call surfaces as an arbitrary I/O error.
            throw signal.cause?.let(::Stopped) ?: e
        } finally {
            signal.removeHook(cancelCall)
            active.set(outer)
            abandon()
        }
    }

    private fun open(): Response {
        var url = request.url
        var method = request.method
        var headers = request.headers
        var conditions = conditions
        var body = request.body
        var originAnswer: Answer? = null
        var proxyAnswer: Answer? = null
        var hops = 0L
        while (true) {
            RequestRules.checked(url, session.config.schemePolicy)
            request.gate.enter(signal, request.onWaiting)
            request.onAdmitted()
            val response = send(url, method, headers + conditions, body, originAnswer, proxyAnswer)
            var next: HttpUrl? = null
            var keep = false
            try {
                session.cookies?.receive(url, response.headers("Set-Cookie"))
                if (response.code in redirects && request.redirectHops != null) {
                    next = redirect(url, response)
                } else {
                    // A pushed body is gone after the first attempt.
                    val asks = (response.code == 401 || response.code == 407) && body?.isOneShot() != true
                    val answer = if (asks) answer(url, response) else null
                    if (answer == null) {
                        keep = true
                        return response
                    }
                    if (response.code == 407) proxyAnswer = answer else originAnswer = answer
                }
            } finally {
                if (!keep) response.close()
            }
            if (next == null) continue
            if (hops++ >= checkNotNull(request.redirectHops)) throw IOException("more than ${request.redirectHops} redirects")
            if (!RequestRules.sameOrigin(url, next)) {
                headers = RequestRules.withoutOriginBound(headers)
                originAnswer = null
            }
            conditions = emptyList()
            originFailures = 0
            proxyFailures = 0
            if (response.code == 303 || (response.code in 301..302 && method == "POST")) {
                if (method != "HEAD") method = "GET"
                body = null
                headers = RequestRules.withoutBodyHeaders(headers)
            } else if (body?.isOneShot() == true) {
                throw invalid("a ${response.code} redirect needs the request body again, but it was streamed")
            }
            url = next
        }
    }

    private fun redirect(from: HttpUrl, response: Response): HttpUrl {
        val location = response.header("Location")
            ?: throw failure(ModStatus.CODEC, "HTTP ${response.code} redirect without a Location header")
        return from.resolve(location)?.newBuilder()?.fragment(null)?.build()
            ?: throw failure(ModStatus.PERMISSION_DENIED, "redirect to an unsupported URL")
    }

    private fun send(
        url: HttpUrl,
        method: String,
        headers: List<HttpHeader>,
        body: RequestBody?,
        originAnswer: Answer?,
        proxyAnswer: Answer?,
    ): Response {
        signal.check()
        val wire = Headers.Builder()
        for (header in headers) {
            // The session's own proxy credentials come first; `Proxies` adds them.
            val replaced = header.name.equals("Proxy-Authorization", true) && session.proxies.credential != null
            if (!replaced && !header.name.equals("Cookie", true)) wire.addUnsafeNonAscii(header.name, header.value)
        }
        // Each covers the request target, which names the whole URL when a proxy forwards it.
        val target = url.encodedPath + (url.encodedQuery?.let { "?$it" } ?: "")
        originAnswer?.let { wire["Authorization"] = it.scheme.authorize(it.credential, method, target) }
        proxyAnswer?.let { wire["Proxy-Authorization"] = it.scheme.authorize(it.credential, method, Requests.finalUrl(url)) }
        val own = headers.filter { it.name.equals("Cookie", true) }.map { it.value }
        val cookies = (own + listOfNotNull(session.cookies?.header(url))).filter { it.isNotEmpty() }
        if (cookies.isNotEmpty()) wire.addUnsafeNonAscii("Cookie", cookies.joinToString("; "))

        val payload = (body ?: EMPTY.takeIf { method in bodyMethods })?.let {
            OutgoingBody(it, wire["Content-Type"] != null, RequestRules.isIdempotent(method), request.onSent)
        }
        val next = Request.Builder().url(url).headers(wire.build()).method(method, payload)
            .tag(Timeline::class.java, timeline).build()
        timeline.beginHop()
        val sending = client.newCall(next)
        call = sending
        // A stop raised before the assignment did not see this call.
        signal.check()
        return sending.execute()
    }

    /** The answer to a `401` or `407`, or `null` to hand the response to the caller. */
    private fun answer(url: HttpUrl, response: Response): Answer? {
        val scheme = AuthScheme.strongest(response.challenges()) ?: return null
        val credential = if (response.code == 407) {
            // Behind a tunnel or without a proxy it is the origin that claims to be one.
            val proxy = timeline.proxy?.takeIf { !url.isHttps } ?: return null
            credential(scheme, true, proxy.hostString, proxy.port, proxyFailures++)
        } else {
            credential(scheme, false, url.host, url.port, originFailures++)
        }
        return credential?.let { Answer(scheme, it) }
    }

    /** Answers a proxy that wants credentials before it opens a tunnel. OkHttp calls this while connecting. */
    fun authorizeTunnel(route: Route?, response: Response): Request? {
        if (response.request.method != "CONNECT") return null
        // OkHttp first offers to authenticate before the proxy has asked.
        if (response.challenges().any { it.scheme.equals("OkHttp-Preemptive", true) }) {
            val known = session.proxies.credential ?: return null
            val value = Credentials.basic(known.username, known.password)
            return response.request.newBuilder().header("Proxy-Authorization", value).build()
        }
        val scheme = AuthScheme.strongest(response.challenges()) ?: return null
        val url = response.request.url
        val target = "${url.host}:${url.port}"
        val proxy = route?.proxy?.httpAddress
        val credential = credential(scheme, true, proxy?.hostString ?: url.host, proxy?.port ?: url.port, tunnelFailures++) ?: return null
        return response.request.newBuilder()
            .header("Proxy-Authorization", scheme.authorize(credential, "CONNECT", target)).build()
    }

    private fun credential(scheme: AuthScheme, byProxy: Boolean, host: String, port: Int, failures: Int): Credential? {
        val space = "$byProxy $host:$port ${scheme.realm}"
        if (failures == 0) session.credentials[space]?.let { return it }
        session.credentials.remove(space)
        if (failures >= MAX_AUTH_ATTEMPTS) return null
        val kind = if (byProxy) HttpAuthChallengeKind.Proxy else scheme.kind
        val challenge = AuthChallenge(0, session.id, kind, host, port, scheme.realm, failures)
        return challenges.ask(challenge, patience(), signal)?.also { session.credentials[space] = it }
    }

    /** Leaves enough of the total limit to finish the request without an answer. */
    private fun patience(): Long {
        if (request.limits.total == 0L) return CHALLENGE_MILLIS
        val left = request.limits.total - TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - startedAt)
        return minOf(CHALLENGE_MILLIS, left / 2)
    }

    companion object {
        private const val CHALLENGE_MILLIS = 30_000L
        private const val MAX_AUTH_ATTEMPTS = 5
        private val redirects = setOf(301, 302, 303, 307, 308)
        private val bodyMethods = setOf("POST", "PUT", "PATCH", "PROPPATCH", "REPORT")
        private val EMPTY = ByteArray(0).toRequestBody()
        private val active = ThreadLocal<Exchange?>()

        /** The exchange whose OkHttp call runs on this thread. */
        fun current(): Exchange? = active.get()

        /** OkHttp decodes gzip unless the caller sent an `Accept-Encoding`, and then drops the headers about it. */
        fun headers(response: Response): List<HttpHeader> = response.headers.map { (name, value) -> HttpHeader(name, value) }
    }
}
