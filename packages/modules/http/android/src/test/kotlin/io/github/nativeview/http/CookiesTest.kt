package io.github.nativeview.http

import android.webkit.CookieManager
import android.webkit.ValueCallback
import android.webkit.WebView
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
import java.io.File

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
    fun sessionsWithOneFileShareItsCookies() {
        val file = fixture.file("cookies/shared")
        fun open(path: String) = fixture.session { copy(cookies = HttpCookieConfig(mode = HttpCookieMode.Persistent, storagePath = path)) }
        val first = open(file.path)
        val second = open(File(file.parentFile, "../cookies/shared").path)
        fun set(session: Long, name: String) =
            fixture.engine.setCookie(session, fixture.url(), HttpCookie(name = name, value = "1", maxAgeSecs = 1000))
        fun names(session: Long) = fixture.engine.getCookies(session, fixture.url()).map { it.name }
        set(first, "a")
        set(second, "b")
        assertEquals(listOf("a", "b"), names(first))
        fixture.engine.closeSession(first)
        set(second, "c")
        fixture.engine.closeSession(second)
        val third = open(file.path)
        assertEquals(listOf("a", "b", "c"), names(third))
        fixture.engine.closeSession(third)
    }

    @Test
    fun aClosedJarLeavesTheFileToItsSuccessor() {
        val file = fixture.file("cookies/closed")
        val old = CookieJar.open(file)
        old.close()
        val current = CookieJar.open(file)
        current.receive(secure, listOf("a=1; Max-Age=1000"))
        old.receive(secure, listOf("late=1; Max-Age=1000"))
        old.clear()
        current.close()
        assertEquals("a=1", CookieJar.open(file).also { it.close() }.header(secure))
    }

    @Test
    fun aFullDiskDoesNotFailTheResponse() {
        val blocked = File(fixture.file("a-file", byteArrayOf(1)), "cookies")
        val session = fixture.session { copy(cookies = HttpCookieConfig(mode = HttpCookieMode.Persistent, storagePath = blocked.path)) }
        fixture.route = { MockResponse().addHeader("Set-Cookie: a=1; Max-Age=1000") }
        assertEquals(200, fixture.get(session = session).status)
        assertEquals("a", fixture.engine.getCookies(session, fixture.url()).single().name)
        // An app that sets a cookie itself learns that it was not stored.
        assertStatus(ModStatus.IO_ERROR) { fixture.engine.setCookie(session, fixture.url(), HttpCookie(name = "b", value = "1", maxAgeSecs = 9)) }
    }

    @Test
    fun boundsWhatItKeeps() {
        jar.receive(secure, listOf("kept=1; Secure; Path=/", "large=${"x".repeat(4092)}; Path=/"))
        assertEquals("kept=1", jar.header(secure))
        jar.receive(plain, List(300) { "n$it=1; Path=/" })
        val names = jar.matching(secure).map { it.name }
        assertEquals(180, names.size)
        assertEquals(listOf("kept", "n121", "n299"), listOf(names[0], names[1], names.last()))
        for (site in 0 until 40) jar.receive("https://site$site.test/".toHttpUrl(), List(100) { "n$it=1" })
        assertTrue(jar.matching("https://site0.test/".toHttpUrl()).isEmpty())
        assertEquals(100, jar.matching("https://site39.test/".toHttpUrl()).size)
        assertEquals("kept", jar.matching(secure).single().name)
    }

    /** Scopes cookies by domain and path as Chromium does, and like its older versions lets `http://` set any. */
    @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
    private class Browser : CookieManager() {
        private data class Stored(val name: String, val value: String, val domain: String?, val host: String, val path: String, val secure: Boolean)

        private val stored = mutableListOf<Stored>()

        override fun setCookie(url: String, value: String) {
            val target = url.toHttpUrl()
            val cookie = checkNotNull(parseCookie(target, value))
            val next = Stored(cookie.name, cookie.value, cookie.domain, target.host, cookie.path ?: "/", cookie.secure)
            stored.removeAll { it.copy(value = "", secure = false) == next.copy(value = "", secure = false) }
            stored += next
        }

        override fun getCookie(url: String): String {
            val target = url.toHttpUrl()
            return stored.filter {
                (target.isHttps || !it.secure) && (target.host == it.host || target.host.endsWith(".${it.domain}") || target.host == it.domain) &&
                    (target.encodedPath + "/").startsWith(it.path.removeSuffix("/") + "/")
            }.joinToString("; ") { "${it.name}=${it.value}" }
        }

        override fun setAcceptCookie(accept: Boolean) = Unit
        override fun acceptCookie() = true
        override fun setAcceptThirdPartyCookies(webview: WebView?, accept: Boolean) = Unit
        override fun acceptThirdPartyCookies(webview: WebView?) = true
        override fun setCookie(url: String, value: String, callback: ValueCallback<Boolean>?) = setCookie(url, value)
        override fun removeSessionCookie() = Unit
        override fun removeSessionCookies(callback: ValueCallback<Boolean>?) = Unit
        override fun removeAllCookie() = stored.clear()
        override fun removeAllCookies(callback: ValueCallback<Boolean>?) = stored.clear()
        override fun hasCookies() = stored.isNotEmpty()
        override fun removeExpiredCookie() = Unit
        override fun flush() = Unit
    }

    @Test
    fun plainHttpCannotTouchSecureCookiesOfTheWebViewAtAnyPath() {
        val manager = Browser()
        val cookies = WebViewCookies(manager)
        val site = "http://shop.example.com/".toHttpUrl()
        manager.setCookie("https://shop.example.com/", "sid=real; Path=/admin; Secure")
        manager.setCookie("https://example.com/", "wide=real; Path=/; Secure")
        cookies.receive(site, listOf("sid=forged; Path=/admin", "sid=forged; Path=/admin/deep", "wide=forged; Domain=example.com; Path=/"))
        assertEquals("sid=real", manager.getCookie("https://shop.example.com/admin/deep"))
        assertEquals("wide=real", manager.getCookie("https://example.com/"))
        assertStatus(ModStatus.INVALID_ARG) { cookies.set(site, HttpCookie(name = "sid", value = "x", path = "/admin")) }
        // Another path or name is no attack.
        cookies.receive(site, listOf("sid=other; Path=/shop", "mine=1; Path=/"))
        assertEquals("sid=other; mine=1", manager.getCookie("https://shop.example.com/shop"))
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
