package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.NvHttpPolicy
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpRedirectPolicy
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpSchemePolicy
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.HttpTracePropagation
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.security.SecureRandom

/** Validation and header rules shared by requests, streams, and transfers. */
internal object RequestRules {
    /** Credentials and validators that belong to the origin they were set for. */
    private val originBound = setOf(
        "authorization", "proxy-authorization", "cookie",
        "range", "if-range", "if-none-match", "if-modified-since",
    )
    private val bodyBound = setOf("content-type", "content-length", "content-encoding", "content-language")
    private val idempotent = setOf("GET", "HEAD", "PUT", "DELETE", "OPTIONS", "TRACE", "PROPFIND", "REPORT")
    private val random = SecureRandom()

    fun url(raw: String, policy: HttpSchemePolicy): HttpUrl {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) throw invalid("the URL is empty")
        if (trimmed.any { it <= ' ' || it == '\u007f' }) throw invalid("the URL contains whitespace or control characters")
        val url = trimmed.toHttpUrlOrNull()
        if (url == null) {
            val scheme = trimmed.substringBefore(':', "")
            if (scheme.isNotEmpty() && !scheme.equals("http", true) && !scheme.equals("https", true)) {
                throw failure(ModStatus.PERMISSION_DENIED, "unsupported URL scheme '$scheme'")
            }
            throw invalid("invalid URL")
        }
        return checked(url, policy)
    }

    /** Applies the rules every requested and redirected URL has to satisfy. */
    fun checked(url: HttpUrl, policy: HttpSchemePolicy): HttpUrl {
        if (url.toString().toByteArray().size > NvHttpPolicy.MAX_URL_BYTES) throw invalid("the URL is too long")
        if (url.username.isNotEmpty() || url.password.isNotEmpty()) throw invalid("URLs must not contain credentials")
        val permitted = url.isHttps || when (policy) {
            HttpSchemePolicy.HttpAndHttps -> true
            HttpSchemePolicy.HttpsOnly -> false
            HttpSchemePolicy.HttpsOrLoopbackHttp -> isLoopback(url.host)
        }
        if (!permitted) throw failure(ModStatus.PERMISSION_DENIED, "http:// is not permitted for '${url.host}'")
        return url
    }

    /** `HttpUrl` canonicalizes IPv4 shorthands, so a textual check is exact. */
    private fun isLoopback(host: String) = host == "localhost" || host == "::1" ||
        (host.startsWith("127.") && host.all { it == '.' || it.isDigit() })

    fun method(standard: HttpMethod, custom: String?): String {
        if (custom == null) return standard.name.uppercase()
        val token = custom.trim()
        if (!isToken(token)) throw invalid("invalid HTTP method")
        return token
    }

    fun validate(header: HttpHeader) {
        if (!isToken(header.name)) throw invalid("invalid header name")
        if (header.value.any { it == '\r' || it == '\n' || it == '\u0000' }) {
            throw invalid("header '${header.name}' contains a line break")
        }
    }

    private fun isToken(text: String) =
        text.isNotEmpty() && text.all { it in '!'..'~' && it !in "()<>@,;:\\\"/[]?={}" }

    /** Request headers completed with the session's defaults, user agent, and trace context. */
    fun headers(own: List<HttpHeader>, config: HttpSessionConfig): List<HttpHeader> {
        own.forEach(::validate)
        val merged = own.toMutableList()
        fun addMissing(header: HttpHeader) {
            if (!merged.has(header.name)) merged += header
        }
        config.defaultHeaders.forEach { header ->
            // A repeated default header stays repeated; only the request's own headers replace it.
            if (!own.has(header.name)) merged += header
        }
        config.userAgent?.takeIf { it.isNotEmpty() }?.let { addMissing(HttpHeader("User-Agent", it)) }
        if (config.tracePropagation == HttpTracePropagation.W3cTraceContext) {
            addMissing(HttpHeader("traceparent", traceparent()))
        }
        return merged
    }

    fun List<HttpHeader>.has(name: String) = any { it.name.equals(name, ignoreCase = true) }

    fun withoutOriginBound(headers: List<HttpHeader>) = headers.filterNot { it.name.lowercase() in originBound }

    fun withoutBodyHeaders(headers: List<HttpHeader>) = headers.filterNot { it.name.lowercase() in bodyBound }

    fun isIdempotent(method: String) = method.uppercase() in idempotent

    fun sameOrigin(a: HttpUrl, b: HttpUrl) = a.scheme == b.scheme && a.host == b.host && a.port == b.port

    /** Redirect hops to follow, or `null` to return 3xx responses to the caller. */
    fun redirectHops(req: HttpRequest, config: HttpSessionConfig): Long? =
        when (val policy = req.redirectPolicyOverride ?: config.redirectPolicy.takeIf { req.followRedirects }) {
            is HttpRedirectPolicy.Follow -> policy.maxHops.unsigned
            HttpRedirectPolicy.Manual, null -> null
        }

    private fun traceparent(): String {
        fun hex(count: Int): String {
            val bytes = ByteArray(count)
            // The all-zero identifier is reserved.
            do random.nextBytes(bytes) while (bytes.all { it == 0.toByte() })
            return bytes.joinToString("") { "%02x".format(it) }
        }
        return "00-${hex(16)}-${hex(8)}-01"
    }
}
