package io.github.nativeview.http.example

import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HttpClient
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpResponse
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URI
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

/**
 * Wire [NvTransport] backed by [HttpURLConnection] for standalone execution.
 * In a NativeView host surface, pass `JniNvTransport(runtimeHandle)` to call the Rust HTTP engine.
 */
private class UrlConnectionHttpTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray =
        throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "async only")

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        val r = WireCodec.Reader(request)
        val req = HttpRequest.decodeWire(r)
        r.requireEnd()
        val conn = URI(req.url).toURL().openConnection() as HttpURLConnection
        conn.requestMethod = "GET"
        for (h in req.headers) conn.setRequestProperty(h.name, h.value)
        val body = conn.inputStream.use { it.readBytes() }
        val resp = HttpResponse(
            status = conn.responseCode,
            headers = conn.headerFields.entries
                .filter { it.key != null }
                .flatMap { (k, vs) -> vs.map { HttpHeader(k, it) } },
            body = body,
            finalUrl = conn.url.toString(),
        )
        val w = WireCodec.Writer()
        resp.encodeWire(w)
        onComplete.onComplete(0, w.toByteArray())
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() {
    val server = ServerSocket(0, 4, InetAddress.getByName("127.0.0.1"))
    val port = server.localPort
    val srvThread = Thread {
        server.accept().use { client ->
            val buf = ByteArray(1024)
            client.getInputStream().read(buf)
            val body = "hello-from-kotlin-example-server"
            val http = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n$body"
            client.getOutputStream().write(http.toByteArray(Charsets.US_ASCII))
            client.getOutputStream().flush()
        }
    }.apply { isDaemon = true; start() }

    try {
        val latch = CountDownLatch(1)
        var outcome: Result<HttpResponse>? = null
        // #region quickstart
        HttpClient(UrlConnectionHttpTransport()).use { http ->
            suspend {
                http.send(
                    HttpRequest(
                        method = HttpMethod.Get,
                        url = "http://127.0.0.1:$port/hello",
                        headers = listOf(HttpHeader("X-Client", "nativeview-kotlin")),
                        body = ByteArray(0),
                        timeoutMs = 5_000,
                        maxResponseBytes = 65_536,
                        followRedirects = true,
                    ),
                )
            }.startCoroutine(object : Continuation<HttpResponse> {
                override val context = EmptyCoroutineContext
                override fun resumeWith(result: Result<HttpResponse>) {
                    outcome = result
                    latch.countDown()
                }
            })
            check(latch.await(10, TimeUnit.SECONDS))
            val response = requireNotNull(outcome).getOrThrow()
            val body = response.body.toString(Charsets.UTF_8)
            check(response.status == 200 && body == "hello-from-kotlin-example-server")
            // #endregion quickstart
            println("Kotlin HttpClient example passed (${response.status}): $body")
        }
    } finally {
        server.close()
        srvThread.join(2_000)
    }
}
