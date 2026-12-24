package io.github.nativeview.http

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.AuthChallenge
import io.github.nativeview.hybrid.HttpAuthChallengeEvent
import io.github.nativeview.hybrid.HttpDirectConstants
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpResponse
import io.github.nativeview.hybrid.HttpResponseHeadEvent
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.HttpStreamChunkEvent
import io.github.nativeview.hybrid.HttpStreamClosedEvent
import io.github.nativeview.hybrid.HttpTransferProgressEvent
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.HttpTransferStateEvent
import io.github.nativeview.hybrid.TransferStateEvent
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Assert.assertEquals
import org.junit.Assert.fail
import org.junit.rules.ExternalResource
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowNetworkCapabilities
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

/** An engine with its own storage and a loopback server that answers through [route]. */
internal class Fixture : ExternalResource() {
    val context: Context get() = ApplicationProvider.getApplicationContext()
    lateinit var engine: PlatformEngine
    lateinit var events: Recorder
    val server = MockWebServer()
    val requests = CopyOnWriteArrayList<RecordedRequest>()
    private val closing = mutableListOf<AutoCloseable>()

    @Volatile
    var route: (RecordedRequest) -> MockResponse = { MockResponse().setBody("ok") }

    override fun before() {
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                requests += request
                return route(request)
            }
        }
        server.start(InetAddress.getByName("127.0.0.1"), 0)
        engine = PlatformEngine(context)
        events = Recorder(engine)
    }

    override fun after() {
        events.close()
        closing.forEach { it.close() }
        server.shutdown()
    }

    fun <T : AutoCloseable> closeLater(resource: T) = resource.also { closing += it }

    fun url(path: String = "/") = server.url(path).toString()

    fun session(edit: HttpSessionConfig.() -> HttpSessionConfig = { this }) = engine.createSession(Session.standardConfig.edit())

    fun get(path: String = "/", session: Long = 0, edit: HttpRequest.() -> HttpRequest = { this }): HttpResponse =
        engine.sendWithSession(session, HttpRequest(url = url(path)).edit())

    fun file(name: String, content: ByteArray? = null) =
        File(context.cacheDir, name).also { file -> content?.let(file::writeBytes) }
}

internal fun assertStatus(expected: ModStatus, call: () -> Unit) {
    try {
        call()
    } catch (e: Throwable) {
        assertEquals(expected, ModStatus.fromCode(statusOf(e)))
        return
    }
    fail("expected $expected")
}

internal fun eventually(what: String = "condition", millis: Long = 10_000, detail: () -> Any = { "" }, check: () -> Boolean) {
    val until = System.nanoTime() + millis * 1_000_000
    while (!check()) {
        if (System.nanoTime() > until) fail("timed out waiting for $what ${detail()}")
        Thread.sleep(5)
    }
}

/** Gives the active network exactly these properties. */
internal fun Context.network(vararg capabilities: Int, transport: Int = NetworkCapabilities.TRANSPORT_WIFI) {
    val connectivity = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    val state = ShadowNetworkCapabilities.newInstance()
    shadowOf(state).addTransportType(transport)
    capabilities.forEach { shadowOf(state).addCapability(it) }
    shadowOf(connectivity).setNetworkCapabilities(connectivity.activeNetwork, state)
}

internal fun List<HttpHeader>.names() = map { it.name.lowercase() }

internal fun payload(size: Int) = ByteArray(size) { (it * 31 + it / 251).toByte() }

/** Collects every event the way the generated client receives them. */
internal class Recorder(engine: PlatformEngine) : AutoCloseable {
    val heads = CopyOnWriteArrayList<HttpResponseHeadEvent>()
    val chunks = CopyOnWriteArrayList<HttpStreamChunkEvent>()
    val closed = CopyOnWriteArrayList<HttpStreamClosedEvent>()
    val states = CopyOnWriteArrayList<TransferStateEvent>()
    val progress = CopyOnWriteArrayList<HttpTransferProgressEvent>()
    val challenges = CopyOnWriteArrayList<AuthChallenge>()

    @Volatile
    var onEvent: (Any) -> Unit = {}

    private val subscription: NvTransport.EventSubscription =
        engine.subscribeEvents(HttpDirectConstants.SERVICE_ID) { id, _, payload ->
            val r = WireCodec.Reader(payload)
            val event: Any = when (id) {
                HttpDirectConstants.EVENT_RESPONSE_HEAD -> HttpResponseHeadEvent.decodeWire(r).also(heads::add)
                HttpDirectConstants.EVENT_STREAM_CHUNK -> HttpStreamChunkEvent.decodeWire(r).also(chunks::add)
                HttpDirectConstants.EVENT_STREAM_CLOSED -> HttpStreamClosedEvent.decodeWire(r).also(closed::add)
                HttpDirectConstants.EVENT_TRANSFER_STATE -> HttpTransferStateEvent.decodeWire(r).event.also(states::add)
                HttpDirectConstants.EVENT_TRANSFER_PROGRESS -> HttpTransferProgressEvent.decodeWire(r).also(progress::add)
                else -> HttpAuthChallengeEvent.decodeWire(r).challenge.also(challenges::add)
            }
            r.requireEnd()
            onEvent(event)
        }

    fun body(stream: Long) = ByteArrayOutputStream().also { out ->
        chunks.filter { it.streamId == stream }.forEach { out.write(it.chunk) }
    }.toByteArray()

    fun received(stream: Long) = chunks.filter { it.streamId == stream }.sumOf { it.chunk.size }

    fun awaitClosed(stream: Long): HttpStreamClosedEvent {
        eventually("stream $stream to close") { closed.any { it.streamId == stream } }
        return closed.single { it.streamId == stream }
    }

    fun statesOf(transfer: String) = states.filter { it.transferId == transfer }.map { it.state }

    fun awaitState(transfer: String, state: HttpTransferState): TransferStateEvent {
        eventually("$transfer to be $state", detail = { states.filter { it.transferId == transfer } }) { state in statesOf(transfer) }
        return states.last { it.transferId == transfer && it.state == state }
    }

    override fun close() = subscription.close()
}

/** A server for what a well-behaved one never does: [handle] owns each accepted connection. */
internal class RawServer(private val handle: (Socket, String) -> Unit) : AutoCloseable {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val url = "http://127.0.0.1:${socket.localPort}/"
    val heads = CopyOnWriteArrayList<String>()

    init {
        thread(isDaemon = true) {
            while (true) {
                val connection = try {
                    socket.accept()
                } catch (_: java.io.IOException) {
                    return@thread
                }
                thread(isDaemon = true) {
                    try {
                        connection.use {
                            val head = readHead(it)
                            heads += head
                            handle(it, head)
                        }
                    } catch (_: java.io.IOException) {
                        // The client went away, which several tests are about.
                    }
                }
            }
        }
    }

    override fun close() = socket.close()

    companion object {
        fun readHead(socket: Socket): String {
            val head = StringBuilder()
            val input = socket.getInputStream()
            while (!head.endsWith("\r\n\r\n")) {
                val next = input.read()
                if (next < 0) break
                head.append(next.toChar())
            }
            return head.toString()
        }

        fun Socket.send(text: String) = getOutputStream().run {
            write(text.toByteArray(Charsets.ISO_8859_1))
            flush()
        }
    }
}

internal fun DirectException.status() = ModStatus.fromCode(statusCode())
