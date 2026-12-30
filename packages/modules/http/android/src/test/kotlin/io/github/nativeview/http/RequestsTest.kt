package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.RawServer.Companion.send
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpClient
import io.github.nativeview.hybrid.HttpEngine
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpMultipartPart
import io.github.nativeview.hybrid.HttpMultipartSource
import io.github.nativeview.hybrid.HttpProtocol
import io.github.nativeview.hybrid.HttpRedirectPolicy
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpSchemePolicy
import io.github.nativeview.hybrid.HttpSsrfPolicy
import io.github.nativeview.hybrid.HttpTracePropagation
import io.github.nativeview.hybrid.NvHttpPolicy
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.SocketPolicy
import okio.Buffer
import okio.ByteString.Companion.toByteString
import okio.GzipSink
import okio.buffer
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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
class RequestsTest {
    @get:Rule
    internal val fixture = Fixture()

    @Test
    fun returnsStatusHeadersBodyAndMetrics() {
        fixture.route = { MockResponse().setResponseCode(201).setHeader("X-Test", "yes").setBody("hello") }
        val response = fixture.get("/a?b=c#fragment")
        assertEquals(201, response.status)
        assertEquals("hello", response.body.decodeToString())
        assertEquals("yes", response.headers.value("x-test"))
        assertEquals(fixture.url("/a?b=c"), response.finalUrl)
        assertEquals(HttpProtocol.Http11, response.protocol)
        val metrics = checkNotNull(response.metrics)
        assertFalse(metrics.reusedConnection)
        assertFalse(metrics.fromCache)
        assertEquals("127.0.0.1", metrics.remoteIp)
        assertEquals(5L, metrics.responseDecodedBytes)
        assertTrue(metrics.responseWireBytes > 5)
        assertTrue(checkNotNull(fixture.get().metrics).reusedConnection)
    }

    @Test
    fun sendsCustomMethodsAndRejectsInvalidOnes() {
        fixture.get { copy(customMethod = "PROPFIND", body = "<x/>".toByteArray()) }
        assertEquals("PROPFIND", fixture.requests.single().method)
        assertStatus(ModStatus.INVALID_ARG) { fixture.get { copy(customMethod = "BAD METHOD") } }
        assertStatus(ModStatus.INVALID_ARG) { fixture.get { copy(customMethod = "") } }
    }

    @Test
    fun rejectsInvalidInput() {
        val header = { name: String, value: String -> fixture.get { copy(headers = listOf(HttpHeader(name, value))) } }
        assertStatus(ModStatus.INVALID_ARG) { header("X-A", "a\r\nX-B: b") }
        assertStatus(ModStatus.INVALID_ARG) { header("X A", "a") }
        assertStatus(ModStatus.INVALID_ARG) { fixture.get { copy(url = "") } }
        assertStatus(ModStatus.INVALID_ARG) { fixture.get { copy(url = "http://user:pw@127.0.0.1/") } }
        assertStatus(ModStatus.INVALID_ARG) { fixture.get { copy(url = url + "a".repeat(NvHttpPolicy.MAX_URL_BYTES)) } }
        assertStatus(ModStatus.PERMISSION_DENIED) { fixture.get { copy(url = "file:///etc/hosts") } }
        assertStatus(ModStatus.INVALID_ARG) {
            fixture.get { copy(method = HttpMethod.Post, body = byteArrayOf(1), bodySource = HttpBodySource.Empty) }
        }
        assertStatus(ModStatus.INVALID_ARG) { fixture.get { copy(method = HttpMethod.Post, bodySource = HttpBodySource.Stream) } }
        assertStatus(ModStatus.NOT_FOUND) { fixture.get(session = 99) }
        assertEquals(0, fixture.requests.size)
    }

    @Test
    fun streamsFileSlices() {
        val file = fixture.file("slice", payload(200_000))
        fixture.get { copy(method = HttpMethod.Put, bodySource = HttpBodySource.File(file.path, 1000, 150_000)) }
        assertArrayEquals(payload(200_000).copyOfRange(1000, 151_000), fixture.requests.single().body.readByteArray())
        for ((offset, length) in listOf(200_001L to null, 0L to 200_001L, -1L to null)) {
            assertStatus(ModStatus.INVALID_ARG) {
                fixture.get { copy(method = HttpMethod.Put, bodySource = HttpBodySource.File(file.path, offset, length)) }
            }
        }
        assertStatus(ModStatus.IO_ERROR) {
            fixture.get { copy(method = HttpMethod.Put, bodySource = HttpBodySource.File("/does/not/exist", 0, null)) }
        }
    }

    @Test
    fun assemblesMultipartFromMemoryAndDisk() {
        val file = fixture.file("part", "from disk".toByteArray())
        val parts = listOf(
            HttpMultipartPart(name = "a\"b", source = HttpMultipartSource.Bytes("text".toByteArray())),
            HttpMultipartPart(
                name = "file",
                filename = "grüße.txt",
                contentType = "text/plain",
                headers = listOf(HttpHeader("X-Part", "1")),
                source = HttpMultipartSource.File(file.path, 5, null),
            ),
        )
        fixture.get { copy(method = HttpMethod.Post, bodySource = HttpBodySource.Multipart("edge", parts)) }
        val request = fixture.requests.single()
        assertEquals("multipart/form-data; boundary=edge", request.getHeader("Content-Type"))
        val body = request.body.readUtf8()
        assertEquals(request.getHeader("Content-Length")!!.toLong(), request.bodySize)
        assertTrue(body, body.contains("form-data; name=\"a%22b\"\r\n"))
        assertTrue(body, body.contains("filename=\"grüße.txt\"") && body.contains("X-Part: 1") && body.contains("\r\n\r\ndisk\r\n--edge--"))
        assertStatus(ModStatus.INVALID_ARG) {
            fixture.get { copy(method = HttpMethod.Post, bodySource = HttpBodySource.Multipart(null, emptyList())) }
        }
        for (boundary in listOf("", "a\"b", "a\r\nX: y", "ä", "x".repeat(71))) {
            assertStatus(ModStatus.INVALID_ARG) {
                fixture.get { copy(method = HttpMethod.Post, bodySource = HttpBodySource.Multipart(boundary, parts)) }
            }
        }
    }

    @Test
    fun limitsTheResponseSize() {
        fixture.route = { MockResponse().setBody("0123456789") }
        assertEquals(10, fixture.get { copy(maxResponseBytes = 10) }.body.size)
        assertStatus(ModStatus.IO_ERROR) { fixture.get { copy(maxResponseBytes = 9) } }
    }

    @Test
    fun decodesGzipUnlessTheCallerAskedForAnEncoding() {
        val zipped = Buffer().also { out -> GzipSink(out).buffer().use { it.writeUtf8("plain") } }.readByteString()
        fixture.route = { request ->
            val answer = MockResponse().setHeader("Content-Encoding", "gzip")
            if (request.method == "HEAD") answer else answer.setBody(Buffer().write(zipped))
        }
        val decoded = fixture.get()
        assertEquals("plain", decoded.body.decodeToString())
        assertNull(decoded.headers.value("Content-Encoding"))
        val asked: HttpRequest.() -> HttpRequest = { copy(headers = listOf(HttpHeader("accept-encoding", "gzip, deflate"))) }
        val raw = fixture.get(edit = asked)
        assertEquals(zipped, raw.body.toByteString())
        assertEquals("gzip", raw.headers.value("Content-Encoding"))
        for (edit in listOf(asked, { this })) assertEquals(0, fixture.get { edit().copy(method = HttpMethod.Head) }.body.size)
    }

    @Test
    fun stripsOriginBoundHeadersAcrossOriginsOnly() {
        val other = MockWebServer()
        fixture.closeLater(AutoCloseable { other.shutdown() })
        other.enqueue(MockResponse().setBody("there"))
        val bound = listOf(
            "Authorization", "Proxy-Authorization", "Cookie", "Range", "If-Range", "If-None-Match", "If-Modified-Since",
            "If-Match", "If-Unmodified-Since",
        )
        fixture.route = { request ->
            when (request.path) {
                "/away" -> MockResponse().setResponseCode(302).setHeader("Location", other.url("/target"))
                "/home" -> MockResponse().setResponseCode(302).setHeader("Location", "/target")
                else -> MockResponse().setBody("here")
            }
        }
        val headers = bound.map { HttpHeader(it, "secret") } + HttpHeader("X-Kept", "yes")
        assertEquals("here", fixture.get("/home") { copy(headers = headers, followRedirects = true) }.body.decodeToString())
        // Without a proxy nobody may see its credentials.
        assertEquals(bound - "Proxy-Authorization", bound.filter { fixture.requests.last().getHeader(it) == "secret" })

        val response = fixture.get("/away") { copy(headers = headers, followRedirects = true) }
        assertEquals("there", response.body.decodeToString())
        assertEquals(other.url("/target").toString(), response.finalUrl)
        val target = other.takeRequest()
        assertEquals(emptyList<String>(), bound.filter { target.getHeader(it) != null })
        assertEquals("yes", target.getHeader("X-Kept"))
    }

    @Test
    fun followsRedirectRules() {
        fixture.route = { request ->
            val code = request.requestUrl!!.queryParameter("code")
            if (code == null) MockResponse().setBody(request.method!!) else {
                MockResponse().setResponseCode(code.toInt()).setHeader("Location", "/target")
            }
        }
        fun post(code: Int, edit: HttpRequest.() -> HttpRequest = { this }) = fixture.get("/?code=$code") {
            copy(method = HttpMethod.Post, body = "data".toByteArray(), followRedirects = true).edit()
        }
        // They describe the body, so they go and stay with it.
        val entity = listOf("Content-Type", "Content-Encoding", "Content-Language", "Content-Location")
        val headers = (entity + "X-Kept").map { HttpHeader(it, "v") }
        fun sent() = (entity + "X-Kept").filter { fixture.requests.last().getHeader(it) == "v" }
        for (code in listOf(301, 302, 303)) {
            assertEquals("GET", post(code) { copy(headers = headers) }.body.decodeToString())
            assertEquals(0L, fixture.requests.last().bodySize)
            assertEquals(listOf("X-Kept"), sent())
            assertNull(fixture.requests.last().getHeader("Content-Length"))
        }
        for (code in listOf(307, 308)) {
            assertEquals("POST", post(code) { copy(headers = headers) }.body.decodeToString())
            assertEquals("data", fixture.requests.last().body.readUtf8())
            assertEquals(entity + "X-Kept", sent())
        }
        assertEquals(302, post(302) { copy(redirectPolicyOverride = HttpRedirectPolicy.Manual) }.status)
        assertEquals(302, post(302) { copy(followRedirects = false) }.status)
        assertEquals(302, fixture.get("/?code=302", fixture.session { copy(redirectPolicy = HttpRedirectPolicy.Manual) }) { copy(followRedirects = true) }.status)
        assertStatus(ModStatus.IO_ERROR) { post(302) { copy(redirectPolicyOverride = HttpRedirectPolicy.Follow(0)) } }
    }

    @Test
    fun endsRedirectLoopsAndRejectsOtherSchemes() {
        fixture.route = { request ->
            val redirect = MockResponse().setResponseCode(302)
            if (request.path == "/none") redirect else redirect.setHeader("Location", if (request.path == "/file") "file:///etc/hosts" else "/loop")
        }
        assertStatus(ModStatus.IO_ERROR) { fixture.get("/loop") { copy(followRedirects = true) } }
        assertEquals(NvHttpPolicy.MAX_REDIRECTS + 1, fixture.requests.size)
        assertStatus(ModStatus.PERMISSION_DENIED) { fixture.get("/file") { copy(followRedirects = true) } }
        assertStatus(ModStatus.CODEC) { fixture.get("/none") { copy(followRedirects = true) } }
    }

    @Test
    fun enforcesTheSchemePolicy() {
        val secureOnly = fixture.session { copy(schemePolicy = HttpSchemePolicy.HttpsOnly) }
        assertStatus(ModStatus.PERMISSION_DENIED) { fixture.get(session = secureOnly) }
        val loopback = fixture.session { copy(schemePolicy = HttpSchemePolicy.HttpsOrLoopbackHttp) }
        assertEquals(200, fixture.get(session = loopback).status)
        assertStatus(ModStatus.PERMISSION_DENIED) { fixture.get(session = loopback) { copy(url = "http://example.com/") } }
        assertStatus(ModStatus.PERMISSION_DENIED) { fixture.get(session = loopback) { copy(url = "http://127.example.com/") } }
        fixture.route = { MockResponse().setResponseCode(302).setHeader("Location", "http://example.com/") }
        assertStatus(ModStatus.PERMISSION_DENIED) { fixture.get(session = loopback) { copy(followRedirects = true) } }
    }

    @Test
    fun completesHeadersFromTheSession() {
        val session = fixture.session {
            copy(
                defaultHeaders = listOf(HttpHeader("X-Default", "a"), HttpHeader("X-Both", "session")),
                userAgent = "Agent/1",
                tracePropagation = HttpTracePropagation.W3cTraceContext,
            )
        }
        fixture.get(session = session) { copy(headers = listOf(HttpHeader("x-both", "request"))) }
        val request = fixture.requests.last()
        assertEquals("a", request.getHeader("X-Default"))
        assertEquals(listOf("request"), request.headers.values("X-Both"))
        assertEquals("Agent/1", request.getHeader("User-Agent"))
        assertTrue(Regex("00-[0-9a-f]{32}-[0-9a-f]{16}-01").matches(request.getHeader("traceparent")!!))
        fixture.get(session = session) { copy(headers = listOf(HttpHeader("Traceparent", "own"))) }
        assertEquals(listOf("own"), fixture.requests.last().headers.values("traceparent"))
    }

    @Test
    fun refusesWhatItCannotEnforce() {
        assertStatus(ModStatus.UNSUPPORTED) { fixture.session { copy(engine = HttpEngine.HardenedRust) } }
        for (policy in listOf(HttpSsrfPolicy.BlockNonGlobal, HttpSsrfPolicy.BlockPrivate, HttpSsrfPolicy.AllowLoopback)) {
            assertStatus(ModStatus.UNSUPPORTED) { fixture.session { copy(ssrfPolicy = policy) } }
        }
    }

    @Test
    fun appliesTheDocumentedLimits() {
        val standard = NvHttpPolicy.DEFAULT_TIMEOUT_MS.toLong()
        assertEquals(TimeLimits(total = standard, idle = 0), TimeLimits.buffered(HttpRequest()))
        assertEquals(TimeLimits(total = 0, head = standard, idle = 0), TimeLimits.stream(HttpRequest()))
        assertEquals(TimeLimits(total = 5, idle = 0), TimeLimits.stream(HttpRequest(timeoutMs = 5)))
        assertEquals(TimeLimits(total = 0, idle = 7), TimeLimits.stream(HttpRequest(readTimeoutMs = 7)))
        assertEquals(TimeLimits(total = 0, idle = NvHttpPolicy.TRANSFER_IDLE_TIMEOUT_MS.toLong()), TimeLimits.transfer(0))
        assertEquals(0xFFFF_FFFFL, TimeLimits.buffered(HttpRequest(timeoutMs = -1)).total)
    }

    @Test
    fun theTotalLimitCoversASlowlyTricklingBody() {
        fixture.route = { MockResponse().setBody("x".repeat(100)).throttleBody(1, 50, TimeUnit.MILLISECONDS) }
        val started = System.nanoTime()
        assertStatus(ModStatus.IO_ERROR) { fixture.get { copy(timeoutMs = 400) } }
        assertTrue((System.nanoTime() - started) / 1_000_000 in 350..3000)
    }

    @Test
    fun theReadLimitCoversEachWait() {
        fixture.route = { MockResponse().setBody("x".repeat(10)).throttleBody(1, 100, TimeUnit.MILLISECONDS) }
        assertEquals(10, fixture.get { copy(readTimeoutMs = 600) }.body.size)
        fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
        assertStatus(ModStatus.IO_ERROR) { fixture.get { copy(readTimeoutMs = 200) } }
    }

    @Test
    fun aCancelBeatsATimeoutThatFiresMeanwhile() {
        val signal = StopSignal()
        signal.raise(StopCause.TimedOut)
        signal.raise(StopCause.Cancelled)
        signal.raise(StopCause.TimedOut)
        assertEquals(StopCause.Cancelled, signal.cause)
        fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
        repeat(20) {
            val statuses = CopyOnWriteArrayList<Int>()
            val call = fixture.engine.send(0, HttpRequest(url = fixture.url(), timeoutMs = 20)) { status, _ -> statuses += status }
            Thread.sleep(15)
            call.stop()
            eventually { statuses.isNotEmpty() }
            assertTrue(statuses.single() in setOf(ModStatus.CANCELLED.code, ModStatus.IO_ERROR.code))
            if (call.cause == StopCause.Cancelled) assertEquals(ModStatus.CANCELLED.code, statuses.single())
        }
    }

    @Test
    fun queuedRequestsCanBeCancelledAndTimeOut() {
        fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
        val done = CountDownLatch(Workers.MAX_REQUESTS)
        val busy = List(Workers.MAX_REQUESTS) {
            fixture.engine.send(0, HttpRequest(url = fixture.url(), timeoutMs = 30_000)) { _, _ -> done.countDown() }
        }
        val statuses = CopyOnWriteArrayList<Int>()
        fixture.engine.send(0, HttpRequest(url = fixture.url())) { status, _ -> statuses += status }.stop()
        assertEquals(listOf(ModStatus.CANCELLED.code), statuses)
        fixture.engine.send(0, HttpRequest(url = fixture.url(), timeoutMs = 50)) { status, _ -> statuses += status }
        eventually { statuses.size == 2 }
        assertEquals(ModStatus.IO_ERROR.code, statuses[1])
        busy.forEach { it.stop() }
        assertTrue(done.await(10, TimeUnit.SECONDS))
    }

    @Test
    fun aQueuedRequestLeavesNoTimerAndBlocksNoOther() {
        val release = CountDownLatch(1)
        repeat(Workers.MAX_REQUESTS) { Workers.requests.execute { release.await() } }
        try {
            val before = Timers.pending
            fixture.engine.send(0, HttpRequest(url = fixture.url(), timeoutMs = 600_000)) { _, _ -> }.stop()
            assertEquals(before, Timers.pending)

            // A caller that blocks in its callback only holds up itself.
            fixture.engine.send(0, HttpRequest(url = fixture.url(), timeoutMs = 50)) { _, _ -> release.await() }
            val other = CountDownLatch(1)
            fixture.engine.send(0, HttpRequest(url = fixture.url(), timeoutMs = 200)) { _, _ -> other.countDown() }
            assertTrue(other.await(5, TimeUnit.SECONDS))
        } finally {
            release.countDown()
        }
    }

    @Test
    fun doesNotRepeatAPostAfterALostConnection() {
        val server = fixture.closeLater(RawServer { socket, head ->
            socket.getInputStream().read()
            if (!head.startsWith("POST")) socket.send("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
        })
        assertStatus(ModStatus.IO_ERROR) {
            fixture.get { copy(url = server.url, method = HttpMethod.Post, body = byteArrayOf(1)) }
        }
        assertEquals(1, server.heads.size)
    }

    @Test
    fun closingASessionEndsItsRequests() {
        assertStatus(ModStatus.INVALID_ARG) { fixture.engine.closeSession(0) }
        assertEquals(200, fixture.get().status)
        assertStatus(ModStatus.NOT_FOUND) { fixture.engine.closeSession(42) }

        fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
        val session = fixture.session()
        val other = CopyOnWriteArrayList<Int>()
        val survivor = fixture.engine.send(0, HttpRequest(url = fixture.url())) { status, _ -> other += status }
        val statuses = CopyOnWriteArrayList<Int>()
        fixture.engine.send(session, HttpRequest(url = fixture.url())) { status, _ -> statuses += status }
        eventually { fixture.requests.size == 3 }
        fixture.engine.closeSession(session)
        eventually { statuses.isNotEmpty() }
        assertEquals(listOf(ModStatus.CANCELLED.code), statuses)
        assertStatus(ModStatus.NOT_FOUND) { fixture.get(session = session) }
        assertTrue(other.isEmpty())
        survivor.stop()
    }

    @Test
    fun aClosingSessionTakesNoNewWork() {
        repeat(30) {
            fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
            val session = fixture.session()
            val started = java.util.concurrent.atomic.AtomicInteger()
            val ended = java.util.concurrent.atomic.AtomicInteger()
            val racer = kotlin.concurrent.thread {
                try {
                    repeat(50) {
                        fixture.engine.send(session, HttpRequest(url = fixture.url())) { _, _ -> ended.incrementAndGet() }
                        started.incrementAndGet()
                    }
                } catch (_: Exception) {
                    // Refused from the moment the session closes.
                }
            }
            fixture.engine.closeSession(session)
            racer.join()
            eventually("requests of the closed session to end") { ended.get() == started.get() }
        }
    }

    @Test
    fun beaconsAreBounded() {
        val limit = NvHttpPolicy.MAX_BEACON_BYTES
        val beacon = { edit: HttpRequest.() -> HttpRequest ->
            fixture.engine.sendBeacon(0, HttpRequest(url = fixture.url("/beacon"), method = HttpMethod.Post).edit())
        }
        assertTrue(beacon { copy(body = ByteArray(limit)) })
        assertTrue(beacon { copy(bodySource = HttpBodySource.Bytes(ByteArray(limit))) })
        eventually { fixture.requests.size == 2 }
        assertStatus(ModStatus.INVALID_ARG) { beacon { copy(body = ByteArray(limit + 1)) } }
        assertStatus(ModStatus.INVALID_ARG) { beacon { copy(bodySource = HttpBodySource.Bytes(ByteArray(limit + 1))) } }
        assertStatus(ModStatus.INVALID_ARG) { beacon { copy(bodySource = HttpBodySource.File("/etc/hosts", 0, null)) } }
        assertEquals(2, fixture.requests.size)
    }

    @Test
    fun servesTheGeneratedClient() = runBlocking {
        val client = HttpClient(fixture.engine)
        assertTrue(client.capabilities().backgroundDownload)
        val session = client.createSession(Session.standardConfig)
        assertEquals("ok", client.sendWithSession(session, HttpRequest(url = fixture.url())).body.decodeToString())
        assertEquals("ok", client.send(HttpRequest(url = fixture.url(), sessionId = session)).body.decodeToString())
        assertStatus(ModStatus.INVALID_ARG) { client.closeSession(0) }
        client.closeSession(session)
        assertStatus(ModStatus.NOT_FOUND) { runBlocking { client.sendWithSession(session, HttpRequest(url = fixture.url())) } }

        fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
        val hanging = launch(Dispatchers.IO) { client.send(HttpRequest(url = fixture.url("/hang"))) }
        eventually { fixture.requests.any { it.path == "/hang" } }
        hanging.cancelAndJoin()
        assertTrue(hanging.isCancelled)
    }
}
