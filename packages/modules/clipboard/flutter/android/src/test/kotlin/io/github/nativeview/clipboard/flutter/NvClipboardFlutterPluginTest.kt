package io.github.nativeview.clipboard.flutter

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Build
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvClipboardPolicy
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.ByteArrayInputStream
import java.io.File
import java.nio.ByteBuffer

private class NoopBinaryMessenger : BinaryMessenger {
    val registeredChannels = HashSet<String>()

    override fun send(channel: String, message: ByteBuffer?) {}

    override fun send(channel: String, message: ByteBuffer?, callback: BinaryMessenger.BinaryReply?) {
        callback?.reply(null)
    }

    override fun setMessageHandler(channel: String, handler: BinaryMessenger.BinaryMessageHandler?) {
        if (handler == null) registeredChannels.remove(channel) else registeredChannels.add(channel)
    }
}

private class RecordingResult : MethodChannel.Result {
    var successCalled = false
    var successValue: Any? = null
    var errorCode: String? = null
    var errorMessage: String? = null
    var notImplementedCalled = false

    override fun success(result: Any?) {
        successCalled = true
        successValue = result
    }

    override fun error(errorCode: String, errorMessage: String?, errorDetails: Any?) {
        this.errorCode = errorCode
        this.errorMessage = errorMessage
    }

    override fun notImplemented() {
        notImplementedCalled = true
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvClipboardFlutterPluginTest {
    private lateinit var context: Context
    private lateinit var messenger: NoopBinaryMessenger
    private lateinit var binding: FlutterPlugin.FlutterPluginBinding
    private lateinit var plugin: NvClipboardFlutterPlugin

    private val stagedPngUri: Uri =
        Uri.parse("content://io.github.nativeview.clipboard.flutter.test/cache/nv_clipboard.png")

    private fun samplePng(): ByteArray {
        val header = ByteArray(NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE.size) { i ->
            NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE[i].toByte()
        }
        return header + byteArrayOf(
            0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x02, 0x00, 0x00, 0x00, 0x90.toByte(), 0x77, 0x53, 0xDE.toByte(),
        )
    }

    private fun makeBinding(ctx: Context, binMessenger: BinaryMessenger): FlutterPlugin.FlutterPluginBinding {
        val ctor = FlutterPlugin.FlutterPluginBinding::class.java.constructors.first { it.parameterCount == 7 }
        return ctor.newInstance(ctx, null, binMessenger, null, null, null, null) as FlutterPlugin.FlutterPluginBinding
    }

    private fun makeProvider(ctx: Context): (File) -> Uri = { file ->
        if (file.name == "nv_clipboard.png") {
            shadowOf(ctx.contentResolver)
                .registerInputStream(stagedPngUri, ByteArrayInputStream(file.readBytes()))
            stagedPngUri
        } else {
            Uri.Builder()
                .scheme("content")
                .authority("io.github.nativeview.clipboard.flutter.test")
                .path(file.path)
                .build()
        }
    }

    @Before
    fun setUp() {
        context = RuntimeEnvironment.getApplication()
        messenger = NoopBinaryMessenger()
        binding = makeBinding(context, messenger)
        NvClipboardFlutterPlugin.defaultFileUriProvider = null
        plugin = NvClipboardFlutterPlugin(fileUriProvider = makeProvider(context))
        plugin.onAttachedToEngine(binding)
    }

    @After
    fun tearDown() {
        NvClipboardFlutterPlugin.defaultFileUriProvider = null
    }

    private fun invoke(
        method: String,
        args: Map<String, Any?>? = null,
        target: NvClipboardFlutterPlugin = plugin,
    ): RecordingResult {
        val res = RecordingResult()
        target.onMethodCall(MethodCall(method, args), res)
        return res
    }

    @Test
    fun plainTextHtmlRtfHasFormatAndClearRoundtrip() {
        assertEquals("io.github.nativeview.clipboard/flutter", NvClipboardFlutterPlugin.CHANNEL_NAME)
        assertTrue(messenger.registeredChannels.contains(NvClipboardFlutterPlugin.CHANNEL_NAME))
        assertTrue(invoke("clear").successCalled)
        assertEquals(false, invoke("hasText").successValue)
        assertNull(invoke("readText").successValue)

        // UTF-8 plain text
        assertTrue(invoke("writeText", mapOf("text" to "café 🚀 日本語")).successCalled)
        assertEquals(true, invoke("hasText").successValue)
        assertEquals("café 🚀 日本語", invoke("readText").successValue)
        assertEquals(true, invoke("hasFormat", mapOf("format" to "plainText")).successValue)
        assertEquals(false, invoke("hasFormat", mapOf("format" to "html")).successValue)

        // Embedded NUL -> NV_-4
        val nulErr = invoke("writeText", mapOf("text" to "bad\u0000nul"))
        assertEquals("NV_${WireCodec.ModStatus.INVALID_ARG.code}", nulErr.errorCode)

        // HTML + plain text
        assertTrue(
            invoke(
                "writeRich",
                mapOf("plainText" to "Bold", "html" to "<b>Bold</b>", "rtf" to null),
            ).successCalled,
        )
        assertEquals(true, invoke("hasFormat", mapOf("format" to "html")).successValue)
        @Suppress("UNCHECKED_CAST")
        val htmlMap = invoke("readRich").successValue as Map<String, Any?>
        assertEquals("Bold", htmlMap["plainText"])
        assertEquals("<b>Bold</b>", htmlMap["html"])
        assertNull(htmlMap["rtf"])

        // RTF-only (text/rtf) & application/rtf external clip
        val rtfBody = "{\\rtf1\\ansi Hello}"
        assertTrue(
            invoke("writeRich", mapOf("plainText" to null, "html" to null, "rtf" to rtfBody)).successCalled,
        )
        assertEquals(true, invoke("hasFormat", mapOf("format" to "rtf")).successValue)
        @Suppress("UNCHECKED_CAST")
        val rtfMap = invoke("readRich").successValue as Map<String, Any?>
        assertEquals(rtfBody, rtfMap["rtf"])
        assertNull(rtfMap["plainText"])

        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(
            ClipData(ClipDescription("app-rtf", arrayOf("application/rtf")), ClipData.Item(rtfBody)),
        )
        assertEquals(true, invoke("hasFormat", mapOf("format" to "rtf")).successValue)
        @Suppress("UNCHECKED_CAST")
        val appRtfMap = invoke("readRich").successValue as Map<String, Any?>
        assertEquals(rtfBody, appRtfMap["rtf"])

        // Empty rich payload and embedded NUL in plainText/html/rtf -> NV_-4
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeRich", mapOf("plainText" to null, "html" to null, "rtf" to null)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeRich", mapOf("plainText" to "a\u0000b", "html" to null, "rtf" to null)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeRich", mapOf("plainText" to null, "html" to "<b>a\u0000</b>", "rtf" to null)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeRich", mapOf("plainText" to null, "html" to null, "rtf" to "{\\rtf1 \u0000}")).errorCode,
        )

        // Clear resets clip
        assertTrue(invoke("clear").successCalled)
        assertEquals(false, invoke("hasText").successValue)
        assertNull(invoke("readRich").successValue)
    }

    @Test
    fun imagePngAndFileListRoundtripValidationAndCodecErrors() {
        val png = samplePng()
        assertTrue(invoke("writeImagePng", mapOf("png" to png)).successCalled)
        assertEquals(true, invoke("hasFormat", mapOf("format" to "imagePng")).successValue)
        assertEquals(false, invoke("hasFormat", mapOf("format" to "fileList")).successValue)
        assertArrayEquals(png, invoke("readImagePng").successValue as ByteArray)

        // Invalid PNG signature & oversized PNG -> NV_-4
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeImagePng", mapOf("png" to byteArrayOf(1, 2, 3, 4))).errorCode,
        )
        val oversizedPng = ByteArray(NvClipboardPolicy.CLIPBOARD_MAX_IMAGE_PNG_BYTES + 1)
        for (i in NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE.indices) {
            oversizedPng[i] = NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE[i].toByte()
        }
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeImagePng", mapOf("png" to oversizedPng)).errorCode,
        )

        // Corrupt PNG stream on readImagePng -> NV_-11 (CODEC)
        val corruptUri = Uri.parse("content://io.github.nativeview.clipboard.flutter.test/cache/corrupt.png")
        shadowOf(context.contentResolver)
            .registerInputStream(corruptUri, ByteArrayInputStream("NOT_A_PNG".toByteArray()))
        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData(ClipDescription("corrupt-png", arrayOf("image/png")), ClipData.Item(corruptUri)))
        assertEquals(
            "NV_${WireCodec.ModStatus.CODEC.code}",
            invoke("readImagePng").errorCode,
        )

        // File list roundtrip with provider + content:// URIs
        assertTrue(
            invoke("writeFiles", mapOf("paths" to listOf("/tmp/a.png", "content://io.github.nativeview.test/b.txt")))
                .successCalled,
        )
        assertEquals(true, invoke("hasFormat", mapOf("format" to "fileList")).successValue)
        assertEquals(false, invoke("hasFormat", mapOf("format" to "imagePng")).successValue)
        @Suppress("UNCHECKED_CAST")
        val gotFiles = invoke("readFiles").successValue as List<String>
        assertEquals(
            listOf(
                "content://io.github.nativeview.clipboard.flutter.test/tmp/a.png",
                "content://io.github.nativeview.test/b.txt",
            ),
            gotFiles,
        )

        // Empty, NUL, and > policy cap file lists -> NV_-4
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeFiles", mapOf("paths" to emptyList<String>())).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeFiles", mapOf("paths" to listOf("/tmp/bad\u0000name"))).errorCode,
        )
        val tooMany = (0..NvClipboardPolicy.CLIPBOARD_MAX_FILE_LIST_COUNT).map { "/tmp/f$it" }
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeFiles", mapOf("paths" to tooMany)).errorCode,
        )
    }

    @Test
    fun dynamicDefaultFileUriProviderResolvedAfterAttach() {
        val png = samplePng()
        val defaultPlugin = NvClipboardFlutterPlugin()
        defaultPlugin.onAttachedToEngine(binding)

        // Without defaultFileUriProvider, writeImagePng fails honestly with NV_-2 without staging.
        assertEquals(
            "NV_${WireCodec.ModStatus.UNSUPPORTED.code}",
            invoke("writeImagePng", mapOf("png" to png), target = defaultPlugin).errorCode,
        )
        assertFalse(File(context.cacheDir, "nv_clipboard.png").exists())

        // Configuring defaultFileUriProvider AFTER onAttachedToEngine takes effect dynamically.
        NvClipboardFlutterPlugin.defaultFileUriProvider = { ctx, file -> makeProvider(ctx)(file) }
        assertTrue(invoke("writeImagePng", mapOf("png" to png), target = defaultPlugin).successCalled)
        assertArrayEquals(png, invoke("readImagePng", target = defaultPlugin).successValue as ByteArray)

        assertTrue(
            invoke("writeFiles", mapOf("paths" to listOf("/tmp/late.txt")), target = defaultPlugin).successCalled,
        )
        assertEquals(
            listOf("content://io.github.nativeview.clipboard.flutter.test/tmp/late.txt"),
            invoke("readFiles", target = defaultPlugin).successValue,
        )

        // Clearing defaultFileUriProvider reverts cleanly to NV_-2 without staging.
        NvClipboardFlutterPlugin.defaultFileUriProvider = null
        assertEquals(
            "NV_${WireCodec.ModStatus.UNSUPPORTED.code}",
            invoke("writeImagePng", mapOf("png" to png), target = defaultPlugin).errorCode,
        )
        assertFalse(File(context.cacheDir, "nv_clipboard.png").exists())
        defaultPlugin.onDetachedFromEngine(binding)
    }

    @Test
    fun malformedArgsUnattachedDetachedAndUnknownMethodErrors() {
        // Unattached plugin (before onAttachedToEngine) returns NV_-10.
        val unattached = NvClipboardFlutterPlugin()
        assertEquals(
            "NV_${WireCodec.ModStatus.NULL_HANDLE.code}",
            invoke("readText", target = unattached).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.NULL_HANDLE.code}",
            invoke("writeText", mapOf("text" to "early"), target = unattached).errorCode,
        )

        // Malformed argument types across all methods -> NV_-4.
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeText", mapOf("text" to 123)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeRich", mapOf("plainText" to 123)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeRich", mapOf("html" to true)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeRich", mapOf("rtf" to listOf("x"))).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeImagePng", mapOf("png" to "not-bytes")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeFiles", mapOf("paths" to "not-a-list")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("writeFiles", mapOf("paths" to listOf("/tmp/ok.txt", 42))).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("hasFormat", mapOf("format" to 99)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("hasFormat", mapOf("format" to "bogus")).errorCode,
        )
        assertTrue(invoke("unknownOp").notImplementedCalled)

        // Detach unregisters channel and returns NV_-10.
        plugin.onDetachedFromEngine(binding)
        assertFalse(messenger.registeredChannels.contains(NvClipboardFlutterPlugin.CHANNEL_NAME))
        assertEquals(
            "NV_${WireCodec.ModStatus.NULL_HANDLE.code}",
            invoke("readText").errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.NULL_HANDLE.code}",
            invoke("writeText", mapOf("text" to "after-detach")).errorCode,
        )
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.O_MR1])
    fun clearFallbackWorksOnPreApi28Devices() {
        assertTrue(invoke("writeText", mapOf("text" to "legacy")).successCalled)
        assertEquals(true, invoke("hasText").successValue)
        assertTrue(invoke("clear").successCalled)
        assertEquals(false, invoke("hasText").successValue)
    }
}
