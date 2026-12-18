package io.github.nativeview.http

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HttpClient
import io.github.nativeview.hybrid.HttpDirectConstants
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpResponse
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.BufferedInputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URI
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

internal object HttpRuntimeBridge {
    @JvmStatic external fun nativeRegister(regOpsPtr: Long, regBridgePtr: Long, allowLoopback: Byte): Long
    @JvmStatic external fun nativeUnregister(unregOpsPtr: Long, handle: Long)
}

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

private fun <T> runSuspendBlocking(block: suspend () -> T): T {
    val latch = CountDownLatch(1)
    var outcome: Result<T>? = null
    block.startCoroutine(object : Continuation<T> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<T>) {
            outcome = result
            latch.countDown()
        }
    })
    assertTrue("suspend block timed out", latch.await(15, TimeUnit.SECONDS))
    return requireNotNull(outcome).getOrThrow()
}

private fun methodName(method: HttpMethod): String = when (method) {
    HttpMethod.Get -> "GET"
    HttpMethod.Post -> "POST"
    HttpMethod.Put -> "PUT"
    HttpMethod.Patch -> "PATCH"
    HttpMethod.Delete -> "DELETE"
    HttpMethod.Head -> "HEAD"
}

/** Minimal loopback HTTP/1.1 test server built on [ServerSocket] (works on JVM and Android unit tests). */
private class LoopbackHttpServer : AutoCloseable {
    private val socket = ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"))
    private val running = AtomicBoolean(true)
    val port: Int = socket.localPort

    private val thread = Thread {
        while (running.get()) {
            val client = try {
                socket.accept()
            } catch (_: Throwable) {
                break
            }
            client.use { conn ->
                conn.soTimeout = 5_000
                val input = BufferedInputStream(conn.getInputStream())
                val headerBuf = StringBuilder()
                while (true) {
                    val b = input.read()
                    if (b < 0) break
                    headerBuf.append(b.toChar())
                    val len = headerBuf.length
                    if (len >= 4 &&
                        headerBuf[len - 4] == '\r' &&
                        headerBuf[len - 3] == '\n' &&
                        headerBuf[len - 2] == '\r' &&
                        headerBuf[len - 1] == '\n'
                    ) {
                        break
                    }
                }
                val lines = headerBuf.toString().split("\r\n")
                val parts = lines.firstOrNull()?.split(" ") ?: emptyList()
                val method = parts.getOrElse(0) { "GET" }
                val path = parts.getOrElse(1) { "/" }
                var contentLength = 0
                for (line in lines.drop(1)) {
                    val idx = line.indexOf(':')
                    if (idx > 0 && line.substring(0, idx).equals("Content-Length", ignoreCase = true)) {
                        contentLength = line.substring(idx + 1).trim().toIntOrNull() ?: 0
                    }
                }
                val reqBody = ByteArray(contentLength)
                var off = 0
                while (off < contentLength) {
                    val n = input.read(reqBody, off, contentLength - off)
                    if (n <= 0) break
                    off += n
                }
                val (statusLine, extraHeaders, bodyStr) = when {
                    method == "GET" && path == "/hello" ->
                        Triple("200 OK", "X-Test-Server: kotlin-loopback\r\n", "hello-from-kotlin-http-server")
                    method == "POST" && path == "/echo" ->
                        Triple("200 OK", "", "echo:${String(reqBody, Charsets.UTF_8)}")
                    else ->
                        Triple("404 Not Found", "", "missing")
                }
                val bodyBytes = bodyStr.toByteArray(Charsets.UTF_8)
                val response = "HTTP/1.1 $statusLine\r\n" +
                    "Content-Type: text/plain\r\n" +
                    extraHeaders +
                    "Content-Length: ${bodyBytes.size}\r\n" +
                    "Connection: close\r\n\r\n"
                val out = conn.getOutputStream()
                out.write(response.toByteArray(Charsets.US_ASCII))
                out.write(bodyBytes)
                out.flush()
            }
        }
    }.apply {
        isDaemon = true
        start()
    }

    override fun close() {
        running.set(false)
        runCatching { socket.close() }
        thread.join(2_000)
    }
}

/**
 * Live loopback wire-level [NvTransport] executing real HTTP requests over [HttpURLConnection]
 * so generated [HttpClient] encoding, decoding, suspend completion, and error propagation are
 * tested end-to-end against a real local HTTP server.
 */
private class LoopbackHttpTransport : NvTransport {
    var calls: Int = 0

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "Http.send is async")
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        if (serviceId != HttpDirectConstants.SERVICE_ID || methodId != HttpDirectConstants.METHOD_SEND) {
            onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, ByteArray(0))
            return NvTransport.CancelHandle {}
        }
        calls += 1
        val r = WireCodec.Reader(request)
        val req = HttpRequest.decodeWire(r)
        r.requireEnd()
        if (!req.url.startsWith("http://") && !req.url.startsWith("https://")) {
            onComplete.onComplete(WireCodec.ModStatus.INVALID_ARG.code, ByteArray(0))
            return NvTransport.CancelHandle {}
        }
        val worker = Thread {
            try {
                val conn = URI(req.url).toURL().openConnection() as HttpURLConnection
                conn.requestMethod = methodName(req.method)
                conn.instanceFollowRedirects = req.followRedirects
                conn.connectTimeout = if (req.timeoutMs > 0) req.timeoutMs else 5_000
                conn.readTimeout = if (req.timeoutMs > 0) req.timeoutMs else 5_000
                for (h in req.headers) {
                    conn.setRequestProperty(h.name, h.value)
                }
                if (req.body.isNotEmpty() && req.method != HttpMethod.Get && req.method != HttpMethod.Head) {
                    conn.doOutput = true
                    conn.outputStream.use { it.write(req.body) }
                }
                val status = conn.responseCode
                val stream = if (status >= 400) conn.errorStream else conn.inputStream
                val body = stream?.use { it.readBytes() } ?: ByteArray(0)
                val headers = buildList {
                    for ((k, vals) in conn.headerFields) {
                        if (k != null) {
                            for (v in vals) add(HttpHeader(k, v))
                        }
                    }
                }
                val resp = HttpResponse(
                    status = status,
                    headers = headers,
                    body = body,
                    finalUrl = conn.url.toString(),
                )
                val w = WireCodec.Writer()
                resp.encodeWire(w)
                onComplete.onComplete(0, w.toByteArray())
            } catch (_: Throwable) {
                onComplete.onComplete(WireCodec.ModStatus.IO_ERROR.code, ByteArray(0))
            }
        }
        worker.isDaemon = true
        worker.start()
        return NvTransport.CancelHandle { worker.interrupt() }
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class HttpClientTest {
    @Test
    fun httpClientExecutesLiveGetPost404AndErrorAgainstLocalServer() {
        LoopbackHttpServer().use { server ->
            val tx = LoopbackHttpTransport()
            HttpClient(tx).use { client ->
                val getResp = runSuspendBlocking {
                    client.send(
                        HttpRequest(
                            method = HttpMethod.Get,
                            url = "http://127.0.0.1:${server.port}/hello",
                            headers = listOf(HttpHeader("X-Caller", "kotlin")),
                            body = ByteArray(0),
                            timeoutMs = 5_000,
                            maxResponseBytes = 65_536,
                            followRedirects = true,
                        ),
                    )
                }
                assertEquals(200, getResp.status)
                assertEquals("hello-from-kotlin-http-server", getResp.body.toString(Charsets.UTF_8))
                assertTrue(
                    getResp.headers.any {
                        it.name.equals("X-Test-Server", ignoreCase = true) && it.value == "kotlin-loopback"
                    },
                )

                val postResp = runSuspendBlocking {
                    client.send(
                        HttpRequest(
                            method = HttpMethod.Post,
                            url = "http://127.0.0.1:${server.port}/echo",
                            headers = listOf(HttpHeader("Content-Type", "text/plain")),
                            body = "kotlin-payload".toByteArray(Charsets.UTF_8),
                            timeoutMs = 5_000,
                            maxResponseBytes = 65_536,
                            followRedirects = false,
                        ),
                    )
                }
                assertEquals(200, postResp.status)
                assertEquals("echo:kotlin-payload", postResp.body.toString(Charsets.UTF_8))

                val notFound = runSuspendBlocking {
                    client.send(
                        HttpRequest(
                            method = HttpMethod.Get,
                            url = "http://127.0.0.1:${server.port}/nope",
                        ),
                    )
                }
                assertEquals(404, notFound.status)

                val badRes = runSuspendBlocking {
                    client.sendResult(
                        HttpRequest(
                            method = HttpMethod.Get,
                            url = "file:///etc/passwd",
                        ),
                    )
                }
                assertTrue(badRes.isFailure)
                val err = badRes.exceptionOrNull() as WireCodec.DirectException
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, err.statusCode())
            }
            assertEquals(4, tx.calls)
        }
    }

    @Test
    fun httpClientOverLiveJniNvTransportCallsRustDirectHttpEngine() {
        val repo = findRepoRoot()
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val httpPath = System.getenv("NV_HTTP_DYLIB")
            ?: repo?.let { File(it, "packages/modules/http/cxx/ffi/target/debug/${dylibName("nv_http_ffi")}").path }
        assumeTrue(
            "Set NV_ANDROID_SHELL_LIB and build http/cxx/ffi to run live JniNvTransport test",
            !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !httpPath.isNullOrEmpty() && File(httpPath).isFile,
        )

        System.load(jniPath!!)
        System.load(httpPath!!)

        val regOps = NativeRuntime.registerHostOpsPtr()
        val unregOps = NativeRuntime.unregisterHostOpsPtr()
        val regBridge = NativeRuntime.registerWireBridgePtr()
        assertTrue(regOps != 0L && unregOps != 0L && regBridge != 0L)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue("NativeRuntime.create failed", handle != 0L)
        val svc = HttpRuntimeBridge.nativeRegister(regOps, regBridge, 1)
        assertTrue("HttpRuntimeBridge.nativeRegister failed", svc != 0L)

        try {
            LoopbackHttpServer().use { server ->
                JniNvTransport(handle).use { tx ->
                    HttpClient(tx).use { client ->
                        val getResp = runSuspendBlocking {
                            client.send(
                                HttpRequest(
                                    method = HttpMethod.Get,
                                    url = "http://127.0.0.1:${server.port}/hello",
                                    headers = listOf(HttpHeader("X-Caller", "kotlin-jni")),
                                    body = ByteArray(0),
                                    timeoutMs = 5_000,
                                    maxResponseBytes = 65_536,
                                    followRedirects = true,
                                ),
                            )
                        }
                        assertEquals(200, getResp.status)
                        assertEquals("hello-from-kotlin-http-server", getResp.body.toString(Charsets.UTF_8))

                        val postResp = runSuspendBlocking {
                            client.send(
                                HttpRequest(
                                    method = HttpMethod.Post,
                                    url = "http://127.0.0.1:${server.port}/echo",
                                    headers = listOf(HttpHeader("Content-Type", "text/plain")),
                                    body = "kotlin-jni-payload".toByteArray(Charsets.UTF_8),
                                    timeoutMs = 5_000,
                                    maxResponseBytes = 65_536,
                                    followRedirects = false,
                                ),
                            )
                        }
                        assertEquals(200, postResp.status)
                        assertEquals("echo:kotlin-jni-payload", postResp.body.toString(Charsets.UTF_8))

                        val badRes = runSuspendBlocking {
                            client.sendResult(
                                HttpRequest(
                                    method = HttpMethod.Get,
                                    url = "file:///etc/passwd",
                                ),
                            )
                        }
                        assertTrue(badRes.isFailure)
                    }
                }
            }
        } finally {
            HttpRuntimeBridge.nativeUnregister(unregOps, svc)
            NativeRuntime.destroy(handle)
        }
    }
}
