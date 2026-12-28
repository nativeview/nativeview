package io.github.nativeview.websocket

import io.github.nativeview.hybrid.SocketOptions
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import java.net.URI
import java.net.UnknownHostException
import kotlin.random.Random

/** Uses the caller's OkHttp pool. Received ByteStrings can be sent again without conversion. */
class Connection(
    private val client: OkHttpClient,
    private val options: SocketOptions,
    private val emit: (Event) -> Unit,
) : AutoCloseable {
    sealed interface Event {
        data object Opened : Event
        data class Text(val text: String) : Event
        data class Binary(val data: ByteString) : Event
        data class Reconnecting(val attempt: Int, val delayMs: Long) : Event
        data class Closed(val code: Int, val reason: String) : Event
    }

    // OkHttp uses the returned addresses directly for this handshake.
    private val transport = client.newBuilder().dns(object : okhttp3.Dns {
        override fun lookup(hostname: String): List<java.net.InetAddress> {
            val addresses = client.dns.lookup(hostname)
            if (addresses.isEmpty() || addresses.any {
                    it.isAnyLocalAddress || it.isLinkLocalAddress || it.isSiteLocalAddress ||
                        it.isMulticastAddress || (it.isLoopbackAddress && !options.allowLoopback) ||
                        (it.address.size == 16 && (it.address[0].toInt() and 0xfe) == 0xfc) ||
                        (options.authorization != null && options.url.startsWith("ws://", ignoreCase = true) && !it.isLoopbackAddress)
                }) throw UnknownHostException("Address denied")
            return addresses
        }
    }).followRedirects(false).build()

    private val request: Request = Request.Builder().apply {
        val uri = URI(options.url)
        require(uri.scheme?.lowercase() in setOf("ws", "wss") && uri.host != null &&
            uri.rawUserInfo == null && uri.rawFragment == null)
        if (options.authorization != null && uri.scheme.equals("ws", ignoreCase = true)) {
            require(options.allowLoopback && uri.host.lowercase() in setOf("localhost", "127.0.0.1", "[::1]"))
        }
        options.retry?.let { require(it.initialMs > 0 && it.limitMs >= it.initialMs && it.attempts >= 0) }
        url(options.url)
        options.origin?.let { header("Origin", it) }
        options.authorization?.let { header("Authorization", it) }
    }.build()
    private val scope = CoroutineScope(Dispatchers.IO)
    private var active: WebSocket? = null
    private var retryJob: Job? = null
    private var attempt = 0
    private var closed = false
    private var ready = false

    @Synchronized
    fun start() {
        check(!closed && active == null && retryJob == null)
        active = transport.newWebSocket(request, listener)
    }

    @Synchronized
    fun send(text: String): Boolean = ready && active?.send(text) == true

    @Synchronized
    fun send(bytes: ByteString): Boolean = ready && active?.send(bytes) == true

    override fun close() = close(1000, "")

    fun close(code: Int, reason: String) {
        require((code == 1000 || code in 3000..4999) && reason.toByteArray().size <= 123)
        synchronized(this) {
            if (closed) return
            closed = true
            ready = false
            scope.cancel()
            retryJob = null
            active?.close(code, reason)
            active = null
        }
        emit(Event.Closed(code, reason))
    }

    private fun receive(socket: WebSocket, event: Event) {
        synchronized(this) {
            if (active !== socket || closed) return
            if (event === Event.Opened) ready = true
        }
        emit(event)
    }

    private fun finish(socket: WebSocket, code: Int, reason: String) {
        val event = synchronized(this) {
            if (active !== socket || closed) return
            active = null
            ready = false
            val retry = options.retry
            if (code == 1006 && retry != null && attempt < retry.attempts) {
                val upper = minOf(retry.limitMs.toLong(), retry.initialMs.toLong() shl minOf(attempt, 31))
                val wait = Random.nextLong((upper + 1) / 2, upper + 1)
                attempt++
                retryJob = scope.launch {
                    delay(wait)
                    synchronized(this@Connection) {
                        retryJob = null
                        if (!closed) start()
                    }
                }
                Event.Reconnecting(attempt, wait)
            } else {
                closed = true
                scope.cancel()
                Event.Closed(code, reason)
            }
        }
        emit(event)
    }

    private val listener = object : WebSocketListener() {
        override fun onOpen(webSocket: WebSocket, response: Response) = receive(webSocket, Event.Opened)
        override fun onMessage(webSocket: WebSocket, text: String) = receive(webSocket, Event.Text(text))
        override fun onMessage(webSocket: WebSocket, bytes: ByteString) = receive(webSocket, Event.Binary(bytes))
        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
            webSocket.close(if (code == 1005) 1000 else code, reason)
        }
        override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = finish(webSocket, code, reason)
        override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) =
            finish(webSocket, 1006, "connection lost")
    }
}
