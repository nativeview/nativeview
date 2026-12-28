package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.RawServer.Companion.send
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpCachePolicy
import io.github.nativeview.hybrid.HttpClient
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpStreamChunkEvent
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.takeWhile
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.SocketPolicy
import okio.Buffer
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class StreamsTest {
    @get:Rule
    internal val fixture = Fixture()
    private val events get() = fixture.events

    private fun open(credits: Int, path: String = "/", session: Long = 0, edit: HttpRequest.() -> HttpRequest = { this }) =
        fixture.engine.openStream(session, HttpRequest(url = fixture.url(path)).edit(), credits)

    private fun push(edit: HttpRequest.() -> HttpRequest = { this }) =
        open(1 shl 20) { copy(method = HttpMethod.Post, bodySource = HttpBodySource.Stream).edit() }

    @Test
    fun deliversNoMoreThanWasGranted() {
        val body = payload(300_000)
        fixture.route = { MockResponse().setBody(Buffer().write(body)) }
        val stream = open(1000)
        eventually { events.received(stream) == 1000 }
        Thread.sleep(150)
        assertEquals(1000, events.received(stream))
        assertEquals(200, events.heads.single().head.status)

        fixture.engine.grantReadCredits(stream, 70_000)
        eventually { events.received(stream) == 71_000 }
        Thread.sleep(100)
        assertEquals(71_000, events.received(stream))
        assertTrue(events.closed.isEmpty())

        fixture.engine.grantReadCredits(stream, -1) // u32::MAX
        val closed = events.awaitClosed(stream)
        assertEquals(ModStatus.OK.code, closed.status)
        assertArrayEquals(body, events.body(stream))
        assertEquals(body.size.toLong(), closed.metrics!!.responseDecodedBytes)
        assertEquals(listOf(true), events.chunks.filter { it.eof }.map { it.chunk.isEmpty() })
        // The end may cross a grant or a cancellation on its way, so neither is an error.
        fixture.engine.grantReadCredits(stream, 1)
        fixture.engine.cancelStream(stream)
        for (unknown in listOf(0L, -1L, stream + 1)) {
            assertStatus(ModStatus.NOT_FOUND) { fixture.engine.grantReadCredits(unknown, 1) }
            assertStatus(ModStatus.NOT_FOUND) { fixture.engine.cancelStream(unknown) }
        }
    }

    @Test
    fun aSlowCollectorOfTheClientsFlowReceivesEveryChunk() = runBlocking {
        val body = payload(200_000)
        fixture.route = { MockResponse().setBody(Buffer().write(body)) }
        val received = java.io.ByteArrayOutputStream()
        val streamEnded = CompletableDeferred<Unit>()
        val collector = launch(Dispatchers.Unconfined) {
            HttpClient(fixture.engine).streamChunk.takeWhile { !it.eof }.collect {
                streamEnded.await()
                received.write(it.chunk)
            }
        }
        val stream = open(0)
        repeat(200) {
            fixture.engine.grantReadCredits(stream, 1000)
            eventually { events.received(stream) == (it + 1) * 1000 }
        }
        events.awaitClosed(stream)
        streamEnded.complete(Unit)
        collector.join()
        assertArrayEquals(body, received.toByteArray())
    }

    @Test
    fun aStreamWithoutCreditsOnlyShowsItsHead() {
        val stream = open(0)
        eventually { events.heads.size == 1 }
        Thread.sleep(100)
        assertTrue(events.chunks.isEmpty())
        fixture.engine.cancelStream(stream)
        assertEquals(ModStatus.CANCELLED.code, events.awaitClosed(stream).status)
        assertTrue(events.chunks.isEmpty())
    }

    @Test
    fun theEndNeedsNoCredits() {
        fixture.route = { r ->
            when (r.path) {
                "/none" -> MockResponse().setResponseCode(204)
                "/ten" -> MockResponse().setBody("0123456789")
                "/zipped" -> MockResponse().setHeader("Content-Encoding", "gzip")
                    .setBody(Buffer().also { out -> okio.GzipSink(out).use { it.write(Buffer().writeUtf8("0123456789"), 10) } })
                else -> MockResponse().setBody("")
            }
        }
        fixture.get("/empty") { copy(cachePolicyOverride = HttpCachePolicy.ReloadIgnoringCache) }
        for ((path, credits) in listOf("/none" to 0, "/empty" to 0, "/ten" to 10, "/zipped" to 10)) {
            val stream = open(credits, path)
            assertEquals(path, ModStatus.OK.code, events.awaitClosed(stream).status)
            assertEquals(credits, events.received(stream))
            assertTrue(events.chunks.last { it.streamId == stream }.eof)
        }
        val head = open(0, "/ten") { copy(method = HttpMethod.Head) }
        assertEquals(ModStatus.OK.code, events.awaitClosed(head).status)
    }

    @Test
    fun aBrokenBodyNeverLooksComplete() {
        val lengths = fixture.closeLater(RawServer { socket, _ ->
            socket.send("HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nonly this")
        })
        val chunked = fixture.closeLater(RawServer { socket, _ ->
            socket.send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\nonly this\r\n")
        })
        for (server in listOf(lengths, chunked)) {
            val stream = open(1000) { copy(url = server.url) }
            assertEquals(ModStatus.IO_ERROR.code, events.awaitClosed(stream).status)
            assertEquals("only this", events.body(stream).decodeToString())
            assertTrue(events.chunks.none { it.eof })
        }
        assertStatus(ModStatus.IO_ERROR) { fixture.get { copy(url = lengths.url) } }
    }

    @Test
    fun anOpenStreamMayStaySilentButItsHeadMayNot() {
        val silent = fixture.closeLater(RawServer { socket, head ->
            if (head.startsWith("GET /late")) Thread.sleep(3000)
            socket.send("HTTP/1.1 200 OK\r\n\r\n")
            Thread.sleep(900)
            socket.send("data")
        })
        val limits = TimeLimits(total = 0, head = 400, idle = 0)
        assertEquals("data", exchange(silent.url, limits) { it.body!!.source().readUtf8() })
        assertStatus(ModStatus.IO_ERROR) { exchange(silent.url + "late", limits) { } }

        val limited = open(100) { copy(url = silent.url, readTimeoutMs = 200) }
        assertEquals(ModStatus.IO_ERROR.code, events.awaitClosed(limited).status)
        val total = open(100) { copy(url = silent.url, timeoutMs = 300) }
        assertEquals(ModStatus.IO_ERROR.code, events.awaitClosed(total).status)
    }

    @Test
    fun readTimeoutPausesWhileStreamHasZeroCreditsAndResumesOnGrant() {
        val releaseMid = CountDownLatch(1)
        val releaseStart = CountDownLatch(1)
        val silentGate = CountDownLatch(1)
        val server = fixture.closeLater(RawServer { socket, head ->
            when {
                head.startsWith("GET /mid ") -> {
                    socket.send("HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\ndata")
                    releaseMid.await(10, TimeUnit.SECONDS)
                    socket.send("more")
                }
                head.startsWith("GET /start ") -> {
                    socket.send("HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n")
                    releaseStart.await(10, TimeUnit.SECONDS)
                    socket.send("body")
                }
                else -> {
                    socket.send("HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n")
                    silentGate.await(10, TimeUnit.SECONDS)
                }
            }
        })

        // 1. Mid-stream pause at 0 credits well past readTimeoutMs must not time out.
        val pausedMid = open(4) { copy(url = server.url + "mid", readTimeoutMs = 150) }
        eventually { events.received(pausedMid) == 4 }
        // A zero-byte grant must not falsely arm the read timeout.
        fixture.engine.grantReadCredits(pausedMid, 0)
        Thread.sleep(400)
        assertTrue("paused mid-stream must stay open", events.closed.none { it.streamId == pausedMid })
        fixture.engine.grantReadCredits(pausedMid, 4)
        releaseMid.countDown()
        assertEquals(ModStatus.OK.code, events.awaitClosed(pausedMid).status)
        assertEquals("datamore", events.body(pausedMid).decodeToString())

        // 2. Initial 0-credit pause well past readTimeoutMs must not time out.
        val pausedStart = open(0) { copy(url = server.url + "start", readTimeoutMs = 150) }
        eventually { events.heads.any { it.streamId == pausedStart } }
        Thread.sleep(400)
        assertTrue("paused 0-credit stream must stay open", events.closed.none { it.streamId == pausedStart })
        fixture.engine.grantReadCredits(pausedStart, 4)
        releaseStart.countDown()
        assertEquals(ModStatus.OK.code, events.awaitClosed(pausedStart).status)
        assertEquals("body", events.body(pausedStart).decodeToString())

        // 3. Resuming credits against a silent peer arms readTimeoutMs and fires promptly;
        //    extra grants while waiting must not reset the armed timer.
        val resumesToSilence = open(0) { copy(url = server.url + "silent", readTimeoutMs = 150) }
        eventually { events.heads.any { it.streamId == resumesToSilence } }
        Thread.sleep(350)
        assertTrue("still paused before first grant", events.closed.none { it.streamId == resumesToSilence })
        fixture.engine.grantReadCredits(resumesToSilence, 4)
        Thread.sleep(60)
        fixture.engine.grantReadCredits(resumesToSilence, 4)
        assertEquals(ModStatus.IO_ERROR.code, events.awaitClosed(resumesToSilence).status)
        silentGate.countDown()
        eventually { Timers.pending == 0 }
    }

    @Test
    fun theHeadLimitExcludesTheConnection() {
        val signal = StopSignal()
        val timeline = Timeline(signal, TimeLimits(total = 0, head = 100, idle = 0), connectMillis = 10_000)
        val call = okhttp3.OkHttpClient().newCall(okhttp3.Request.Builder().url(fixture.url()).build())
        timeline.beginHop()
        Thread.sleep(300)
        assertEquals("a slow connection is not a slow answer", null, signal.cause)
        timeline.requestHeadersStart(call)
        timeline.requestHeadersEnd(call, call.request())
        eventually { signal.cause == StopCause.TimedOut }
        timeline.close()
    }

    @Test
    fun theHeadLimitOfAPushedBodyStartsAtItsEnd() {
        val server = fixture.closeLater(RawServer { socket, _ ->
            val input = socket.getInputStream()
            val body = StringBuilder()
            while (!body.endsWith("0\r\n\r\n")) body.append(input.read().toChar())
            if ("answer" in body) socket.send("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n") else Thread.sleep(3000)
        })
        for ((text, status) in listOf("answer" to null, "silence" to ModStatus.IO_ERROR)) {
            val signal = StopSignal()
            val upload = UploadChannel(signal).also { signal.onStop(it::close) }
            Timers.expire(signal, 0)
            kotlin.concurrent.thread {
                Thread.sleep(700)
                upload.write(text.toByteArray(), true) {}
            }
            val run = { exchange(server.url, TimeLimits(total = 0, head = 400, idle = 0), signal, upload) { } }
            if (status == null) run() else assertStatus(status) { run() }
        }
    }

    private fun <T> exchange(
        url: String,
        limits: TimeLimits,
        signal: StopSignal = StopSignal(),
        body: UploadChannel? = null,
        consume: (okhttp3.Response) -> T,
    ): T {
        val session = Session(7, Session.standardConfig, fixture.context)
        val target = RequestRules.url(url, session.config.schemePolicy)
        val request = Outgoing(target, if (body == null) "GET" else "POST", emptyList(), body, null, limits, session.gate)
        return Exchange(session, Challenges({ false }, {}), request, signal).run(consume)
    }

    @Test
    fun pushesChunksInOrder() {
        val stream = push()
        val expected = StringBuilder()
        val done = CountDownLatch(500)
        for (i in 0 until 500) {
            val chunk = "$i,".repeat(200)
            expected.append(chunk)
            fixture.engine.writeStreamChunk(stream, chunk.toByteArray(), i == 499) {
                assertEquals(ModStatus.OK.code, it)
                done.countDown()
            }
        }
        assertTrue(done.await(10, TimeUnit.SECONDS))
        assertEquals(ModStatus.OK.code, events.awaitClosed(stream).status)
        assertEquals(expected.toString(), fixture.requests.single().body.readUtf8())
        assertEquals("chunked", fixture.requests.single().getHeader("Transfer-Encoding"))
    }

    @Test
    fun aSlowServerHoldsProducersBack() {
        val proceed = CountDownLatch(1)
        val server = fixture.closeLater(RawServer { socket, _ ->
            proceed.await()
            val input = socket.getInputStream()
            var tail = ""
            val buffer = ByteArray(65536)
            while (!tail.endsWith("0\r\n\r\n")) {
                val count = input.read(buffer)
                if (count < 0) return@RawServer
                tail = (tail + String(buffer, 0, count, Charsets.ISO_8859_1)).takeLast(5)
            }
            socket.send("HTTP/1.1 204 No Content\r\n\r\n")
        })
        val stream = push { copy(url = server.url) }
        val accepted = CopyOnWriteArrayList<Int>()
        repeat(400) { i -> fixture.engine.writeStreamChunk(stream, ByteArray(65536), i == 399) { accepted += i } }
        Thread.sleep(500)
        assertTrue("accepted ${accepted.size} of 400", accepted.size < 300)
        proceed.countDown()
        eventually { accepted.size == 400 }
        assertEquals(accepted.sorted(), accepted.toList())
        assertEquals(ModStatus.OK.code, events.awaitClosed(stream).status)
    }

    @Test
    fun rejectsWritesThatCannotBeSent() {
        fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
        assertStatus(ModStatus.NOT_FOUND) { fixture.engine.writeStreamChunk(99, ByteArray(1), false) }
        val plain = open(1)
        assertStatus(ModStatus.INVALID_ARG) { fixture.engine.writeStreamChunk(plain, ByteArray(1), false) }
        val stream = push()
        fixture.engine.writeStreamChunk(stream, ByteArray(1), true)
        assertStatus(ModStatus.INVALID_ARG) { fixture.engine.writeStreamChunk(stream, ByteArray(1), false) }
        fixture.engine.cancelStream(stream)
        fixture.engine.cancelStream(plain)
        events.awaitClosed(stream)
        events.awaitClosed(plain)
    }

    @Test
    fun cancellingReleasesWaitingProducers() {
        val server = fixture.closeLater(RawServer { _, _ -> Thread.sleep(10_000) })
        val stream = push { copy(url = server.url) }
        val statuses = CopyOnWriteArrayList<Int>()
        repeat(300) { fixture.engine.writeStreamChunk(stream, ByteArray(65536), false) { statuses += it } }
        fixture.engine.cancelStream(stream)
        eventually { statuses.size == 300 }
        assertEquals(ModStatus.CANCELLED.code, statuses.last())
        assertEquals(ModStatus.CANCELLED.code, events.awaitClosed(stream).status)
    }

    @Test
    fun aPushedBodyIsNeverReplayed() {
        fixture.route = { MockResponse().setResponseCode(307).setHeader("Location", "/again") }
        val stream = push { copy(followRedirects = true) }
        fixture.engine.writeStreamChunk(stream, "once".toByteArray(), true)
        assertEquals(ModStatus.INVALID_ARG.code, events.awaitClosed(stream).status)
        assertEquals(1, fixture.requests.size)

        fixture.route = { r -> if (r.path == "/") MockResponse().setResponseCode(303).setHeader("Location", "/see") else MockResponse().setBody(r.method!!) }
        val other = push { copy(followRedirects = true) }
        fixture.engine.writeStreamChunk(other, "once".toByteArray(), true)
        assertEquals(ModStatus.OK.code, events.awaitClosed(other).status)
        assertEquals("GET", events.body(other).decodeToString())
    }

    @Test
    fun closingTheSessionEndsItsStreams() {
        fixture.route = { MockResponse().setBody("x".repeat(100)) }
        val session = fixture.session()
        val streams = List(5) { open(10, session = session) }
        val survivor = open(10)
        eventually { events.heads.size == 6 }
        fixture.engine.closeSession(session)
        streams.forEach { assertEquals(ModStatus.CANCELLED.code, events.awaitClosed(it).status) }
        assertStatus(ModStatus.NOT_FOUND) { open(1, session = session) }
        assertFalse(events.closed.any { it.streamId == survivor })
        fixture.engine.grantReadCredits(survivor, 1000)
        assertEquals(ModStatus.OK.code, events.awaitClosed(survivor).status)
    }

    @Test
    fun eventsMayCallBackIntoTheEngine() {
        val body = payload(50_000)
        fixture.route = { MockResponse().setBody(Buffer().write(body)) }
        events.onEvent = { event ->
            if (event is HttpStreamChunkEvent && !event.eof) {
                fixture.engine.grantReadCredits(event.streamId, event.chunk.size)
                fixture.engine.listTransfers(0)
            }
        }
        val stream = open(512)
        assertEquals(ModStatus.OK.code, events.awaitClosed(stream).status)
        assertArrayEquals(body, events.body(stream))

        events.onEvent = { event -> if (event is HttpStreamChunkEvent) fixture.engine.cancelStream(event.streamId) }
        assertEquals(ModStatus.CANCELLED.code, events.awaitClosed(open(512)).status)
    }

    @Test
    fun limitsTotalOutputAndOpenStreams() {
        fixture.route = { MockResponse().setBody("0123456789") }
        assertEquals(ModStatus.OK.code, events.awaitClosed(open(100) { copy(maxResponseBytes = 10) }).status)
        assertEquals(ModStatus.IO_ERROR.code, events.awaitClosed(open(100) { copy(maxResponseBytes = 9) }).status)
        // Credits for exactly the limit must not leave the stream waiting for more of them.
        val exact = open(9) { copy(maxResponseBytes = 9) }
        assertEquals(ModStatus.IO_ERROR.code, events.awaitClosed(exact).status)
        assertEquals(9, events.received(exact))
        val open = List(Workers.MAX_REQUESTS) { open(0) }
        assertStatus(ModStatus.IO_ERROR) { open(0) }
        open.forEach { fixture.engine.cancelStream(it) }
        open.forEach { events.awaitClosed(it) }
        assertEquals(ModStatus.OK.code, events.awaitClosed(open(PlatformEngine.DEFAULT_STREAM_READ_CREDITS)).status)
    }

    @Test
    fun findsStoredVariantsByEveryHeaderThatWouldBeSent() {
        fixture.route = { MockResponse().setHeader("Cache-Control", "max-age=60").setHeader("Vary", "Accept-Encoding, Cookie").setBody("stored") }
        fixture.engine.setCookie(0, fixture.url(), io.github.nativeview.hybrid.HttpCookie(name = "a", value = "1"))
        fixture.get()
        val stored = open(100) { copy(cachePolicyOverride = HttpCachePolicy.ReturnCacheDontLoad) }
        assertEquals(ModStatus.OK.code, events.awaitClosed(stored).status)
        assertEquals("stored", events.body(stored).decodeToString())
        assertEquals(1, fixture.requests.size)
    }

    @Test
    fun honorsCacheOnlyPolicies() {
        fixture.route = { MockResponse().setHeader("Cache-Control", "max-age=60").setBody("stored") }
        val missing = open(100) { copy(cachePolicyOverride = HttpCachePolicy.ReturnCacheDontLoad) }
        assertEquals(ModStatus.UNSUPPORTED.code, events.awaitClosed(missing).status)
        assertEquals(0, fixture.requests.size)
        fixture.get()
        val stored = open(3) { copy(cachePolicyOverride = HttpCachePolicy.ReturnCacheDontLoad) }
        eventually { events.received(stored) == 3 }
        fixture.engine.grantReadCredits(stored, 100)
        assertTrue(events.awaitClosed(stored).metrics!!.fromCache)
        assertEquals("stored", events.body(stored).decodeToString())
        assertEquals(1, fixture.requests.size)
    }
}
