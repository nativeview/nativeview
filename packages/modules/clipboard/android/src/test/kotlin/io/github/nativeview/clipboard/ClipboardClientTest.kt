package io.github.nativeview.clipboard

import android.content.Context
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardClient
import io.github.nativeview.hybrid.ClipboardDirectConstants
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.RichClipboardPayload
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean

private class MemoryClipboardTransport : NvTransport {
    var text: String? = null
    var rich: RichClipboardPayload? = null
    var png: ByteArray? = null
    var files: List<String>? = null
    var calls: Int = 0

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != ClipboardDirectConstants.SERVICE_ID) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        calls += 1
        return when (methodId) {
            ClipboardDirectConstants.METHOD_READ_TEXT,
            ClipboardDirectConstants.METHOD_READ_TEXT_ASYNC -> {
                val t = text ?: return byteArrayOf(0)
                val b = t.toByteArray(Charsets.UTF_8)
                ByteArray(1 + b.size).also { it[0] = 1; System.arraycopy(b, 0, it, 1, b.size) }
            }
            ClipboardDirectConstants.METHOD_WRITE_TEXT,
            ClipboardDirectConstants.METHOD_WRITE_TEXT_ASYNC -> {
                val t = String(request, Charsets.UTF_8)
                if (t.indexOf('\u0000') >= 0) {
                    throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "embedded NUL")
                }
                text = t; rich = null; png = null; files = null
                ByteArray(0)
            }
            ClipboardDirectConstants.METHOD_HAS_TEXT -> {
                WireCodec.Writer().apply { putBool(!text.isNullOrEmpty()) }.toByteArray()
            }
            ClipboardDirectConstants.METHOD_CLEAR -> {
                text = null; rich = null; png = null; files = null
                ByteArray(0)
            }
            ClipboardDirectConstants.METHOD_READ_RICH,
            ClipboardDirectConstants.METHOD_READ_RICH_ASYNC -> {
                val w = WireCodec.Writer()
                val r = rich
                if (r == null) w.putBool(false) else { w.putBool(true); r.encodeWire(w) }
                w.toByteArray()
            }
            ClipboardDirectConstants.METHOD_WRITE_RICH,
            ClipboardDirectConstants.METHOD_WRITE_RICH_ASYNC -> {
                val r = WireCodec.Reader(request)
                val payload = RichClipboardPayload.decodeWire(r)
                r.requireEnd()
                rich = payload
                text = payload.plainText
                ByteArray(0)
            }
            ClipboardDirectConstants.METHOD_HAS_FORMAT -> {
                val r = WireCodec.Reader(request)
                val fmt = ClipboardFormat.fromRaw(r.readU8())
                r.requireEnd()
                val ok = when (fmt) {
                    ClipboardFormat.PlainText -> text != null || rich?.plainText != null
                    ClipboardFormat.Html -> rich?.html != null
                    ClipboardFormat.Rtf -> rich?.rtf != null
                    ClipboardFormat.ImagePng -> png != null
                    ClipboardFormat.FileList -> files != null
                }
                WireCodec.Writer().apply { putBool(ok) }.toByteArray()
            }
            ClipboardDirectConstants.METHOD_READ_IMAGE_PNG,
            ClipboardDirectConstants.METHOD_READ_IMAGE_PNG_ASYNC -> {
                val p = png ?: return byteArrayOf(0)
                ByteArray(1 + p.size).also { it[0] = 1; System.arraycopy(p, 0, it, 1, p.size) }
            }
            ClipboardDirectConstants.METHOD_WRITE_IMAGE_PNG,
            ClipboardDirectConstants.METHOD_WRITE_IMAGE_PNG_ASYNC -> {
                png = request.copyOf()
                ByteArray(0)
            }
            ClipboardDirectConstants.METHOD_READ_FILES,
            ClipboardDirectConstants.METHOD_READ_FILES_ASYNC -> {
                val w = WireCodec.Writer()
                val fs = files
                if (fs == null) w.putBool(false) else {
                    w.putBool(true)
                    w.putU32(fs.size)
                    for (f in fs) w.putStr(f)
                }
                w.toByteArray()
            }
            ClipboardDirectConstants.METHOD_WRITE_FILES,
            ClipboardDirectConstants.METHOD_WRITE_FILES_ASYNC -> {
                val r = WireCodec.Reader(request)
                val n = r.readU32()
                val out = List(n) { r.readStr() }
                r.requireEnd()
                if (out.isEmpty()) throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty")
                files = out
                ByteArray(0)
            }
            else -> throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        try {
            val reply = invokeSync(serviceId, methodId, request)
            onComplete.onComplete(0, reply)
        } catch (e: WireCodec.DirectException) {
            onComplete.onComplete(e.statusCode(), null)
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.TIRAMISU])
class ClipboardClientTest {
    private val directExecutor = Executor { it.run() }

    @Test
    fun inProcessClientCallsAndroidClipboardHostDirectly() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidClipboardHost(ctx, mainExecutor = directExecutor)
        val client = ClipboardClient(host)

        client.clear()
        assertFalse(client.hasText())
        assertNull(client.readText())

        client.writeText("hello from Kotlin ClipboardClient")
        assertTrue(client.hasText())
        assertEquals("hello from Kotlin ClipboardClient", client.readText())

        runBlocking {
            client.writeTextAsync("async kotlin client")
            assertEquals("async kotlin client", client.readTextAsync())
        }

        try {
            client.writeText("bad\u0000nul")
            fail("expected DirectException")
        } catch (ex: DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, ex.statusCode())
        }

        client.clear()
        assertFalse(client.hasText())
    }

    @Test
    fun mockTransportClientRoundTripsAllPayloadShapesAndSuspendCancellation() = runBlocking {
        val tx = MemoryClipboardTransport()
        val client = ClipboardClient(tx)

        assertFalse(client.hasText())
        client.writeText("wire-\uFEFF-kotlin")
        assertEquals("wire-\uFEFF-kotlin", client.readText())

        assertEquals("wire-\uFEFF-kotlin", client.readTextAsync())

        val rich = RichClipboardPayload(plainText = "p", html = "<b>h</b>", rtf = "{\\rtf1 r}")
        client.writeRichAsync(rich)
        assertTrue(client.hasFormat(ClipboardFormat.Rtf))
        assertEquals(rich, client.readRichAsync())

        val png = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 1, 2, 3)
        client.writeImagePngAsync(png)
        assertArrayEquals(png, client.readImagePngAsync())

        client.writeFilesAsync(listOf("/tmp/a.txt", "/tmp/b.png"))
        assertEquals(listOf("/tmp/a.txt", "/tmp/b.png"), client.readFilesAsync())

        try {
            client.writeText("bad\u0000nul")
            fail("expected DirectException")
        } catch (ex: DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, ex.statusCode())
        }
        client.clear()
        assertFalse(client.hasText())
        assertTrue(tx.calls > 10)

        // Verify coroutine cancellation invokes NvTransport.CancelHandle and propagates CancellationException.
        val cancelled = AtomicBoolean(false)
        val hangingTx = object : NvTransport {
            override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray = ByteArray(0)
            override fun invokeAsync(
                serviceId: Int,
                methodId: Int,
                request: ByteArray,
                onComplete: NvTransport.Completion,
            ): NvTransport.CancelHandle = NvTransport.CancelHandle { cancelled.set(true) }
            override fun subscribeEvents(serviceId: Int, listener: NvTransport.EventListener) =
                NvTransport.EventSubscription {}
        }
        val cancelClient = ClipboardClient(hangingTx)
        var sawCancel = false
        val job = launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                cancelClient.readTextAsync()
            } catch (_: CancellationException) {
                sawCancel = true
            }
        }
        job.cancel()
        job.join()
        assertTrue("CancelHandle must fire on coroutine cancel", cancelled.get())
        assertTrue("CancellationException must propagate", sawCancel)
    }
}
