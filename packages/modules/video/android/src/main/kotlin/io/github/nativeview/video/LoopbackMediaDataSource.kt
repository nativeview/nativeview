package io.github.nativeview.video

import android.media.MediaDataSource
import android.net.Uri
import java.io.IOException
import java.io.InputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.charset.StandardCharsets

/**
 * [MediaDataSource] reading guest-proxy progressive MP4 byte ranges over a direct loopback
 * [Socket] to `127.0.0.1:<port>/<token>/media.mp4`.
 *
 * Avoids Android API 28+ `NetworkSecurityPolicy` cleartext HTTP blocks in `MediaHTTPConnection`
 * without relaxing the host app's manifest cleartext policy for any other domain.
 */
internal class LoopbackMediaDataSource(
    private val port: Int,
    private val path: String,
) : MediaDataSource() {
    private val stateLock = Any()
    @Volatile
    private var closed: Boolean = false
    private var cachedSize: Long = -1L
    private val openSockets = HashSet<Socket>()

    override fun getSize(): Long {
        if (closed) return -1L
        synchronized(stateLock) {
            if (closed) return -1L
            if (cachedSize >= 0L) return cachedSize
        }
        val size = withSocket { sock ->
            val req = "HEAD $path HTTP/1.1\r\nHost: 127.0.0.1:$port\r\nConnection: close\r\n\r\n"
            sock.getOutputStream().write(req.toByteArray(StandardCharsets.US_ASCII))
            sock.getOutputStream().flush()
            val (status, contentLength) = readResponseHead(sock.getInputStream())
            if (status != 200 || contentLength < 0L) {
                throw IOException("Loopback media HEAD failed with status=$status len=$contentLength")
            }
            contentLength
        }
        synchronized(stateLock) {
            if (closed) return -1L
            cachedSize = size
            return size
        }
    }

    override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        if (closed) return -1
        if (position < 0L || offset < 0 || size < 0 || offset > buffer.size || size > buffer.size - offset) {
            throw IllegalArgumentException("Invalid readAt bounds")
        }
        if (size == 0) return 0
        val total = getSize()
        if (total <= 0L || position >= total) return -1
        val want = minOf(size.toLong(), total - position).toInt()
        val end = position + want - 1L
        return withSocket { sock ->
            val req = "GET $path HTTP/1.1\r\nHost: 127.0.0.1:$port\r\n" +
                "Range: bytes=$position-$end\r\nConnection: close\r\n\r\n"
            sock.getOutputStream().write(req.toByteArray(StandardCharsets.US_ASCII))
            sock.getOutputStream().flush()
            val input = sock.getInputStream()
            val (status, _) = readResponseHead(input)
            if (status != 206 && !(status == 200 && position == 0L)) {
                throw IOException("Loopback media range GET failed with status=$status")
            }
            var totalRead = 0
            while (totalRead < want) {
                val n = input.read(buffer, offset + totalRead, want - totalRead)
                if (n < 0) break
                totalRead += n
            }
            if (totalRead == 0) -1 else totalRead
        }
    }

    override fun close() {
        val toClose = synchronized(stateLock) {
            if (closed) return
            closed = true
            openSockets.toList().also { openSockets.clear() }
        }
        for (sock in toClose) {
            runCatching { sock.close() }
        }
    }

    private inline fun <T> withSocket(block: (Socket) -> T): T {
        val sock = Socket()
        synchronized(stateLock) {
            if (closed) {
                runCatching { sock.close() }
                throw IOException("LoopbackMediaDataSource closed")
            }
            openSockets.add(sock)
        }
        try {
            sock.soTimeout = READ_TIMEOUT_MS
            sock.connect(InetSocketAddress("127.0.0.1", port), CONNECT_TIMEOUT_MS)
            return block(sock)
        } finally {
            synchronized(stateLock) { openSockets.remove(sock) }
            runCatching { sock.close() }
        }
    }

    private fun readResponseHead(input: InputStream): Pair<Int, Long> {
        val head = ByteArray(MAX_HEAD_BYTES)
        var len = 0
        while (len < MAX_HEAD_BYTES) {
            val b = input.read()
            if (b < 0) throw IOException("Unexpected EOF in HTTP response header")
            head[len++] = b.toByte()
            if (len >= 4 &&
                head[len - 4] == CR && head[len - 3] == LF &&
                head[len - 2] == CR && head[len - 1] == LF
            ) {
                val text = String(head, 0, len - 4, StandardCharsets.US_ASCII)
                val lines = text.split("\r\n")
                val statusLine = lines.firstOrNull() ?: throw IOException("Missing HTTP status line")
                val parts = statusLine.split(' ')
                if (parts.size < 2 || !parts[0].startsWith("HTTP/1.")) {
                    throw IOException("Malformed HTTP status line")
                }
                val status = parts[1].toIntOrNull() ?: throw IOException("Invalid HTTP status code")
                var contentLength = -1L
                for (i in 1 until lines.size) {
                    val colon = lines[i].indexOf(':')
                    if (colon <= 0) continue
                    val name = lines[i].substring(0, colon).trim()
                    if (name.equals("Content-Length", ignoreCase = true)) {
                        contentLength = lines[i].substring(colon + 1).trim().toLongOrNull() ?: -1L
                    }
                }
                return status to contentLength
            }
        }
        throw IOException("HTTP response header exceeded cap")
    }

    companion object {
        private const val CONNECT_TIMEOUT_MS = 5_000
        private const val READ_TIMEOUT_MS = 15_000
        private const val MAX_HEAD_BYTES = 16 * 1024
        private const val CR: Byte = 13
        private const val LF: Byte = 10

        /**
         * Matches strictly `http://127.0.0.1:<port>/<token>/media.mp4` (guest media proxy routes).
         */
        fun fromUri(uri: Uri): LoopbackMediaDataSource? {
            if (!"http".equals(uri.scheme, ignoreCase = true)) return null
            if (uri.host != "127.0.0.1" || uri.port !in 1..65535) return null
            if (uri.encodedUserInfo != null || uri.encodedQuery != null || uri.encodedFragment != null) {
                return null
            }
            val rawPath = uri.encodedPath ?: return null
            if (!rawPath.startsWith("/") || !rawPath.endsWith("/media.mp4")) return null
            val token = rawPath.substring(1, rawPath.length - "/media.mp4".length)
            if (token.isEmpty() || token.length > 128) return null
            for (ch in token) {
                val ok = ch in 'A'..'Z' || ch in 'a'..'z' || ch in '0'..'9' || ch == '-' || ch == '_'
                if (!ok) return null
            }
            return LoopbackMediaDataSource(uri.port, rawPath)
        }
    }
}
