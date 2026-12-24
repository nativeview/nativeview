package io.github.nativeview.http

import android.util.AtomicFile
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HttpCacheConfig
import io.github.nativeview.hybrid.HttpCachePolicy
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpResponse
import okhttp3.CacheControl
import okhttp3.Headers
import okio.ByteString.Companion.encodeUtf8
import java.io.File
import java.io.FileNotFoundException

/** Unix milliseconds of an HTTP date, or `null` when it is not one. */
internal fun httpDate(value: String): Long? =
    Headers.Builder().addUnsafeNonAscii("Date", value).build().getDate("Date")?.time

internal fun List<HttpHeader>.value(name: String): String? = firstOrNull { it.name.equals(name, ignoreCase = true) }?.value

/** What the cache knows about a request. */
internal sealed interface CacheLookup {
    data object Miss : CacheLookup

    class Hit(val response: HttpResponse) : CacheLookup

    /** Stored, but the server has to confirm it by answering [conditions] with `304`. */
    class Stale(val response: HttpResponse, val conditions: List<HttpHeader>) : CacheLookup
}

/**
 * RFC 9111 response cache of one session, in memory and optionally on disk.
 *
 * OkHttp's own cache cannot serve this contract: it has no memory-only mode, and its
 * `only-if-cached` still withholds stored `no-cache` and `must-revalidate` entries.
 */
internal class ResponseCache(private val config: HttpCacheConfig) {
    private class Entry(
        val vary: List<HttpHeader>,
        val storedAt: Long,
        val freshUntil: Long,
        val revalidate: Boolean,
        val response: HttpResponse,
    ) {
        val size = response.body.size + response.headers.sumOf { it.name.length + it.value.length } + response.finalUrl.length

        fun matches(headers: List<HttpHeader>) = vary.all { combined(headers, it.name) == it.value }

        fun isFresh(now: Long) = !revalidate && now in storedAt until freshUntil
    }

    private val memory = LinkedHashMap<String, List<Entry>>(16, 0.75f, true)
    private var memoryBytes = 0L
    private val directory = config.diskPath?.takeIf { config.diskCapacityBytes != 0L }?.let(::File)

    /** [headers] are the ones about to be sent, so `Vary` compares like with like. */
    fun lookup(method: String, url: String, headers: List<HttpHeader>, policy: HttpCachePolicy): CacheLookup {
        val control = control(headers)
        val skips = policy == HttpCachePolicy.ReloadIgnoringCache || policy == HttpCachePolicy.NoStore
        if (skips || !isCacheable(method) || control.noStore || headers.any { it.name.lowercase() in callerConditions }) {
            return CacheLookup.Miss
        }
        val key = "$method $url"
        val entry = synchronized(this) { entries(key) }.firstOrNull { it.matches(headers) } ?: return CacheLookup.Miss
        if (policy == HttpCachePolicy.ReturnCacheElseLoad || policy == HttpCachePolicy.ReturnCacheDontLoad) {
            return CacheLookup.Hit(entry.response)
        }
        val now = System.currentTimeMillis()
        val tooOld = control.maxAgeSeconds >= 0 && now - entry.storedAt >= control.maxAgeSeconds * 1000L
        if (!control.noCache && !tooOld && entry.isFresh(now)) return CacheLookup.Hit(entry.response)
        val conditions = listOfNotNull(
            entry.response.headers.value("ETag")?.let { HttpHeader("If-None-Match", it) },
            entry.response.headers.value("Last-Modified")?.let { HttpHeader("If-Modified-Since", it) },
        )
        return if (conditions.isEmpty()) CacheLookup.Miss else CacheLookup.Stale(entry.response, conditions)
    }

    fun store(
        method: String,
        url: String,
        headers: List<HttpHeader>,
        response: HttpResponse,
        requestedAt: Long,
        policy: HttpCachePolicy,
    ) {
        if (!isCacheable(method)) {
            if (method != "OPTIONS" && method != "TRACE" && response.status in 200..399) invalidate(url)
            return
        }
        val control = control(response.headers)
        val vary = response.headers.filter { it.name.equals("Vary", true) }
            .flatMap { it.value.split(',') }.map { it.trim().lowercase() }.filter { it.isNotEmpty() }.distinct()
        if (policy == HttpCachePolicy.NoStore || control.noStore || control(headers).noStore || "*" in vary) return
        if (response.status !in cacheableStatuses || headers.any { it.name.lowercase() in callerConditions }) return

        val now = System.currentTimeMillis()
        val fresh = lifetime(response.headers, control, now) - age(response.headers, requestedAt, now)
        if (fresh <= 0 && response.headers.value("ETag") == null && response.headers.value("Last-Modified") == null) return
        val entry = Entry(
            vary = vary.map { HttpHeader(it, combined(headers, it)) },
            storedAt = now,
            freshUntil = now + fresh.coerceAtLeast(0),
            revalidate = control.noCache,
            response = response.copy(metrics = null),
        )
        val key = "$method $url"
        synchronized(this) { replace(key, entries(key).filter { it.vary != entry.vary } + entry) }
    }

    /** The stored response updated with the headers of a `304`. */
    fun confirm(stale: HttpResponse, notModified: List<HttpHeader>): HttpResponse {
        val updated = notModified.filterNot { it.name.equals("Content-Length", true) }
        return stale.copy(headers = stale.headers.filter { updated.value(it.name) == null } + updated)
    }

    fun clear() = synchronized(this) {
        memory.clear()
        memoryBytes = 0
        directory?.listFiles { file -> file.name.endsWith(SUFFIX) }?.forEach { it.delete() }
        Unit
    }

    private fun invalidate(url: String) = synchronized(this) {
        for (key in listOf("GET $url", "HEAD $url")) replace(key, emptyList())
    }

    private fun entries(key: String): List<Entry> = memory[key] ?: readFile(key).also { if (it.isNotEmpty()) remember(key, it) }

    private fun replace(key: String, entries: List<Entry>) {
        memory.remove(key)?.let { old -> memoryBytes -= old.sumOf { it.size } }
        if (entries.isNotEmpty()) remember(key, entries)
        writeFile(key, entries)
    }

    private fun remember(key: String, entries: List<Entry>) {
        val size = entries.sumOf { it.size }
        if (size.toULong() > config.memoryCapacityBytes.toULong()) return
        memory[key] = entries
        memoryBytes += size
        val oldest = memory.entries.iterator()
        while (memoryBytes.toULong() > config.memoryCapacityBytes.toULong() && oldest.hasNext()) {
            memoryBytes -= oldest.next().value.sumOf { it.size }
            oldest.remove()
        }
    }

    private fun file(key: String) = directory?.let { File(it, key.encodeUtf8().sha256().hex() + SUFFIX) }

    private fun readFile(key: String): List<Entry> {
        val file = file(key) ?: return emptyList()
        return try {
            val r = WireCodec.Reader(AtomicFile(file).readFully())
            val entries = List(r.readCount()) {
                Entry(
                    vary = List(r.readCount()) { HttpHeader.decodeWire(r) },
                    storedAt = r.readI64(),
                    freshUntil = r.readI64(),
                    revalidate = r.readBool(),
                    response = HttpResponse.decodeWire(r),
                )
            }
            // The least recently used file goes first when the disk budget is exceeded.
            file.setLastModified(System.currentTimeMillis())
            entries
        } catch (_: FileNotFoundException) {
            emptyList()
        } catch (_: DirectException) {
            file.delete()
            emptyList()
        }
    }

    private fun writeFile(key: String, entries: List<Entry>) {
        val file = file(key) ?: return
        if (entries.isEmpty()) {
            file.delete()
            return
        }
        val w = WireCodec.Writer()
        w.putU32(entries.size)
        for (entry in entries) {
            w.putU32(entry.vary.size)
            entry.vary.forEach { it.encodeWire(w) }
            w.putI64(entry.storedAt)
            w.putI64(entry.freshUntil)
            w.putBool(entry.revalidate)
            entry.response.encodeWire(w)
        }
        try {
            AtomicFile(file).replace(w.toByteArray())
        } catch (_: java.io.IOException) {
            // A full disk only costs the cache entry.
            file.delete()
        }
        val files = directory?.listFiles { it -> it.name.endsWith(SUFFIX) }.orEmpty().sortedBy { it.lastModified() }
        var total = files.sumOf { it.length() }
        for (old in files) {
            if (total.toULong() <= config.diskCapacityBytes.toULong()) break
            total -= old.length()
            old.delete()
        }
    }

    companion object {
        private const val SUFFIX = ".nvcache"
        private val callerConditions =
            setOf("range", "if-range", "if-match", "if-none-match", "if-modified-since", "if-unmodified-since")
        private val cacheableStatuses = setOf(200, 203, 204, 300, 301, 404, 405, 410, 414, 501)

        /** `null` when the session has no room to store anything. */
        fun of(config: HttpCacheConfig): ResponseCache? {
            val disk = config.diskCapacityBytes != 0L && config.diskPath != null
            return if (config.memoryCapacityBytes == 0L && !disk) null else ResponseCache(config)
        }

        private fun isCacheable(method: String) = method == "GET" || method == "HEAD"

        private fun control(headers: List<HttpHeader>): CacheControl {
            val relevant = Headers.Builder()
            headers.filter { it.name.equals("Cache-Control", true) || it.name.equals("Pragma", true) }
                .forEach { relevant.addUnsafeNonAscii(it.name, it.value) }
            return CacheControl.parse(relevant.build())
        }

        private fun combined(headers: List<HttpHeader>, name: String) =
            headers.filter { it.name.equals(name, true) }.joinToString(", ") { it.value.trim() }

        private fun lifetime(headers: List<HttpHeader>, control: CacheControl, now: Long): Long {
            if (control.maxAgeSeconds >= 0) return control.maxAgeSeconds * 1000L
            val expires = headers.value("Expires")?.let(::httpDate) ?: return 0
            return expires - (headers.value("Date")?.let(::httpDate) ?: now)
        }

        private fun age(headers: List<HttpHeader>, requestedAt: Long, now: Long): Long {
            val apparent = headers.value("Date")?.let(::httpDate)?.let { now - it } ?: 0
            val reported = (headers.value("Age")?.trim()?.toLongOrNull() ?: 0).coerceIn(0, Int.MAX_VALUE.toLong()) * 1000
            return maxOf(apparent, reported + (now - requestedAt), 0)
        }
    }
}
