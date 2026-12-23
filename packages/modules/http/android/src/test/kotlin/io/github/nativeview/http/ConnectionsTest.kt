package io.github.nativeview.http

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.RawServer.Companion.send
import io.github.nativeview.hybrid.AuthChallenge
import io.github.nativeview.hybrid.AuthChallengeDecision
import io.github.nativeview.hybrid.HttpAuthChallengeKind
import io.github.nativeview.hybrid.HttpAuthDecisionKind
import io.github.nativeview.hybrid.HttpClientIdentity
import io.github.nativeview.hybrid.HttpHostPin
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpProtocol
import io.github.nativeview.hybrid.HttpProxyConfig
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpSchemePolicy
import io.github.nativeview.hybrid.HttpTlsConfig
import io.github.nativeview.hybrid.HttpTlsVersion
import okhttp3.CertificatePinner
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import okio.ByteString.Companion.decodeBase64
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowNetworkCapabilities
import java.io.ByteArrayOutputStream
import java.security.KeyStore
import java.util.concurrent.CountDownLatch
import kotlin.concurrent.thread

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ConnectionsTest {
    @get:Rule
    internal val fixture = Fixture()
    private val authority = HeldCertificate.Builder().certificateAuthority(0).commonName("Test Authority").build()
    private val leaf = HeldCertificate.Builder().addSubjectAlternativeName("localhost").signedBy(authority).build()
    private val visitor = HeldCertificate.Builder().commonName("visitor").signedBy(authority).build()

    private fun secureServer(askForIdentity: Boolean = false): MockWebServer {
        val certificates = HandshakeCertificates.Builder().heldCertificate(leaf)
            .addTrustedCertificate(authority.certificate).build()
        val server = MockWebServer()
        server.useHttps(certificates.sslSocketFactory(), false)
        if (askForIdentity) server.requireClientAuth()
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        repeat(3) { server.enqueue(MockResponse().setBody("secure")) }
        fixture.closeLater(AutoCloseable { server.shutdown() })
        return server
    }

    private fun trusting(edit: HttpTlsConfig.() -> HttpTlsConfig = { this }) = fixture.session {
        val tls = Session.standardConfig.tls.copy(extraCaPem = listOf(authority.certificatePem().toByteArray()))
        copy(tls = tls.edit())
    }

    private fun MockWebServer.fetch(session: Long) =
        fixture.engine.sendWithSession(session, HttpRequest(url = "https://localhost:$port/"))

    private fun pin(certificate: HeldCertificate) =
        CertificatePinner.pin(certificate.certificate).removePrefix("sha256/").decodeBase64()!!.toByteArray()

    @Test
    fun trustsExtraAuthoritiesOnlyInTheirSession() {
        val server = secureServer()
        val response = server.fetch(trusting())
        assertEquals("secure", response.body.decodeToString())
        assertEquals(HttpProtocol.Http2, response.protocol)
        assertStatus(ModStatus.IO_ERROR) { server.fetch(0) }
        assertStatus(ModStatus.IO_ERROR) {
            fixture.engine.sendWithSession(trusting(), HttpRequest(url = "https://127.0.0.1:${server.port}/"))
        }
        assertStatus(ModStatus.INVALID_ARG) { trusting { copy(extraCaPem = listOf("junk".toByteArray())) } }
        assertStatus(ModStatus.INVALID_ARG) { trusting { copy(extraCaPem = listOf(ByteArray(0))) } }
    }

    @Test
    fun pinsKeys() {
        val server = secureServer()
        fun pinned(host: String, subdomains: Boolean, vararg keys: ByteArray) =
            trusting { copy(spkiSha256Pins = listOf(HttpHostPin(host, keys.toList(), subdomains))) }
        assertEquals(200, server.fetch(pinned("localhost", false, pin(leaf))).status)
        assertEquals(200, server.fetch(pinned("localhost", true, pin(visitor), pin(authority))).status)
        assertStatus(ModStatus.IO_ERROR) { server.fetch(pinned("localhost", false, pin(visitor))) }
        assertStatus(ModStatus.IO_ERROR) { server.fetch(pinned("localhost", true, pin(visitor))) }
        assertStatus(ModStatus.INVALID_ARG) { pinned("localhost", false) }
        assertStatus(ModStatus.INVALID_ARG) { pinned("localhost", false, ByteArray(20)) }
        assertStatus(ModStatus.INVALID_ARG) { pinned("*.localhost", false, pin(leaf)) }
        val pins = checkNotNull(
            Session(9, Session.standardConfig.copy(tls = HttpTlsConfig(HttpTlsVersion.Tls12, HttpTlsVersion.Tls13, listOf(HttpHostPin("example.com", listOf(pin(leaf)), true)))), fixture.context),
        ).client.certificatePinner
        assertEquals(listOf(1, 1, 0), listOf("example.com", "a.b.example.com", "badexample.com").map { pins.findMatchingPins(it).size })
    }

    @Test
    fun presentsAClientIdentity() {
        val server = secureServer(askForIdentity = true)
        assertStatus(ModStatus.IO_ERROR) { server.fetch(trusting()) }
        val pem = HttpClientIdentity.Pem(visitor.certificatePem().toByteArray(), visitor.privateKeyPkcs8Pem().toByteArray())
        assertEquals(200, server.fetch(trusting { copy(clientIdentity = pem) }).status)

        val archive = ByteArrayOutputStream().also { out ->
            KeyStore.getInstance("PKCS12").apply {
                load(null, null)
                setKeyEntry("me", visitor.keyPair.private, "pw".toCharArray(), arrayOf(visitor.certificate, authority.certificate))
            }.store(out, "pw".toCharArray())
        }.toByteArray()
        assertEquals(200, server.fetch(trusting { copy(clientIdentity = HttpClientIdentity.Pkcs12(archive, "pw")) }).status)
        assertStatus(ModStatus.INVALID_ARG) { trusting { copy(clientIdentity = HttpClientIdentity.Pkcs12(archive, "wrong")) } }
        assertStatus(ModStatus.UNSUPPORTED) {
            trusting { copy(clientIdentity = HttpClientIdentity.Pem(visitor.certificatePem().toByteArray(), "-----BEGIN RSA PRIVATE KEY-----".toByteArray())) }
        }
    }

    @Test
    fun boundsTlsVersions() {
        val server = secureServer()
        for (version in HttpTlsVersion.entries) assertEquals(200, server.fetch(trusting { copy(minVersion = version, maxVersion = version) }).status)
        assertStatus(ModStatus.INVALID_ARG) { trusting { copy(minVersion = HttpTlsVersion.Tls13, maxVersion = HttpTlsVersion.Tls12) } }
        val secureOnly = fixture.session { copy(schemePolicy = HttpSchemePolicy.HttpsOnly) }
        assertStatus(ModStatus.PERMISSION_DENIED) { fixture.get(session = secureOnly) }
    }

    @Test
    fun aSilentTlsPeerFailsWithinTheConnectLimit() {
        val silent = fixture.closeLater(java.net.ServerSocket(0, 5, java.net.InetAddress.getByName("127.0.0.1")))
        val started = System.nanoTime()
        assertStatus(ModStatus.IO_ERROR) {
            fixture.get { copy(url = "https://127.0.0.1:${silent.localPort}/", connectTimeoutMs = 300, timeoutMs = 10_000) }
        }
        assertTrue((System.nanoTime() - started) / 1_000_000 < 4000)
    }

    private fun proxied(username: String? = null, password: String? = null, bypass: List<String> = emptyList(), url: String = fixture.url()) =
        fixture.session { copy(proxy = HttpProxyConfig.Manual(url, username, password, bypass)) }

    @Test
    fun routesThroughAProxy() {
        val session = proxied("me", "secret", bypass = listOf(fixture.server.hostName, ".internal", "*.lan"))
        val response = fixture.engine.sendWithSession(session, HttpRequest(url = "http://example.test/x"))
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
        for (url in listOf("http://a:b@proxy.test", "proxy.test:8080", "http://")) assertStatus(ModStatus.INVALID_ARG) { proxied(url = url) }
        assertStatus(ModStatus.UNSUPPORTED) { proxied(bypass = listOf("10.0.0.0/8")) }
    }

    @Test
    fun authenticatesTunnelsBeforeAndAfterBeingAsked() {
        val target = secureServer()
        val heads = java.util.concurrent.CopyOnWriteArrayList<String>()
        val proxy = fixture.closeLater(RawServer { socket, first ->
            var head = first
            while ("Proxy-Authorization: Basic bWU6c2VjcmV0" !in head) {
                heads += head
                socket.send("HTTP/1.1 407 Auth\r\nProxy-Authenticate: Basic realm=\"p\"\r\nContent-Length: 0\r\n\r\n")
                head = RawServer.readHead(socket)
                if (head.isEmpty()) return@RawServer
            }
            heads += head
            java.net.Socket("127.0.0.1", target.port).use { upstream ->
                socket.send("HTTP/1.1 200 OK\r\n\r\n")
                val back = thread { runCatching { upstream.getInputStream().copyTo(socket.getOutputStream()) } }
                runCatching { socket.getInputStream().copyTo(upstream.getOutputStream()) }
                back.join()
            }
        })
        fun session(username: String?, password: String?) = fixture.session {
            copy(
                proxy = HttpProxyConfig.Manual(proxy.url, username, password, emptyList()),
                tls = tls.copy(extraCaPem = listOf(authority.certificatePem().toByteArray())),
            )
        }
        assertEquals(200, target.fetch(session("me", "secret")).status)
        assertEquals(1, heads.size)
        fixture.events.onEvent = { event -> if (event is AuthChallenge) answer(event, "me", "secret") }
        assertEquals(200, target.fetch(session(null, null)).status)
        assertEquals(HttpAuthChallengeKind.Proxy, fixture.events.challenges.single().kind)
        assertTrue(heads.all { it.startsWith("CONNECT localhost:${target.port} ") })
    }

    private fun answer(challenge: AuthChallenge, username: String, password: String) = fixture.engine.respondAuthChallenge(
        challenge.challengeId,
        AuthChallengeDecision(HttpAuthDecisionKind.UseCredential, username, password),
    )

    @Test
    fun asksForCredentialsAndReusesThem() {
        fixture.route = { r ->
            if (r.getHeader("Authorization") == "Basic bWU6c2VjcmV0") MockResponse().setBody(r.body) else {
                MockResponse().setResponseCode(401).setHeader("WWW-Authenticate", "Basic realm=\"area\"")
            }
        }
        val passwords = ArrayDeque(listOf("wrong", "secret"))
        fixture.events.onEvent = { event -> if (event is AuthChallenge) answer(event, "me", passwords.removeFirst()) }
        val post: HttpRequest.() -> HttpRequest = { copy(method = HttpMethod.Post, body = "again".toByteArray()) }
        assertEquals("again", fixture.get(edit = post).body.decodeToString())
        val asked = fixture.events.challenges
        assertEquals(listOf(0, 1), asked.map { it.previousFailureCount })
        assertEquals("area", asked[0].realm)
        assertEquals(fixture.server.port, asked[0].port.toInt() and 0xFFFF)
        assertEquals(HttpAuthChallengeKind.Basic, asked[0].kind)
        assertEquals("again", fixture.get(edit = post).body.decodeToString())
        assertEquals(2, asked.size)
        assertStatus(ModStatus.NOT_FOUND) { answer(asked[0], "a", "b") }
    }

    @Test
    fun respectsTheOtherDecisions() {
        fixture.route = { MockResponse().setResponseCode(401).setHeader("WWW-Authenticate", "Basic realm=\"a\"").setBody("no") }
        for ((decision, expected) in listOf(
            HttpAuthDecisionKind.Reject to null,
            HttpAuthDecisionKind.PerformDefaultHandling to null,
            HttpAuthDecisionKind.CancelProtectionSpace to ModStatus.CANCELLED,
        )) {
            fixture.events.onEvent = { event ->
                if (event is AuthChallenge) fixture.engine.respondAuthChallenge(event.challengeId, AuthChallengeDecision(decision))
            }
            if (expected != null) assertStatus(expected) { fixture.get() } else assertEquals("no", fixture.get().body.decodeToString())
        }
        // Unanswered: the caller gets the server's answer instead of a timeout.
        fixture.events.onEvent = {}
        assertEquals(401, fixture.get { copy(timeoutMs = 800) }.status)
        fixture.route = { MockResponse().setResponseCode(401).setHeader("WWW-Authenticate", "Negotiate") }
        val before = fixture.events.challenges.size
        assertEquals(401, fixture.get().status)
        assertEquals(before, fixture.events.challenges.size)
    }

    @Test
    fun closingASessionEndsAnOpenChallenge() {
        fixture.route = { MockResponse().setResponseCode(401).setHeader("WWW-Authenticate", "Basic realm=\"a\"") }
        val session = fixture.session()
        val ended = CountDownLatch(1)
        var status = 0
        fixture.engine.send(session, HttpRequest(url = fixture.url())) { code, _ -> status = code; ended.countDown() }
        eventually { fixture.events.challenges.isNotEmpty() }
        fixture.engine.closeSession(session)
        ended.await()
        assertEquals(ModStatus.CANCELLED.code, status)
    }

    @Test
    fun answersDigestChallenges() {
        // The example of RFC 7616 §3.9.1, with this client's own nonce.
        fixture.route = { r ->
            val sent = r.getHeader("Authorization")
            if (sent == null) {
                MockResponse().setResponseCode(401)
                    .addHeader("WWW-Authenticate", "Basic realm=\"http-auth@example.org\"")
                    .addHeader("WWW-Authenticate", "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm=SHA-256, nonce=\"7ypf/xlj9XXwfDPEoM4URrv\", opaque=\"FQhe/qaU925kfnzjCev0ciny\"")
            } else {
                val field = { name: String -> Regex("$name=\"?([^\",]+)").find(sent)!!.groupValues[1] }
                fun hash(text: String) = java.security.MessageDigest.getInstance("SHA-256").digest(text.toByteArray()).joinToString("") { "%02x".format(it) }
                val a1 = hash("Mufasa:http-auth@example.org:Circle of Life")
                val a2 = hash("GET:/dir/index.html?q=1")
                val expected = hash("$a1:${field("nonce")}:${field("nc")}:${field("cnonce")}:auth:$a2")
                MockResponse().setResponseCode(if (field("response") == expected && field("uri") == "/dir/index.html?q=1") 200 else 403)
            }
        }
        fixture.events.onEvent = { event -> if (event is AuthChallenge) answer(event, "Mufasa", "Circle of Life") }
        assertEquals(200, fixture.get("/dir/index.html?q=1").status)
        assertEquals(HttpAuthChallengeKind.Digest, fixture.events.challenges.single().kind)
    }

    private fun network(vararg capabilities: Int, transport: Int = NetworkCapabilities.TRANSPORT_WIFI) {
        val connectivity = fixture.context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val state = ShadowNetworkCapabilities.newInstance()
        shadowOf(state).addTransportType(transport)
        capabilities.forEach { shadowOf(state).addCapability(it) }
        shadowOf(connectivity).setNetworkCapabilities(connectivity.activeNetwork, state)
    }

    @Test
    fun enforcesNetworkConstraints() {
        val internet = NetworkCapabilities.NET_CAPABILITY_INTERNET
        val unmetered = NetworkCapabilities.NET_CAPABILITY_NOT_METERED
        val base = Session.standardConfig.constraints
        val noCellular = fixture.session { copy(constraints = base.copy(allowsCellular = false)) }
        val noExpensive = fixture.session { copy(constraints = base.copy(allowsExpensive = false)) }
        network(internet, unmetered)
        assertEquals(200, fixture.get(session = noCellular).status)
        assertEquals(200, fixture.get(session = noExpensive).status)
        network(internet)
        assertEquals(200, fixture.get(session = noCellular).status)
        assertStatus(ModStatus.IO_ERROR) { fixture.get(session = noExpensive) }
        network(internet, unmetered, transport = NetworkCapabilities.TRANSPORT_CELLULAR)
        assertStatus(ModStatus.IO_ERROR) { fixture.get(session = noCellular) }
        assertEquals(200, fixture.get(session = noExpensive).status)
        assertEquals(200, fixture.get().status)
        assertStatus(ModStatus.UNSUPPORTED) {
            fixture.session { copy(constraints = base.copy(allowsCellular = false), proxy = HttpProxyConfig.Manual("socks5://p", null, null, emptyList())) }
        }

        val patient = fixture.session { copy(constraints = base.copy(allowsCellular = false, waitsForConnectivity = true)) }
        assertStatus(ModStatus.IO_ERROR) { fixture.get(session = patient) { copy(timeoutMs = 300) } }
        thread {
            Thread.sleep(300)
            network(internet, unmetered)
        }
        assertEquals(200, fixture.get(session = patient).status)
    }
}
