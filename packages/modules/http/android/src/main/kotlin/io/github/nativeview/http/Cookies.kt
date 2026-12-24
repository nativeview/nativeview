package io.github.nativeview.http

import android.util.AtomicFile
import android.util.AndroidRuntimeException
import android.webkit.CookieManager
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HttpCookie
import io.github.nativeview.hybrid.HttpCookieConfig
import io.github.nativeview.hybrid.HttpCookieMode
import io.github.nativeview.hybrid.HttpCookieSameSite
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

/** Cookies of one session. */
internal interface Cookies {
    /** The `Cookie` header value for [url]. */
    fun header(url: HttpUrl): String? = matching(url).takeIf { it.isNotEmpty() }?.joinToString("; ") { "${it.name}=${it.value}" }

    fun matching(url: HttpUrl): List<HttpCookie>

    /** Stores `Set-Cookie` header values received from [url]. */
    fun receive(url: HttpUrl, setCookies: List<String>)

    fun set(url: HttpUrl, cookie: HttpCookie)

    fun clear()

    /** The session that opened the cookies has closed. */
    fun close() = Unit

    companion object {
        /** `null` when the session does not use cookies. */
        fun of(config: HttpCookieConfig, standardFile: () -> File): Cookies? = when (config.mode) {
            HttpCookieMode.Disabled -> null
            HttpCookieMode.Ephemeral -> CookieJar(null)
            HttpCookieMode.Persistent -> CookieJar.open(config.storagePath?.let(::File) ?: standardFile())
            HttpCookieMode.SharedWithWebView -> try {
                WebViewCookies(CookieManager.getInstance())
            } catch (e: AndroidRuntimeException) {
                throw unsupported("this device has no WebView: ${e.message}")
            }
        }
    }
}

/**
 * RFC 6265bis cookie storage.
 *
 * Accepts what browsers accept, which is wider than the server grammar and than OkHttp's own parser:
 * names such as `cart[id]` and values holding `=`, spaces, or JSON occur in practice.
 */
internal class CookieJar(file: File?) : Cookies {
    private class Entry(val cookie: HttpCookie, val hostOnly: Boolean, val order: Long) {
        val domain get() = cookie.domain.orEmpty()
        val path get() = cookie.path.orEmpty()

        fun expired(now: Long) = cookie.expiresUnixMs?.let { it <= now } == true

        fun matches(url: HttpUrl) = (url.isHttps || !cookie.secure) &&
            (if (hostOnly) url.host == domain else domainMatches(url.host, domain)) &&
            pathMatches(url.encodedPath, path)
    }

    private val storage = file?.let(::AtomicFile)

    /** Sessions that use this jar; without any left, a late response must not write over a newer jar's file. */
    private var users = 1
    private val entries = load()
    private var nextOrder = (entries.maxOfOrNull { it.order } ?: 0L) + 1

    override fun matching(url: HttpUrl): List<HttpCookie> = synchronized(this) {
        val now = System.currentTimeMillis()
        entries.removeAll { it.expired(now) }
        entries.filter { it.matches(url) }
            .sortedWith(compareByDescending<Entry> { it.path.length }.thenBy { it.order })
            .map { it.cookie }
    }

    override fun receive(url: HttpUrl, setCookies: List<String>) = synchronized(this) {
        // `count` rather than `any`: every cookie has to be stored.
        if (setCookies.count { raw -> store(url, parseCookie(url, raw)) } == 0) return
        try {
            save()
        } catch (_: IOException) {
            // A full disk must not fail the response; the cookies last until the process ends.
        }
    }

    override fun set(url: HttpUrl, cookie: HttpCookie) = synchronized(this) {
        if (!store(url, cookie)) throw invalid("the cookie is not valid for this URL")
        save()
    }

    override fun clear() = synchronized(this) {
        entries.clear()
        if (users > 0) storage?.delete()
        Unit
    }

    override fun close(): Unit = synchronized(shared) {
        synchronized(this) { users-- }
        if (users == 0) shared.values.remove(this)
    }

    private fun store(url: HttpUrl, cookie: HttpCookie?): Boolean {
        if (cookie == null || cookie.name.toByteArray().size + cookie.value.toByteArray().size > MAX_BYTES) return false
        val now = System.currentTimeMillis()
        if (!isValid(cookie.name) || '=' in cookie.name || !isValid(cookie.value) || cookie.name.isEmpty()) return false
        val domain = cookie.domain?.trim()?.removePrefix(".")?.lowercase().orEmpty()
        val hostOnly = domain.isEmpty() || (domain == url.host && isPublicSuffix(domain))
        if (!hostOnly && (!domainMatches(url.host, domain) || isPublicSuffix(domain))) return false
        val path = cookie.path ?: defaultPath(url)
        if (!path.startsWith('/') || !isValid(path)) return false
        if (cookie.name.startsWith("__Secure-", true) && !cookie.secure) return false
        if (cookie.name.startsWith("__Host-", true) && (!cookie.secure || !hostOnly || path != "/")) return false

        entries.removeAll { it.expired(now) }
        val scope = if (hostOnly) url.host else domain
        if (!url.isHttps && (cookie.secure || entries.any { it.hides(cookie.name, scope, path) })) return false
        val previous = entries.firstOrNull {
            it.cookie.name == cookie.name && it.domain == scope && it.hostOnly == hostOnly && it.path == path
        }
        val expires = cookie.maxAgeSecs?.let { age ->
            if (age <= 0) 0L else if (age > (Long.MAX_VALUE - now) / 1000) Long.MAX_VALUE else now + age * 1000
        } ?: cookie.expiresUnixMs
        val stored = cookie.copy(domain = scope, path = path, expiresUnixMs = expires, maxAgeSecs = null)
        val entry = Entry(stored, hostOnly, previous?.order ?: nextOrder++)
        entries.remove(previous)
        if (!entry.expired(now)) {
            entries += entry
            evict(entries.filter { it.domain == scope }, MAX_PER_DOMAIN)
            evict(entries, MAX_TOTAL)
        }
        return true
    }

    /** Drops the oldest beyond [limit], `Secure` ones last, so `http://` cannot push those out. */
    private fun evict(candidates: List<Entry>, limit: Int) {
        if (candidates.size <= limit) return
        val order = compareBy<Entry> { it.cookie.secure }.thenBy { it.order }
        entries.removeAll(candidates.sortedWith(order).take(candidates.size - limit).toSet())
    }

    /** RFC 6265bis §5.7: plain HTTP may neither replace nor shadow a `Secure` cookie. */
    private fun Entry.hides(name: String, scope: String, path: String) = cookie.secure && cookie.name == name &&
        (domainMatches(domain, scope) || domainMatches(scope, domain)) && pathMatches(path, this.path)

    private fun load(): MutableList<Entry> {
        val bytes = try {
            storage?.readFully() ?: return mutableListOf()
        } catch (_: FileNotFoundException) {
            return mutableListOf()
        }
        return try {
            val r = WireCodec.Reader(bytes)
            MutableList(r.readCount()) { Entry(HttpCookie.decodeWire(r), r.readBool(), r.readU64()) }
        } catch (_: DirectException) {
            // Written by a version with another cookie layout.
            mutableListOf()
        }
    }

    /** Cookies without an expiry end with the session, so they are never written. */
    private fun save() {
        val file = storage?.takeIf { users > 0 } ?: return
        val lasting = entries.filter { it.cookie.expiresUnixMs != null }
        val w = WireCodec.Writer()
        w.putU32(lasting.size)
        for (entry in lasting) {
            entry.cookie.encodeWire(w)
            w.putBool(entry.hostOnly)
            w.putU64(entry.order)
        }
        file.replace(w.toByteArray())
    }

    companion object {
        // What RFC 6265 asks for at least, and browsers keep per domain.
        private const val MAX_TOTAL = 3000
        private const val MAX_PER_DOMAIN = 180
        private const val MAX_BYTES = 4096
        private val shared = HashMap<File, CookieJar>()

        /** The one jar of [file]. Two would overwrite each other's cookies. */
        fun open(file: File): CookieJar = synchronized(shared) {
            val known = shared[file.canonicalFile]
            known?.also { synchronized(it) { it.users++ } } ?: CookieJar(file).also { shared[file.canonicalFile] = it }
        }

        /** Only bytes that would break the `Cookie` header are refused. */
        private fun isValid(text: String) = text == text.trim() && text.none { it < ' ' || it == '\u007f' || it == ';' }

        private fun domainMatches(host: String, domain: String) = host == domain ||
            (host.endsWith(".$domain") && !host.all { it.isDigit() || it == '.' } && ':' !in host)

        private fun pathMatches(path: String, prefix: String) =
            path == prefix || (path.startsWith(prefix) && (prefix.endsWith('/') || path[prefix.length] == '/'))

        private fun isPublicSuffix(domain: String) =
            "https://$domain/".toHttpUrlOrNull()?.let { it.topPrivateDomain() == null && !it.host.isAddress() } ?: true

        private fun String.isAddress() = ':' in this || all { it.isDigit() || it == '.' }
    }
}

private fun defaultPath(url: HttpUrl) = url.encodedPath.substringBeforeLast('/').ifEmpty { "/" }

/** Reads a `Set-Cookie` value; `null` when it has no name. */
internal fun parseCookie(url: HttpUrl, raw: String): HttpCookie? {
    val pair = raw.substringBefore(';')
    if ('=' !in pair) return null
    var cookie = HttpCookie(name = pair.substringBefore('=').trim(), value = pair.substringAfter('=').trim())
    for (attribute in raw.substringAfter(';', "").split(';')) {
        val value = attribute.substringAfter('=', "").trim()
        when (attribute.substringBefore('=').trim().lowercase()) {
            "domain" -> cookie = cookie.copy(domain = value.ifEmpty { null })
            "path" -> cookie = cookie.copy(path = value.takeIf { it.startsWith('/') } ?: defaultPath(url))
            "max-age" -> value.toLongOrNull()?.let { cookie = cookie.copy(maxAgeSecs = it) }
            "expires" -> httpDate(value)?.let { cookie = cookie.copy(expiresUnixMs = it) }
            "secure" -> cookie = cookie.copy(secure = true)
            "httponly" -> cookie = cookie.copy(httpOnly = true)
            "samesite" -> cookie = cookie.copy(
                sameSite = when (value.lowercase()) {
                    "strict" -> HttpCookieSameSite.Strict
                    "none" -> HttpCookieSameSite.CrossSite
                    else -> HttpCookieSameSite.Lax
                },
            )
        }
    }
    return cookie
}

/** The cookies of the app's `WebView`s. Android only exposes their names and values. */
internal class WebViewCookies(private val manager: CookieManager) : Cookies {
    override fun matching(url: HttpUrl): List<HttpCookie> {
        val open = if (url.isHttps) pairs(url.newBuilder().scheme("http").build()).toSet() else emptySet()
        return pairs(url).map { (name, value) ->
            HttpCookie(name = name, value = value, secure = url.isHttps && name to value !in open)
        }
    }

    override fun header(url: HttpUrl): String? = manager.getCookie(url.toString())?.takeIf { it.isNotEmpty() }

    override fun receive(url: HttpUrl, setCookies: List<String>) {
        val permitted = setCookies.filter { url.isHttps || !touchesSecure(url, it) }
        permitted.forEach { manager.setCookie(url.toString(), it) }
        if (permitted.isNotEmpty()) manager.flush()
    }

    override fun set(url: HttpUrl, cookie: HttpCookie) {
        val parts = listOf(cookie.name, cookie.value, cookie.domain.orEmpty(), cookie.path.orEmpty())
        if (cookie.name.isEmpty() || '=' in cookie.name || parts.any { p -> p.any { it < ' ' || it == ';' || it == '\u007f' } }) {
            throw invalid("the cookie contains characters that are not allowed")
        }
        val raw = buildString {
            append(cookie.name).append('=').append(cookie.value)
            cookie.domain?.let { append("; Domain=").append(it) }
            append("; Path=").append(cookie.path ?: "/")
            val age = cookie.maxAgeSecs ?: cookie.expiresUnixMs?.let { (it - System.currentTimeMillis()) / 1000 }
            age?.let { append("; Max-Age=").append(it) }
            if (cookie.secure) append("; Secure")
            if (cookie.httpOnly) append("; HttpOnly")
            append("; SameSite=").append(if (cookie.sameSite == HttpCookieSameSite.CrossSite) "None" else cookie.sameSite.name)
        }
        if (!url.isHttps && touchesSecure(url, raw)) throw invalid("http:// cannot set or replace a Secure cookie")
        manager.setCookie(url.toString(), raw)
        manager.flush()
    }

    override fun clear() {
        manager.removeAllCookies(null)
        manager.flush()
    }

    /** True when [raw] is `Secure` itself or names a cookie that only `https://` can see where [raw] would apply. */
    private fun touchesSecure(url: HttpUrl, raw: String): Boolean {
        val cookie = parseCookie(url, raw) ?: return false
        if (cookie.secure) return true
        val scope = url.newBuilder().encodedPath(cookie.path ?: defaultPath(url)).query(null)
        val hosts = listOfNotNull(url.host, cookie.domain?.removePrefix(".")?.lowercase()?.takeIf { url.host.endsWith(".$it") })
        return hosts.any { host ->
            fun visible(scheme: String, port: Int) =
                pairs(scope.scheme(scheme).host(host).port(port).build()).count { it.first == cookie.name }
            visible("https", 443) > visible("http", 80)
        }
    }

    private fun pairs(url: HttpUrl) = manager.getCookie(url.toString()).orEmpty().split(';')
        .filter { '=' in it }
        .map { it.substringBefore('=').trim() to it.substringAfter('=').trim() }
}

/** Replaces the file in one step, so a crash leaves the old or the new content. */
internal fun AtomicFile.replace(content: ByteArray) {
    baseFile.parentFile?.mkdirs()
    val out = startWrite()
    try {
        out.write(content)
        finishWrite(out)
    } catch (e: IOException) {
        failWrite(out)
        throw e
    }
}
