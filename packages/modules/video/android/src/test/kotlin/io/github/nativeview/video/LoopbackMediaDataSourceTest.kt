package io.github.nativeview.video

import android.net.Uri
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.net.InetAddress
import java.net.ServerSocket
import java.nio.charset.StandardCharsets
import java.util.concurrent.Executors

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class LoopbackMediaDataSourceTest {
    @Test
    fun matchesOnlyGuestLoopbackMediaRoutes() {
        assertNotNull(LoopbackMediaDataSource.fromUri(Uri.parse("http://127.0.0.1:43210/abc_123-XYZ/media.mp4")))
        for (other in listOf(
            "https://127.0.0.1:43210/abc/media.mp4",
            "http://example.com:80/abc/media.mp4",
            "http://127.0.0.1/abc/media.mp4",
            "http://u:p@127.0.0.1:43210/abc/media.mp4",
            "http://127.0.0.1:43210/abc/media.mp4?x=1",
            "http://127.0.0.1:43210/abc/other.mp4",
            "http://127.0.0.1:43210/a/b/media.mp4",
            "file:///tmp/video.mp4",
        )) {
            assertNull("expected null for $other", LoopbackMediaDataSource.fromUri(Uri.parse(other)))
        }
    }

    @Test
    fun servesHeadSizeAndByteRangesOverDirectLoopbackSocket() {
        val payload = ByteArray(1024) { i -> ((i * 37) and 0xFF).toByte() }
        val server = ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))
        val exec = Executors.newSingleThreadExecutor()
        val serverTask = exec.submit {
            repeat(4) {
                server.accept().use { client ->
                    val reader = BufferedReader(InputStreamReader(client.getInputStream(), StandardCharsets.US_ASCII))
                    val reqLine = reader.readLine() ?: return@use
                    var range: String? = null
                    while (true) {
                        val line = reader.readLine()
                        if (line.isNullOrEmpty()) break
                        if (line.startsWith("Range:", ignoreCase = true)) {
                            range = line.substringAfter(':').trim()
                        }
                    }
                    val out = client.getOutputStream()
                    if (reqLine.startsWith("HEAD ")) {
                        out.write(
                            "HTTP/1.1 200 OK\r\nContent-Length: ${payload.size}\r\nConnection: close\r\n\r\n"
                                .toByteArray(StandardCharsets.US_ASCII),
                        )
                    } else if (range != null && range.startsWith("bytes=")) {
                        val (s, e) = range.removePrefix("bytes=").split('-').map { it.toInt() }
                        val slice = payload.copyOfRange(s, e + 1)
                        out.write(
                            ("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes $s-$e/${payload.size}\r\n" +
                                "Content-Length: ${slice.size}\r\nConnection: close\r\n\r\n")
                                .toByteArray(StandardCharsets.US_ASCII),
                        )
                        out.write(slice)
                    } else {
                        out.write("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".toByteArray(StandardCharsets.US_ASCII))
                    }
                    out.flush()
                }
            }
        }
        try {
            val ds = requireNotNull(
                LoopbackMediaDataSource.fromUri(Uri.parse("http://127.0.0.1:${server.localPort}/tok123/media.mp4")),
            )
            assertEquals(1024L, ds.size)
            val first = ByteArray(16)
            assertEquals(16, ds.readAt(0L, first, 0, 16))
            assertArrayEquals(payload.copyOfRange(0, 16), first)

            val middle = ByteArray(32)
            assertEquals(32, ds.readAt(500L, middle, 0, 32))
            assertArrayEquals(payload.copyOfRange(500, 532), middle)

            val tail = ByteArray(64)
            assertEquals(10, ds.readAt(1014L, tail, 4, 60))
            assertArrayEquals(payload.copyOfRange(1014, 1024), tail.copyOfRange(4, 14))

            assertEquals(-1, ds.readAt(1024L, tail, 0, 16))
            ds.close()
            assertEquals(-1L, ds.size)
            assertEquals(-1, ds.readAt(0L, tail, 0, 16))
            serverTask.get()
        } finally {
            server.close()
            exec.shutdownNow()
        }
    }

    @Test
    fun rejectsOverflowingReadAtBoundsWithoutIntegerWrap() {
        val ds = requireNotNull(
            LoopbackMediaDataSource.fromUri(Uri.parse("http://127.0.0.1:43210/tok123/media.mp4")),
        )
        val buf = ByteArray(16)
        assertThrows(IllegalArgumentException::class.java) { ds.readAt(0L, buf, Int.MAX_VALUE, 16) }
        assertThrows(IllegalArgumentException::class.java) { ds.readAt(0L, buf, 8, Int.MAX_VALUE) }
        assertThrows(IllegalArgumentException::class.java) { ds.readAt(0L, buf, 17, 0) }
        assertThrows(IllegalArgumentException::class.java) { ds.readAt(-1L, buf, 0, 4) }
        ds.close()
    }

    @Test
    fun propagatesForbiddenHeadFailure() {
        val server = ServerSocket(0, 4, InetAddress.getByName("127.0.0.1"))
        val exec = Executors.newSingleThreadExecutor()
        val task = exec.submit {
            server.accept().use { client ->
                val out = client.getOutputStream()
                out.write("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".toByteArray(StandardCharsets.US_ASCII))
                out.flush()
            }
        }
        try {
            val ds = requireNotNull(
                LoopbackMediaDataSource.fromUri(Uri.parse("http://127.0.0.1:${server.localPort}/bad/media.mp4")),
            )
            assertThrows(IOException::class.java) { ds.size }
            task.get()
        } finally {
            server.close()
            exec.shutdownNow()
        }
    }
}
