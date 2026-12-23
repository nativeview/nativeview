package io.github.nativeview.http

import android.webkit.CookieManager
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.HttpCookie
import io.github.nativeview.hybrid.HttpCookieConfig
import io.github.nativeview.hybrid.HttpCookieMode
import io.github.nativeview.hybrid.HttpCookieSameSite
import io.github.nativeview.hybrid.HttpHeader
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.mockwebserver.MockResponse
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CookiesTest {
    @get:Rule
    internal val fixture = Fixture()
    private val jar = CookieJar(null)
    private val secure = "https://shop.example.com/cart/view".toHttpUrl()
    private val plain = "http://shop.example.com/cart/view".toHttpUrl()

    @Test
    fun keepsCookiesAsTheyOccurInPractice() {
        val values = listOf("token=YWJjZA==", "cart[id]=7", "note=two words", """prefs={"a":1,"b":"c"}""", "name=grüße", "empty=")
        jar.receive(secure, values.map { "$it; Path=/" })
        assertEquals(values.joinToString("; "), jar.header(secure))

        fixture.route = { MockResponse().apply { values.forEach { addHeaderLenient("Set-Cookie", it) } } }
        fixture.get()
        fixture.get { copy(headers = listOf(HttpHeader("Cookie", "own=1"))) }
        val sent = fixture.requests.last().headers.values("Cookie").single()
        assertTrue(sent, sent.startsWith("own=1; token=YWJjZA==; cart[id]=7; note=two words; prefs={\"a\":1"))
    }

    @Test
    fun plainHttpCannotTouchSecureCookies() {
        jar.receive(secure, listOf("id=real; Secure; Path=/cart; Domain=example.com"))
        assertNull(jar.header(plain))
        val attacks = listOf(
            "id=forged; Secure; Path=/other",
            "id=forged; Path=/cart; Domain=example.com",
            "id=forged; Path=/cart",
            "id=forged; Path=/cart/view",
            "id=; Max-Age=0; Path=/cart; Domain=example.com",
        )
        jar.receive(plain, attacks)
        assertEquals("id=real", jar.header(secure))
        // Another name or an unrelated path is no attack.
        jar.receive(plain, listOf("id=other; Path=/elsewhere", "mine=1; Path=/"))
        assertEquals("id=real; mine=1", jar.header(secure))
        assertStatus(ModStatus.INVALID_ARG) { jar.set(plain, HttpCookie(name = "id", value = "x", path = "/cart")) }
        assertStatus(ModStatus.INVALID_ARG) { jar.set(plain, HttpCookie(name = "new", value = "x", secure = true)) }
        jar.receive(secure, listOf("id=renewed; Secure; Path=/cart; Domain=example.com"))
        assertEquals("id=renewed; mine=1", jar.header(secure))
    }

    @Test
    fun scopesByDomainAndPath() {
        jar.receive(secure, listOf("host=1; Path=/", "wide=1; Domain=.example.com; Path=/", "deep=1", "foreign=1; Domain=evil.com"))
        jar.receive(secure, listOf("suffix=1; Domain=com; Path=/"))
        fun names(url: String) = jar.matching(url.toHttpUrl()).map { it.name }
        assertEquals(listOf("deep", "host", "wide"), names("https://shop.example.com/cart"))
        assertEquals(listOf("deep", "host", "wide"), names("https://shop.example.com/cart/x"))
        assertEquals(listOf("host", "wide"), names("https://shop.example.com/cartoon"))
        assertEquals(listOf("wide"), names("https://example.com/cart"))
        assertEquals(emptyList<String>(), names("https://badexample.com/"))

        jar.receive("http://10.0.0.1/".toHttpUrl(), listOf("ip=1; Domain=0.0.1"))
        assertEquals(emptyList<String>(), names("http://10.0.0.1/"))
        jar.receive("http://localhost/".toHttpUrl(), listOf("local=1; Domain=localhost"))
        assertEquals(listOf("local"), names("http://localhost/"))
    }

    @Test
    fun readsAttributes() {
        jar.receive(secure, listOf("a=1; Path=/; Secure; HttpOnly; SameSite=Strict; Expires=Wed, 21 Oct 2099 07:28:00 GMT"))
        val cookie = jar.matching(secure).single()
        assertTrue(cookie.secure && cookie.httpOnly)
        assertEquals(HttpCookieSameSite.Strict, cookie.sameSite)
        assertEquals(4096250880000L, cookie.expiresUnixMs)
        jar.receive(secure, listOf("a=2; Path=/; Secure; Max-Age=9223372036854775807; Expires=Wed, 21 Oct 2015 07:28:00 GMT"))
        assertEquals(Long.MAX_VALUE, jar.matching(secure).single().expiresUnixMs)
        jar.receive(secure, listOf("a=3; Path=/; Max-Age=-1"))
        assertTrue(jar.matching(secure).isEmpty())
        jar.receive(secure, listOf("old=1; Expires=Wed, 21 Oct 2015 07:28:00 GMT", "novalue", "=noname", "__Host-a=1; Path=/", "__Secure-b=1"))
        assertTrue(jar.matching(secure).isEmpty())
        jar.receive(secure, listOf("__Host-a=1; Path=/; Secure"))
        assertEquals("__Host-a=1", jar.header(secure))
    }

    @Test
    fun persistsLastingCookiesOnly() {
        val file = fixture.file("cookies/jar")
        val config = HttpCookieConfig(mode = HttpCookieMode.Persistent, storagePath = file.path)
        fixture.route = {
            MockResponse().addHeader("Set-Cookie: lasting=1; Max-Age=1000").addHeader("Set-Cookie: passing=1")
        }
        val first = fixture.session { copy(cookies = config) }
        fixture.get(session = first)
        assertEquals(2, fixture.engine.getCookies(first, fixture.url()).size)
        fixture.engine.closeSession(first)

        val second = fixture.session { copy(cookies = config) }
        assertEquals(listOf("lasting"), fixture.engine.getCookies(second, fixture.url()).map { it.name })
        fixture.engine.clearCookies(second)
        assertFalse(file.exists())
        file.writeText("not a cookie jar")
        assertTrue(fixture.engine.getCookies(fixture.session { copy(cookies = config) }, fixture.url()).isEmpty())
    }

    @Test
    fun sessionsDoNotShareCookies() {
        fixture.route = { MockResponse().addHeader("Set-Cookie: a=1") }
        fixture.get()
        assertEquals(1, fixture.engine.getCookies(0, fixture.url()).size)
        assertTrue(fixture.engine.getCookies(fixture.session(), fixture.url()).isEmpty())
        val without = fixture.session { copy(cookies = HttpCookieConfig(mode = HttpCookieMode.Disabled)) }
        fixture.get(session = without)
        fixture.get(session = without)
        assertNull(fixture.requests.last().getHeader("Cookie"))
        assertStatus(ModStatus.UNSUPPORTED) { fixture.engine.setCookie(without, fixture.url(), HttpCookie(name = "a", value = "b")) }
    }

    @Test
    fun redirectsStoreAndSendCookiesPerHop() {
        fixture.route = { r ->
            if (r.path == "/") MockResponse().setResponseCode(302).setHeader("Location", "/next").addHeader("Set-Cookie: hop=1") else MockResponse()
        }
        fixture.get { copy(followRedirects = true) }
        assertEquals("hop=1", fixture.requests.last().getHeader("Cookie"))
    }

    @Test
    fun sharesCookiesWithTheWebView() {
        val manager = CookieManager.getInstance()
        val session = fixture.session { copy(cookies = HttpCookieConfig(mode = HttpCookieMode.SharedWithWebView)) }
        manager.setCookie(fixture.url(), "web=1")
        fixture.route = { MockResponse().addHeader("Set-Cookie: app=2") }
        fixture.get(session = session)
        assertEquals("web=1", fixture.requests.last().getHeader("Cookie"))
        assertTrue(manager.getCookie(fixture.url()).contains("app=2"))
        assertStatus(ModStatus.INVALID_ARG) {
            fixture.engine.setCookie(session, fixture.url(), HttpCookie(name = "a", value = "b; Domain=evil"))
        }
        assertStatus(ModStatus.INVALID_ARG) {
            fixture.engine.setCookie(session, fixture.url(), HttpCookie(name = "a", value = "b", secure = true))
        }
        fixture.engine.clearCookies(session)
        assertTrue(manager.getCookie(fixture.url()).isNullOrEmpty())
    }
}
