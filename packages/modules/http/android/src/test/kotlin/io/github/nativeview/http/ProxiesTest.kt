package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.RawServer.Companion.send
import io.github.nativeview.hybrid.AuthChallenge
import io.github.nativeview.hybrid.AuthChallengeDecision
import io.github.nativeview.hybrid.HttpAuthChallengeKind
import io.github.nativeview.hybrid.HttpAuthDecisionKind
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpProxyConfig
import io.github.nativeview.hybrid.HttpRequest
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.ProxySelector
import java.net.ServerSocket
import java.net.SocketAddress
import java.net.URI
import java.security.MessageDigest
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ProxiesTest {
    @get:Rule
    internal val fixture = Fixture()
    private val authority = HeldCertificate.Builder().certificateAuthority(0).commonName("Test Authority").build()
    private val leaf = HeldCertificate.Builder().addSubjectAlternativeName("secure.test").signedBy(authority).build()

    private fun proxied(username: String? = null, password: String? = null, bypass: List<String> = emptyList(), url: String = fixture.url()) =
        fixture.session { copy(proxy = HttpProxyConfig.Manual(url, username, password, bypass)) }

    private fun fetch(session: Long, url: String, vararg headers: HttpHeader) =
        fixture.engine.sendWithSession(session, HttpRequest(url = url, headers = headers.toList()))

    private fun answer(username: String, password: String) {
        fixture.events.onEvent = { event ->
            if (event is AuthChallenge) {
                val decision = AuthChallengeDecision(HttpAuthDecisionKind.UseCredential, username, password)
                fixture.engine.respondAuthChallenge(event.challengeId, decision)
            }
        }
    }

    /** The proxy [config] leads to, as `host:port`, for each of [targets]. */
    private fun routes(config: HttpProxyConfig, vararg targets: String): List<String> {
        val session = Session(9, Session.standardConfig.copy(proxy = config), fixture.context)
        return targets.map { target ->
            val proxy = session.client.proxySelector.select(target.toHttpUrl().toUri()).single()
            (proxy.address() as? InetSocketAddress)?.let { "${it.hostString}:${it.port}" } ?: "direct"
        }
    }

    @Test
    fun routesThroughAProxy() {
        val session = proxied("me", "secret", bypass = listOf(".internal"))
        val response = fetch(session, "http://example.test/x")
        assertTrue(checkNotNull(response.metrics).proxyUsed)
        val seen = fixture.requests.last()
        assertEquals("GET http://example.test/x HTTP/1.1", seen.requestLine)
        assertEquals("Basic bWU6c2VjcmV0", seen.getHeader("Proxy-Authorization"))
        assertEquals(false, checkNotNull(fixture.get(session = session).metrics).proxyUsed)
        assertNull(fixture.requests.last().getHeader("Proxy-Authorization"))

        for (url in listOf("https://proxy.test", "ftp://proxy.test", "socks4://proxy.test")) {
            assertStatus(ModStatus.UNSUPPORTED) { proxied(url = url) }
        }
        assertStatus(ModStatus.UNSUPPORTED) { proxied("me", "pw", url = "socks5://proxy.test") }
        assertStatus(ModStatus.UNSUPPORTED) { proxied(url = "socks5://me:pw@proxy.test") }
        for (url in listOf("", "http://", "http://a%3Ab:c@proxy.test")) assertStatus(ModStatus.INVALID_ARG) { proxied(url = url) }
        assertStatus(ModStatus.INVALID_ARG) { proxied("a:b", "c") }
        assertStatus(ModStatus.INVALID_ARG) { proxied(password = "alone") }
    }

    @Test
    fun readsEveryCommonSpellingOfAProxy() {
        fun route(url: String) = routes(HttpProxyConfig.Manual(url, null, null, emptyList()), "http://example.test/").single()
        assertEquals("proxy.test:8080", route("http://proxy.test:8080/"))
        assertEquals("proxy.test:3128", route("proxy.test:3128"))
        assertEquals("proxy.test:80", route("HTTP://proxy.test"))
        assertEquals("::1:1080", route("socks5h://[::1]"))
        assertEquals("h.test:80", route("socks5://h.test:80"))

        fetch(proxied(url = fixture.url().replace("http://", "http://us%40er:p%3Aw@")), "http://example.test/")
        assertEquals(okhttp3.Credentials.basic("us@er", "p:w"), fixture.requests.last().getHeader("Proxy-Authorization"))
        // Explicit credentials win.
        fetch(proxied("me", "secret", url = fixture.url().replace("http://", "http://a:b@")), "http://example.test/")
        assertEquals("Basic bWU6c2VjcmV0", fixture.requests.last().getHeader("Proxy-Authorization"))
    }

    @Test
    fun neverProxiesLoopback() {
        val targets = arrayOf("http://localhost/", "https://a.localhost/", "http://127.9.9.9/", "http://[::1]/", "http://localhost./", "http://[::ffff:127.0.0.1]/", "http://localhost.test/")
        val expected = List(6) { "direct" } + "p.test:1"
        assertEquals(expected, routes(HttpProxyConfig.Manual("p.test:1", null, null, emptyList()), *targets))
        withSystemProxies(Proxy(Proxy.Type.HTTP, InetSocketAddress.createUnresolved("p.test", 1))) {
            assertEquals(expected, routes(HttpProxyConfig.System, *targets))
        }
    }

    @Test
    fun bypassesDomainsPortsAndNetworks() {
        for ((rule, target, bypassed) in listOf(
            Triple("example.test", "http://example.test/", true),
            Triple("Example.test", "http://a.example.test/", true),
            Triple("example.test", "http://notexample.test/", false),
            Triple(".example.test", "http://example.test/", true),
            Triple("*.example.test", "http://a.example.test/", true),
            Triple("example.test:8443", "https://example.test:8443/", true),
            Triple("example.test:8443", "https://example.test/", false),
            Triple("example.test:443", "https://example.test/", true),
            Triple("example.test:80", "http://example.test/", true),
            Triple("example.test:nonsense", "http://example.test/", false),
            Triple("10.0.0.0/8", "http://10.200.3.4/", true),
            Triple("10.0.0.0/8", "http://11.0.0.1/", false),
            Triple("10.0.0.0/8", "http://[::ffff:10.1.1.1]/", true),
            Triple("10.128.0.0/9", "http://10.127.0.1/", false),
            Triple("192.168.1.7", "http://192.168.1.7/", true),
            Triple("192.168.1.7", "http://192.168.1.8/", false),
            Triple("192.168.1.7:81", "http://192.168.1.7/", false),
            Triple("fd00::/8", "http://[fd12::1]/", true),
            Triple("[fd00::1]", "http://[fd00::1]/", true),
            Triple("[fd00::1]:8443", "https://[fd00::1]:8443/", true),
            Triple("[fd00::1]:8443", "https://[fd00::1]/", false),
            Triple("0.0.0.0/0", "http://8.8.8.8/", true),
            Triple("0.0.0.0/0", "http://[2001:db8::1]/", false),
            Triple("0.0.0.0/0", "http://example.test/", false),
            Triple("example.test/8", "http://example.test/", false),
            Triple("*", "http://anything.test/", true),
            Triple(" ", "http://anything.test/", false),
        )) {
            val route = routes(HttpProxyConfig.Manual("p.test:1", null, null, listOf(rule)), target).single()
            assertEquals("$rule $target", if (bypassed) "direct" else "p.test:1", route)
        }
    }

    @Test
    fun onlyAForwardingProxySeesProxyAuthorization() {
        val own = HttpHeader("Proxy-Authorization", "Basic b3du")
        fetch(proxied(), "http://example.test/", own)
        assertEquals("Basic b3du", fixture.requests.last().getHeader("Proxy-Authorization"))
        fetch(proxied("me", "secret"), "http://example.test/", own)
        assertEquals("Basic bWU6c2VjcmV0", fixture.requests.last().getHeader("Proxy-Authorization"))
        fetch(proxied(), fixture.url(), own)
        assertNull(fixture.requests.last().getHeader("Proxy-Authorization"))
        fetch(0, fixture.url(), own)
        assertNull(fixture.requests.last().getHeader("Proxy-Authorization"))

        val target = secureServer { MockResponse() }
        val tunnel = tunnel(target.port)
        fetch(trusting(HttpProxyConfig.Manual(tunnel.url, "me", "secret", emptyList())), "https://secure.test/", own)
        assertNull(target.takeRequest().getHeader("Proxy-Authorization"))
        assertTrue("Proxy-Authorization: Basic bWU6c2VjcmV0" in tunnel.heads.single())
    }

    @Test
    fun answersTheProxyAndTheOriginOfOneRequest() {
        fixture.route = { r ->
            when {
                r.getHeader("Proxy-Authorization") == null -> MockResponse().setResponseCode(407).setHeader("Proxy-Authenticate", "Basic realm=\"p\"")
                r.getHeader("Authorization") == null -> MockResponse().setResponseCode(401).setHeader("WWW-Authenticate", "Basic realm=\"o\"")
                "/moved" in r.requestLine -> MockResponse().setResponseCode(302).setHeader("Location", "/end")
                else -> MockResponse().setBody("both")
            }
        }
        answer("me", "secret")
        val session = proxied()
        assertEquals("both", fetch(session, "http://example.test/").body.decodeToString())
        assertEquals(3, fixture.requests.size)
        assertEquals(listOf(HttpAuthChallengeKind.Proxy, HttpAuthChallengeKind.Basic), fixture.events.challenges.map { it.kind })
        assertEquals(listOf(0, 0), fixture.events.challenges.map { it.previousFailureCount })
        // Both answers stay valid for the next hop of the same origin.
        val moved = HttpRequest(url = "http://example.test/moved", followRedirects = true)
        assertEquals("both", fixture.engine.sendWithSession(session, moved).body.decodeToString())
        assertEquals(7, fixture.requests.size)
        assertEquals(2, fixture.events.challenges.size)
    }

    @Test
    fun digestForAProxyCoversTheWholeUrl() {
        fun hash(text: String) = MessageDigest.getInstance("MD5").digest(text.toByteArray()).joinToString("") { "%02x".format(it) }
        fixture.route = { r: RecordedRequest ->
            val sent = r.getHeader("Proxy-Authorization")
            if (sent == null) {
                MockResponse().setResponseCode(407).setHeader("Proxy-Authenticate", "Digest realm=\"p\", nonce=\"n\", qop=\"auth\"")
            } else {
                val field = { name: String -> Regex("$name=\"?([^\",]+)").find(sent)!!.groupValues[1] }
                val target = r.requestLine.split(' ')[1]
                val expected = hash("${hash("me:p:secret")}:n:00000001:${field("cnonce")}:auth:${hash("GET:$target")}")
                MockResponse().setResponseCode(if (field("response") == expected && field("uri") == target) 200 else 403)
            }
        }
        answer("me", "secret")
        assertEquals(200, fetch(proxied(), "http://example.test/a?b=c").status)
    }

    @Test
    fun anOriginCannotAskForProxyCredentials() {
        val refusal = MockResponse().setResponseCode(407).setHeader("Proxy-Authenticate", "Basic realm=\"p\"")
        val target = secureServer { refusal }
        answer("me", "secret")
        assertEquals(407, fetch(trusting(HttpProxyConfig.Manual(tunnel(target.port).url, null, null, emptyList())), "https://secure.test/").status)
        fixture.route = { refusal }
        // OkHttp itself refuses a 407 that no proxy can have sent.
        assertStatus(ModStatus.IO_ERROR) { fetch(0, fixture.url()) }
        assertTrue(fixture.events.challenges.isEmpty())
    }

    @Test
    fun authenticatesTunnelsBeforeAndAfterBeingAsked() {
        val target = secureServer { MockResponse() }
        val proxy = tunnel(target.port, asks = true)
        fun session(username: String?, password: String?) =
            trusting(HttpProxyConfig.Manual(proxy.url, username, password, emptyList()))
        assertEquals(200, fetch(session("me", "secret"), "https://secure.test/").status)
        assertEquals(1, proxy.heads.size)
        answer("me", "secret")
        assertEquals(200, fetch(session(null, null), "https://secure.test/").status)
        assertEquals(HttpAuthChallengeKind.Proxy, fixture.events.challenges.single().kind)
        assertTrue(proxy.heads.all { it.startsWith("CONNECT secure.test:443 ") })
    }

    @Test
    fun namesTheProxyThatAsks() {
        val target = secureServer { MockResponse() }
        val dead = ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { it.localPort }
        val proxy = tunnel(target.port, asks = true)
        val port = URI(proxy.url).port
        answer("me", "secret")
        withSystemProxies(*listOf(dead, port).map { Proxy(Proxy.Type.HTTP, InetSocketAddress("127.0.0.1", it)) }.toTypedArray()) {
            assertEquals(200, fetch(trusting(HttpProxyConfig.System), "https://secure.test/").status)
        }
        assertEquals(port, fixture.events.challenges.single().port.toInt() and 0xFFFF)
    }

    private fun withSystemProxies(vararg proxies: Proxy, block: () -> Unit) {
        val original = ProxySelector.getDefault()
        ProxySelector.setDefault(object : ProxySelector() {
            override fun select(uri: URI) = proxies.toList()

            override fun connectFailed(uri: URI, address: SocketAddress, error: IOException) = Unit
        })
        try {
            block()
        } finally {
            ProxySelector.setDefault(original)
        }
    }

    private fun trusting(proxy: HttpProxyConfig) = fixture.session {
        copy(proxy = proxy, tls = tls.copy(extraCaPem = listOf(authority.certificatePem().toByteArray())))
    }

    private fun secureServer(route: (RecordedRequest) -> MockResponse): MockWebServer {
        val server = MockWebServer()
        server.useHttps(HandshakeCertificates.Builder().heldCertificate(leaf).build().sslSocketFactory(), false)
        server.dispatcher = object : okhttp3.mockwebserver.Dispatcher() {
            override fun dispatch(request: RecordedRequest) = route(request)
        }
        server.start(InetAddress.getByName("127.0.0.1"), 0)
        fixture.closeLater(AutoCloseable { server.shutdown() })
        return server
    }

    /** A proxy whose tunnels all lead to [port], with `me:secret` as credentials if it [asks] for any. */
    private fun tunnel(port: Int, asks: Boolean = false): Tunnel = fixture.closeLater(Tunnel(port, asks))

    private class Tunnel(port: Int, asks: Boolean) : AutoCloseable {
        val heads = CopyOnWriteArrayList<String>()
        private val server = RawServer { socket, first ->
            var head = first
            while (asks && "Proxy-Authorization: Basic bWU6c2VjcmV0" !in head) {
                heads += head
                socket.send("HTTP/1.1 407 Auth\r\nProxy-Authenticate: Basic realm=\"p\"\r\nContent-Length: 0\r\n\r\n")
                head = RawServer.readHead(socket)
                if (head.isEmpty()) return@RawServer
            }
            heads += head
            java.net.Socket("127.0.0.1", port).use { upstream ->
                socket.send("HTTP/1.1 200 OK\r\n\r\n")
                val back = thread { runCatching { upstream.getInputStream().copyTo(socket.getOutputStream()) } }
                runCatching { socket.getInputStream().copyTo(upstream.getOutputStream()) }
                back.join()
            }
        }
        val url get() = server.url

        override fun close() = server.close()
    }
}
