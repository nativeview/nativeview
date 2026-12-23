package io.github.nativeview.http

import io.github.nativeview.hybrid.HttpProtocol
import io.github.nativeview.hybrid.HttpTransactionMetrics
import okhttp3.Call
import okhttp3.Connection
import okhttp3.EventListener
import okhttp3.Handshake
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Proxy
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit

internal fun Protocol?.toSpec(): HttpProtocol = when (this) {
    Protocol.HTTP_1_0 -> HttpProtocol.Http10
    Protocol.HTTP_1_1 -> HttpProtocol.Http11
    Protocol.HTTP_2, Protocol.H2_PRIOR_KNOWLEDGE -> HttpProtocol.Http2
    else -> HttpProtocol.Unknown
}

/**
 * Follows one exchange across its redirects and retries: measures each phase and limits the phases
 * OkHttp does not, which are a silent peer during connection setup and the wait for the head.
 */
internal class Timeline(
    private val signal: StopSignal,
    private val limits: TimeLimits,
    private val connectMillis: Long,
) : EventListener() {
    private val startedAt = System.nanoTime()
    private var phaseAt = 0L
    private var tlsAt = 0L
    private var sendAt = 0L
    private var readAt = 0L
    private var dns = 0L
    private var connect = 0L
    private var tls = 0L
    private var send = 0L
    private var read = 0L
    private var firstByte = 0L
    private var protocol: Protocol? = null
    private var dialed = false
    private var reused = false
    private var proxied = false
    private var requestBytes = 0L
    private var responseBytes = 0L
    private var setupTimer: ScheduledFuture<*>? = null
    private var headTimer: ScheduledFuture<*>? = null

    /** The proxy used by the latest hop, when there was one. */
    var proxy: InetSocketAddress? = null
        private set
    private var remoteAddress: String? = null

    fun beginHop(hasBody: Boolean) {
        dialed = false
        if (!hasBody) limitHead()
    }

    fun close() {
        limitSetup(0)
        headTimer?.cancel(false)
    }

    private fun limitSetup(millis: Long) {
        setupTimer?.cancel(false)
        setupTimer = Timers.expire(signal, millis)
    }

    private fun limitHead() {
        headTimer?.cancel(false)
        headTimer = Timers.expire(signal, limits.head)
    }

    override fun dnsStart(call: Call, domainName: String) {
        phaseAt = System.nanoTime()
        limitSetup(connectMillis)
    }

    override fun dnsEnd(call: Call, domainName: String, inetAddressList: List<java.net.InetAddress>) {
        dns += millisSince(phaseAt)
        limitSetup(0)
    }

    override fun connectStart(call: Call, inetSocketAddress: InetSocketAddress, proxy: Proxy) {
        dialed = true
        phaseAt = System.nanoTime()
        // OkHttp itself limits the TCP handshake; the rest covers a proxy that never answers.
        limitSetup(connectMillis * 2)
    }

    override fun secureConnectStart(call: Call) {
        tlsAt = System.nanoTime()
        limitSetup(connectMillis)
    }

    override fun secureConnectEnd(call: Call, handshake: Handshake?) {
        tls += millisSince(tlsAt)
    }

    override fun connectEnd(call: Call, inetSocketAddress: InetSocketAddress, proxy: Proxy, protocol: Protocol?) {
        val end = if (tlsAt > phaseAt) tlsAt else System.nanoTime()
        connect += TimeUnit.NANOSECONDS.toMillis(end - phaseAt)
        limitSetup(0)
    }

    override fun connectFailed(
        call: Call,
        inetSocketAddress: InetSocketAddress,
        proxy: Proxy,
        protocol: Protocol?,
        ioe: IOException,
    ) = limitSetup(0)

    override fun connectionAcquired(call: Call, connection: Connection) {
        val route = connection.route()
        reused = !dialed
        proxied = route.proxy.type() != Proxy.Type.DIRECT
        proxy = route.proxy.address() as? InetSocketAddress
        remoteAddress = route.socketAddress.address?.hostAddress
    }

    override fun requestHeadersStart(call: Call) {
        sendAt = System.nanoTime()
    }

    override fun requestHeadersEnd(call: Call, request: Request) {
        requestBytes += request.headers.byteCount()
        if (request.body == null) {
            send += millisSince(sendAt)
            limitHead()
        }
    }

    override fun requestBodyEnd(call: Call, byteCount: Long) {
        send += millisSince(sendAt)
        requestBytes += byteCount
        limitHead()
    }

    override fun responseHeadersEnd(call: Call, response: Response) {
        headTimer?.cancel(false)
        if (firstByte == 0L) firstByte = millisSince(startedAt)
        readAt = System.nanoTime()
        protocol = response.protocol
        responseBytes += response.headers.byteCount()
    }

    override fun responseBodyEnd(call: Call, byteCount: Long) {
        read += millisSince(readAt)
        readAt = 0L
        responseBytes += byteCount
    }

    fun metrics(decodedBytes: Long, fromCache: Boolean = false): HttpTransactionMetrics {
        val reading = if (readAt != 0L) millisSince(readAt) else 0L
        return HttpTransactionMetrics(
            dnsMs = dns.toInt(),
            connectMs = connect.toInt(),
            tlsMs = tls.toInt(),
            requestSendMs = send.toInt(),
            ttfbMs = firstByte.toInt(),
            responseReadMs = (read + reading).toInt(),
            totalMs = millisSince(startedAt).toInt(),
            protocol = protocol.toSpec(),
            reusedConnection = reused,
            proxyUsed = proxied,
            fromCache = fromCache,
            requestWireBytes = requestBytes,
            responseWireBytes = responseBytes,
            responseDecodedBytes = decodedBytes,
            remoteIp = remoteAddress,
        )
    }

    private fun millisSince(nanos: Long) = TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - nanos)

    /** Hands each call's events to the timeline attached as its request tag. */
    object Factory : EventListener.Factory {
        override fun create(call: Call): EventListener = call.request().tag(Timeline::class.java) ?: NONE
    }
}
