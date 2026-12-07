package io.github.nativeview.clipboard

import android.content.Context
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardFormat
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.TIRAMISU])
class AndroidClipboardHostTest {
    private val directExecutor = Executor { it.run() }

    private fun samplePng(): ByteArray = byteArrayOf(
        0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
        0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
        0x08, 0x02, 0x00, 0x00, 0x00, 0x90.toByte(), 0x77, 0x53, 0xDE.toByte(),
    )

    @Test
    fun imagePngRoundtripValidationAndAsyncCancel() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidClipboardHost(ctx, mainExecutor = directExecutor)
        host.clear(0L)
        assertFalse(host.hasFormat(0L, ClipboardFormat.ImagePng))
        assertNull(host.readImagePng(0L))

        val png = samplePng()
        host.writeImagePng(0L, png)
        assertTrue(host.hasFormat(0L, ClipboardFormat.ImagePng))
        assertFalse(host.hasFormat(0L, ClipboardFormat.FileList))
        assertArrayEquals(png, host.readImagePng(0L))

        // Invalid PNG rejected with INVALID_ARG.
        var badCode = 0
        try {
            host.writeImagePng(0L, byteArrayOf(1, 2, 3, 4))
        } catch (e: WireCodec.DirectException) {
            badCode = e.statusCode()
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, badCode)

        // Async read & write roundtrip.
        var asyncStatus = -999
        var asyncBytes: ByteArray? = null
        host.readImagePngAsync(0L, 10L) { st, data ->
            asyncStatus = st
            asyncBytes = data
        }
        assertEquals(WireCodec.ModStatus.OK.code, asyncStatus)
        assertArrayEquals(png, asyncBytes)

        // Pre-cancel tombstone suppresses callback.
        var cancelledFired = false
        host.cancel(0L, 11L)
        host.readImagePngAsync(0L, 11L) { _, _ -> cancelledFired = true }
        assertFalse(cancelledFired)
    }

    @Test
    fun fileListRoundtripUnicodeValidationAndAsync() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidClipboardHost(ctx, mainExecutor = directExecutor)
        host.clear(0L)
        assertFalse(host.hasFormat(0L, ClipboardFormat.FileList))
        assertNull(host.readFiles(0L))

        val paths = listOf("/tmp/hello world.txt", "/tmp/caf\u00e9/report.pdf")
        host.writeFiles(0L, paths)
        assertTrue(host.hasFormat(0L, ClipboardFormat.FileList))
        assertFalse(host.hasFormat(0L, ClipboardFormat.ImagePng))
        assertEquals(paths, host.readFiles(0L))

        // Empty list & NUL path rejected.
        var emptyCode = 0
        try {
            host.writeFiles(0L, emptyList())
        } catch (e: WireCodec.DirectException) {
            emptyCode = e.statusCode()
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, emptyCode)

        var nulCode = 0
        try {
            host.writeFiles(0L, listOf("/tmp/bad\u0000name"))
        } catch (e: WireCodec.DirectException) {
            nulCode = e.statusCode()
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, nulCode)

        // Async roundtrip.
        var writeSt = -999
        val updated = listOf("/tmp/one.png", "/tmp/two.png")
        host.writeFilesAsync(0L, 20L, updated) { st -> writeSt = st }
        assertEquals(WireCodec.ModStatus.OK.code, writeSt)

        var readSt = -999
        var gotFiles: List<String>? = null
        host.readFilesAsync(0L, 21L) { st, files ->
            readSt = st
            gotFiles = files
        }
        assertEquals(WireCodec.ModStatus.OK.code, readSt)
        assertEquals(updated, gotFiles)

        host.clear(0L)
        assertFalse(host.hasFormat(0L, ClipboardFormat.FileList))
        assertNull(host.readFiles(0L))
    }
}
