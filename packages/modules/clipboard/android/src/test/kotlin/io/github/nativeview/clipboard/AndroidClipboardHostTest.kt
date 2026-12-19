package io.github.nativeview.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.ClipboardFormat
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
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

    private fun assertDirectError(expected: WireCodec.ModStatus, block: () -> Unit) {
        var got = 0
        try {
            block()
        } catch (e: DirectException) {
            got = e.statusCode()
        }
        assertEquals(expected.code, got)
    }

    @Test
    fun defaultHostWithoutFileProviderFailsHonestlyAndNeverExposesFileUri() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidClipboardHost(ctx, mainExecutor = directExecutor)
        host.clear(0L)

        // Default host has no FileProvider -> image and raw-path file writes fail with UNSUPPORTED.
        assertDirectError(WireCodec.ModStatus.UNSUPPORTED) { host.writeImagePng(0L, samplePng()) }
        assertDirectError(WireCodec.ModStatus.UNSUPPORTED) { host.writeFiles(0L, listOf("/tmp/a.txt")) }
        assertFalse(File(ctx.cacheDir, "nv_clipboard.png").exists())

        // Provider that tries to emit a file:// URI on API 24+ is also rejected with UNSUPPORTED.
        val badProviderHost = AndroidClipboardHost(
            ctx,
            mainExecutor = directExecutor,
            fileUriProvider = { Uri.fromFile(it) },
        )
        assertDirectError(WireCodec.ModStatus.UNSUPPORTED) { badProviderHost.writeImagePng(0L, samplePng()) }
        assertFalse(File(ctx.cacheDir, "nv_clipboard.png").exists())

        // Already-formed content:// URIs work without a FileProvider.
        val contentUris = listOf("content://io.github.nativeview.test/docs/a.pdf")
        host.writeFiles(0L, contentUris)
        assertTrue(host.hasFormat(0L, ClipboardFormat.FileList))
        assertEquals(contentUris, host.readFiles(0L))
    }

    @Test
    fun imagePngRoundtripValidationStagedCleanupAndAsyncCancel() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val stagedUri = Uri.parse("content://io.github.nativeview.test.fileprovider/cache/nv_clipboard.png")
        val contentResolverShadow = Shadows.shadowOf(ctx.contentResolver)
        val host = AndroidClipboardHost(
            ctx,
            mainExecutor = directExecutor,
            fileUriProvider = { file ->
                contentResolverShadow.registerInputStream(stagedUri, ByteArrayInputStream(file.readBytes()))
                stagedUri
            },
        )
        host.clear(0L)
        assertFalse(host.hasFormat(0L, ClipboardFormat.ImagePng))
        assertNull(host.readImagePng(0L))

        val png = samplePng()
        val stagedFile = File(ctx.cacheDir, "nv_clipboard.png")
        host.writeImagePng(0L, png)
        assertTrue(stagedFile.exists())
        assertTrue(host.hasFormat(0L, ClipboardFormat.ImagePng))
        assertFalse(host.hasFormat(0L, ClipboardFormat.FileList))
        assertArrayEquals(png, host.readImagePng(0L))

        // Invalid PNG rejected with INVALID_ARG.
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.writeImagePng(0L, byteArrayOf(1, 2, 3, 4))
        }

        // Async read & write roundtrip.
        contentResolverShadow.registerInputStream(stagedUri, ByteArrayInputStream(png))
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

        // Overwriting with text deletes the staged PNG cache file.
        host.writeText(0L, "plain")
        assertFalse("writeText must remove staged nv_clipboard.png", stagedFile.exists())

        // clear() also removes the staged PNG cache file.
        host.writeImagePng(0L, png)
        assertTrue(stagedFile.exists())
        host.clear(0L)
        assertFalse("clear must remove staged nv_clipboard.png", stagedFile.exists())
    }

    @Test
    fun fileListRfc3986DecodingRejectsRemoteHostMalformedPercentAndNul() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val host = AndroidClipboardHost(ctx, mainExecutor = directExecutor)

        // Plus sign stays literal '+', %25 decodes to '%', case-insensitive FILE://LOCALHOST works.
        val uriList = listOf(
            "# comment",
            "file:///tmp/c++_notes.txt",
            "FILE://LOCALHOST/tmp/100%25.txt",
            "file:///tmp/caf%C3%A9/report.pdf",
        ).joinToString("\r\n")
        cm.setPrimaryClip(
            ClipData(
                ClipDescription("nv", arrayOf(ClipDescription.MIMETYPE_TEXT_URILIST)),
                ClipData.Item(uriList),
            ),
        )
        assertEquals(
            listOf("/tmp/c++_notes.txt", "/tmp/100%.txt", "/tmp/caf\u00e9/report.pdf"),
            host.readFiles(0L),
        )

        // Malformed unencoded '%' in file:// URI -> CODEC (never uncaught IllegalArgumentException).
        cm.setPrimaryClip(
            ClipData(
                ClipDescription("nv", arrayOf(ClipDescription.MIMETYPE_TEXT_URILIST)),
                ClipData.Item("file:///tmp/100%.txt\r\n"),
            ),
        )
        assertDirectError(WireCodec.ModStatus.CODEC) { host.readFiles(0L) }

        // Remote host file://evil.host/etc/passwd -> CODEC (never stripped to /evil.host/etc/passwd).
        cm.setPrimaryClip(
            ClipData(
                ClipDescription("nv", arrayOf(ClipDescription.MIMETYPE_TEXT_URILIST)),
                ClipData.Item("file://evil.host/etc/passwd\r\n"),
            ),
        )
        assertDirectError(WireCodec.ModStatus.CODEC) { host.readFiles(0L) }

        // Percent-encoded NUL (%00) -> CODEC.
        cm.setPrimaryClip(
            ClipData(
                ClipDescription("nv", arrayOf(ClipDescription.MIMETYPE_TEXT_URILIST)),
                ClipData.Item("file:///tmp/bad%00.txt\r\n"),
            ),
        )
        assertDirectError(WireCodec.ModStatus.CODEC) { host.readFiles(0L) }

        // Same protections apply to ClipData.Item.uri entries.
        cm.setPrimaryClip(
            ClipData(
                ClipDescription("nv", arrayOf(ClipDescription.MIMETYPE_TEXT_URILIST)),
                ClipData.Item(Uri.parse("file://evil.host/etc/passwd")),
            ),
        )
        assertDirectError(WireCodec.ModStatus.CODEC) { host.readFiles(0L) }
    }

    @Test
    fun nonPngImageClipReturnsAbsentAndOpenStreamIoErrorMapsCleanly() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val host = AndroidClipboardHost(ctx, mainExecutor = directExecutor)

        // image/jpeg clip must NOT claim ImagePng or throw CODEC.
        cm.setPrimaryClip(
            ClipData(
                ClipDescription("jpeg", arrayOf("image/jpeg")),
                ClipData.Item(Uri.parse("content://io.github.nativeview.test/photo.jpg")),
            ),
        )
        assertFalse(host.hasFormat(0L, ClipboardFormat.ImagePng))
        assertNull(host.readImagePng(0L))

        // IOException during stream read maps cleanly to IO_ERROR.
        val badUri = Uri.parse("content://io.github.nativeview.test/broken.png")
        Shadows.shadowOf(ctx.contentResolver).registerInputStream(
            badUri,
            object : InputStream() {
                override fun read(): Int = throw IOException("simulated read error")
            },
        )
        cm.setPrimaryClip(
            ClipData(
                ClipDescription("png", arrayOf("image/png")),
                ClipData.Item(badUri),
            ),
        )
        assertTrue(host.hasFormat(0L, ClipboardFormat.ImagePng))
        assertDirectError(WireCodec.ModStatus.IO_ERROR) { host.readImagePng(0L) }
    }

    @Test
    fun fileListRoundtripWithProviderValidationAndAsync() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidClipboardHost(
            ctx,
            mainExecutor = directExecutor,
            fileUriProvider = { f ->
                Uri.Builder()
                    .scheme("content")
                    .authority("io.github.nativeview.test.fileprovider")
                    .path(f.path)
                    .build()
            },
        )
        host.clear(0L)
        assertFalse(host.hasFormat(0L, ClipboardFormat.FileList))
        assertNull(host.readFiles(0L))

        val paths = listOf("/tmp/hello world.txt", "/tmp/caf\u00e9/report.pdf")
        host.writeFiles(0L, paths)
        assertTrue(host.hasFormat(0L, ClipboardFormat.FileList))
        assertFalse(host.hasFormat(0L, ClipboardFormat.ImagePng))
        val got = host.readFiles(0L)
        assertEquals(2, got?.size)
        assertTrue(got?.all { it.startsWith("content://io.github.nativeview.test.fileprovider/") } == true)

        // Empty list & NUL path rejected.
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.writeFiles(0L, emptyList()) }
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.writeFiles(0L, listOf("/tmp/bad\u0000name")) }

        // Async roundtrip.
        var writeSt = -999
        val updated = listOf("content://io.github.nativeview.test/one.png", "content://io.github.nativeview.test/two.png")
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
