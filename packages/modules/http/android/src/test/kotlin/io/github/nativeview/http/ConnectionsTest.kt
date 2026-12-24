package io.github.nativeview.http

import android.net.NetworkCapabilities
import io.github.nativeview.host.WireCodec.ModStatus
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
import org.robolectric.annotation.Config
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
        // Other spellings of the host are pinned as well, not left unprotected.
        assertStatus(ModStatus.IO_ERROR) { server.fetch(pinned(" LocalHost. ", false, pin(visitor))) }
        assertStatus(ModStatus.INVALID_ARG) { pinned(" . ", false, pin(leaf)) }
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
    fun presentsTheIdentityToEngineSockets() {
        val pem = HttpClientIdentity.Pem(visitor.certificatePem().toByteArray(), visitor.privateKeyPkcs8Pem().toByteArray())
        val manager = Trust.identity(pem)
        val alias = checkNotNull(manager.chooseEngineClientAlias(arrayOf("RSA", "EC"), null, null))
        assertEquals(visitor.certificate, manager.getCertificateChain(alias).single())
        assertEquals(alias, manager.chooseClientAlias(arrayOf("EC_EC"), null, null))
        for (types in listOf(null, arrayOf("RSA"))) {
            assertNull(manager.chooseEngineClientAlias(types, null, null))
            assertNull(manager.chooseClientAlias(types, null, null))
        }
    }

    /** A server may append any certificate; one that vouches for nothing must not satisfy a pin. */
    @Test
    fun onlyTheVerifiedPathCountsForPins() {
        fun trusting(vararg anchors: HeldCertificate) = HandshakeCertificates.Builder()
            .apply { anchors.forEach { addTrustedCertificate(it.certificate) } }.build().trustManager
        val root = HeldCertificate.Builder().certificateAuthority(1).commonName("Root").build()
        val middle = HeldCertificate.Builder().certificateAuthority(0).commonName("Middle").signedBy(root).build()
        val server = HeldCertificate.Builder().addSubjectAlternativeName("a.test").signedBy(middle).build()
        val stranger = HeldCertificate.Builder().certificateAuthority(0).commonName("Stranger").build()
        val sent = arrayOf(server, middle, stranger, root).map { it.certificate }.toTypedArray()
        val systemPath = CombinedTrust(trusting(root), trusting(stranger)).checkServerTrusted(sent, "ECDHE_ECDSA", "a.test")
        assertEquals(listOf(server, middle, root).map { it.certificate }, systemPath)
        // The path ends at the session's own anchor, not at a root nobody trusts.
        val ownPath = CombinedTrust(trusting(stranger), trusting(middle)).checkServerTrusted(sent, "ECDHE_ECDSA", "a.test")
        assertEquals(listOf(server, middle).map { it.certificate }, ownPath)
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

    @Test
    fun enforcesNetworkConstraints() {
        val internet = NetworkCapabilities.NET_CAPABILITY_INTERNET
        val unmetered = NetworkCapabilities.NET_CAPABILITY_NOT_METERED
        val base = Session.standardConfig.constraints
        val noCellular = fixture.session { copy(constraints = base.copy(allowsCellular = false)) }
        val noExpensive = fixture.session { copy(constraints = base.copy(allowsExpensive = false)) }
        fixture.context.network(internet, unmetered)
        assertEquals(200, fixture.get(session = noCellular).status)
        assertEquals(200, fixture.get(session = noExpensive).status)
        fixture.context.network(internet)
        assertEquals(200, fixture.get(session = noCellular).status)
        assertStatus(ModStatus.IO_ERROR) { fixture.get(session = noExpensive) }
        fixture.context.network(internet, unmetered, transport = NetworkCapabilities.TRANSPORT_CELLULAR)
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
            fixture.context.network(internet, unmetered)
        }
        assertEquals(200, fixture.get(session = patient).status)
    }
}
