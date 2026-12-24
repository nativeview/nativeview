package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.HttpCacheConfig
import io.github.nativeview.hybrid.HttpCachePolicy
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import okhttp3.mockwebserver.MockResponse
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.atomic.AtomicInteger

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ResponseCacheTest {
    @get:Rule
    internal val fixture = Fixture()
    private val answers = AtomicInteger()

    private fun answer(vararg headers: String): MockResponse =
        MockResponse().setBody("body ${answers.incrementAndGet()}").apply { headers.forEach { addHeader(it) } }

    private fun body(path: String = "/", session: Long = 0, policy: HttpCachePolicy? = null, vararg headers: HttpHeader) =
        fixture.get(path, session) { copy(cachePolicyOverride = policy, headers = headers.toList()) }.body.decodeToString()

    @Test
    fun appliesEveryPolicy() {
        fixture.route = { answer("Cache-Control: max-age=60") }
        assertStatus(ModStatus.UNSUPPORTED) { body(policy = HttpCachePolicy.ReturnCacheDontLoad) }
        assertEquals("body 1", body())
        assertEquals("body 1", body())
        assertTrue(checkNotNull(fixture.get().metrics).fromCache)
        assertEquals("body 1", body(policy = HttpCachePolicy.ReturnCacheElseLoad))
        assertEquals("body 2", body(policy = HttpCachePolicy.NoStore))
        assertEquals("body 1", body())
        assertEquals("body 3", body(policy = HttpCachePolicy.ReloadIgnoringCache))
        assertEquals("body 3", body(policy = HttpCachePolicy.ReturnCacheDontLoad))
        fixture.engine.clearCache(0)
        assertEquals("body 4", body())
    }

    @Test
    fun returnsStoredEntriesWhateverTheirFreshness() {
        fixture.route = { answer("Cache-Control: no-cache, must-revalidate", "ETag: \"1\"") }
        body()
        assertEquals("body 1", body(policy = HttpCachePolicy.ReturnCacheDontLoad))
        assertEquals("body 1", body(policy = HttpCachePolicy.ReturnCacheElseLoad))
        assertEquals(1, fixture.requests.size)
    }

    @Test
    fun revalidatesStaleEntries() {
        fixture.route = { r ->
            if (r.getHeader("If-None-Match") == "\"v\"") {
                MockResponse().setResponseCode(304).setHeader("Cache-Control", "max-age=60").setHeader("X-New", "1")
            } else {
                answer("Cache-Control: max-age=0", "ETag: \"v\"")
            }
        }
        assertEquals("body 1", body())
        val confirmed = fixture.get()
        assertEquals(200, confirmed.status)
        assertEquals("body 1", confirmed.body.decodeToString())
        assertEquals("1", confirmed.headers.value("X-New"))
        assertEquals(2, fixture.requests.size)
        assertEquals("body 1", body())
        assertEquals(2, fixture.requests.size)
        // The caller's own condition gets the server's own answer.
        assertEquals(304, fixture.get { copy(headers = listOf(HttpHeader("If-None-Match", "\"v\""))) }.status)
    }

    @Test
    fun aRedirectDropsTheConditionsOfTheCache() {
        var moved = false
        fixture.route = { r ->
            when {
                r.path == "/other" -> if (r.getHeader("If-None-Match") != null) MockResponse().setResponseCode(304) else answer("ETag: \"v\"")
                moved -> MockResponse().setResponseCode(302).setHeader("Location", "/other")
                else -> answer("Cache-Control: max-age=0", "ETag: \"v\"")
            }
        }
        body()
        moved = true
        val response = fixture.get { copy(followRedirects = true) }
        assertEquals("\"v\"", fixture.requests[1].getHeader("If-None-Match"))
        assertEquals(200 to "body 2", response.status to response.body.decodeToString())
    }

    @Test
    fun spellingsOfOneUrlShareAnEntry() {
        fixture.route = { answer("Cache-Control: max-age=60") }
        val port = fixture.server.port
        val spellings = listOf("http://localhost:$port", "HTTP://LOCALHOST:$port/", " http://localhost:$port/#part")
        fun bodies() = spellings.map { fixture.get { copy(url = it) }.body.decodeToString() }
        assertEquals(List(3) { "body 1" }, bodies())
        fixture.get { copy(url = spellings[1], method = HttpMethod.Post, body = byteArrayOf(1)) }
        assertEquals(List(3) { "body 3" }, bodies())
    }

    @Test
    fun separatesVariants() {
        fixture.route = { r -> answer("Cache-Control: max-age=60", if (r.path == "/any") "Vary: *" else "Vary: X-Lang, Cookie") }
        val de = HttpHeader("X-Lang", "de")
        val en = HttpHeader("X-Lang", "en")
        assertEquals("body 1", body(headers = arrayOf(de)))
        assertEquals("body 2", body(headers = arrayOf(en)))
        assertEquals("body 1", body(headers = arrayOf(de)))
        assertEquals("body 2", body(headers = arrayOf(en)))
        assertEquals("body 3", body("/any"))
        assertEquals("body 4", body("/any"))
    }

    @Test
    fun storesOnlyWhatMayBeStored() {
        fixture.route = { r ->
            when (r.path) {
                "/private" -> answer("Cache-Control: no-store")
                "/error" -> answer("Cache-Control: max-age=60").setResponseCode(500)
                "/away" -> MockResponse().setResponseCode(302).setHeader("Location", "/target")
                "/aged" -> answer("Cache-Control: max-age=60", "Age: 100")
                else -> answer("Cache-Control: max-age=60")
            }
        }
        for (path in listOf("/private", "/error", "/aged")) {
            assertTrue(path, body(path) != body(path))
        }
        val before = fixture.requests.size
        repeat(2) { fixture.get("/away") { copy(followRedirects = true) } }
        assertEquals(before + 4, fixture.requests.size)
        body("/target", headers = arrayOf(HttpHeader("Range", "bytes=0-1")))
        assertEquals(before + 5, fixture.requests.size)
    }

    @Test
    fun writesInvalidate() {
        fixture.route = { answer("Cache-Control: max-age=60") }
        body()
        fixture.get { copy(method = HttpMethod.Post, body = byteArrayOf(1)) }
        assertEquals("body 3", body())
    }

    @Test
    fun survivesOnDiskWithinItsBudget() {
        val directory = fixture.file("http-cache")
        fixture.route = { r -> answer("Cache-Control: max-age=60").setBody(r.path + "x".repeat(4000)) }
        val config = HttpCacheConfig(diskCapacityBytes = 10_000, diskPath = directory.path)
        val first = fixture.session { copy(cache = config) }
        for (i in 1..4) {
            body("/$i", first)
            directory.listFiles()!!.forEach { it.setLastModified(it.lastModified() - 5000) }
        }
        assertTrue(directory.listFiles()!!.sumOf { it.length() } <= 10_000)
        fixture.engine.closeSession(first)
        val second = fixture.session { copy(cache = config) }
        val before = fixture.requests.size
        body("/4", second)
        assertEquals(before, fixture.requests.size)
        body("/1", second)
        assertEquals(before + 1, fixture.requests.size)
        directory.listFiles()!!.forEach { it.writeText("damaged") }
        body("/4", second)
        assertEquals(before + 2, fixture.requests.size)
        fixture.engine.clearCache(second)
        assertEquals(0, directory.listFiles()!!.size)
    }

    @Test
    fun evictsTheLeastRecentlyUsedFromMemory() {
        fixture.route = { answer("Cache-Control: max-age=60").setBody("x".repeat(4000)) }
        val session = fixture.session { copy(cache = HttpCacheConfig(memoryCapacityBytes = 10_000)) }
        for (path in listOf("/1", "/2", "/1", "/3")) body(path, session)
        val before = fixture.requests.size
        body("/1", session)
        assertEquals(before, fixture.requests.size)
        body("/2", session)
        assertEquals(before + 1, fixture.requests.size)
    }
}
