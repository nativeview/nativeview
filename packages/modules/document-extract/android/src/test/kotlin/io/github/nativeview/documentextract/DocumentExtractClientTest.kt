package io.github.nativeview.documentextract

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.DocumentExtractClient
import io.github.nativeview.hybrid.DocumentExtractDirectConstants
import io.github.nativeview.hybrid.DocumentKind
import io.github.nativeview.hybrid.ExtractOptions
import io.github.nativeview.hybrid.ExtractedDocument
import kotlinx.coroutines.runBlocking
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

private fun defaultOpts(): ExtractOptions = ExtractOptions(
    maxFileBytes = 32L * 1024L * 1024L,
    maxOutputChars = 500_000,
    ocrLanguages = listOf("en-US"),
    enableOcr = false,
)

/**
 * Wire-level [NvTransport] exercising [DocumentExtractClient]'s generated binary wire
 * serialization for both sync and suspend methods when `NV_ANDROID_SHELL_LIB` is absent.
 */
private class LoopbackDocumentExtractTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != DocumentExtractDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            DocumentExtractDirectConstants.METHOD_DETECT_KIND -> {
                val r = WireCodec.Reader(request)
                val name = r.readStr()
                r.readBytes()
                r.requireEnd()
                val kind = if (name.endsWith(".html")) DocumentKind.Html else DocumentKind.PlainText
                WireCodec.Writer().apply { putU32(kind.rawValue) }.toByteArray()
            }
            DocumentExtractDirectConstants.METHOD_DETECT_MIME -> {
                val r = WireCodec.Reader(request)
                val kind = DocumentKind.fromRaw(r.readU32())
                r.readStr()
                r.readBytes()
                r.requireEnd()
                val mime = if (kind == DocumentKind.Html) "text/html" else "text/plain"
                mime.toByteArray(Charsets.UTF_8)
            }
            DocumentExtractDirectConstants.METHOD_EXTRACT_BYTES,
            DocumentExtractDirectConstants.METHOD_EXTRACT_BYTES_ASYNC -> {
                val r = WireCodec.Reader(request)
                val name = r.readStr()
                val bytes = r.readBytes()
                val opts = ExtractOptions.decodeWire(r)
                r.requireEnd()
                if (opts.maxFileBytes > 0 && bytes.size > opts.maxFileBytes) {
                    throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "file too large")
                }
                val doc = ExtractedDocument(
                    name = name,
                    kind = DocumentKind.Html,
                    mime = "text/html",
                    text = String(bytes, Charsets.UTF_8),
                    pageCount = null,
                    usedOcr = false,
                    truncated = false,
                    warnings = emptyList(),
                )
                WireCodec.Writer().apply { doc.encodeWire(this) }.toByteArray()
            }
            DocumentExtractDirectConstants.METHOD_EXTRACT_FILE_ASYNC -> {
                val r = WireCodec.Reader(request)
                val path = r.readStr()
                ExtractOptions.decodeWire(r)
                r.requireEnd()
                val doc = ExtractedDocument(
                    name = File(path).name,
                    kind = DocumentKind.Markdown,
                    mime = "text/markdown",
                    text = "Extracted from $path",
                    pageCount = null,
                    usedOcr = false,
                    truncated = false,
                    warnings = emptyList(),
                )
                WireCodec.Writer().apply { doc.encodeWire(this) }.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "method $methodId")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        try {
            onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        } catch (e: DirectException) {
            onComplete.onComplete(e.statusCode(), ByteArray(0))
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class DocumentExtractClientTest {
    @Test
    fun documentExtractClientWireCodecRoundTrips(): Unit = runBlocking {
        DocumentExtractClient(LoopbackDocumentExtractTransport()).use { client ->
            val html = "<p>Hello</p>".toByteArray(Charsets.UTF_8)
            val kind = client.detectKind("notice.html", html)
            assertEquals(DocumentKind.Html, kind)
            assertEquals("text/html", client.detectMime(kind, "notice.html", html))

            val syncDoc = client.extractBytes("notice.html", html, defaultOpts())
            assertEquals(DocumentKind.Html, syncDoc.kind)
            assertEquals("<p>Hello</p>", syncDoc.text)

            val asyncDoc = client.extractBytesAsync("notice.html", html, defaultOpts())
            assertEquals(syncDoc.text, asyncDoc.text)

            val fileDoc = client.extractFileAsync("/tmp/notes.md", defaultOpts())
            assertEquals(DocumentKind.Markdown, fileDoc.kind)
            assertTrue(fileDoc.text.contains("notes.md"))
        }
    }

    @Test
    fun documentExtractClientOverLiveJniNvTransportCallsRustEngine(): Unit = runBlocking {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_DOCUMENT_EXTRACT_LIB")
            ?: System.getenv("NV_DOCUMENT_EXTRACT_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_document_extract")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build document-extract` to run live JniNvTransport test",
        )

        DocumentExtractModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                DocumentExtractClient(tx).use { client ->
                    val html = "<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>"
                        .toByteArray(Charsets.UTF_8)
                    val kind = client.detectKind("notice.html", html)
                    assertEquals(DocumentKind.Html, kind)
                    assertEquals("text/html", client.detectMime(kind, "notice.html", html))

                    val doc = client.extractBytes("notice.html", html, defaultOpts())
                    assertTrue(doc.text.contains("1,500 € & utilities."))
                    assertFalse(doc.truncated)

                    val asyncDoc = client.extractBytesAsync("notice.html", html, defaultOpts())
                    assertEquals(doc.text, asyncDoc.text)

                    val tmp = File.createTempFile("nv_doc_extract_kt_", ".md")
                    try {
                        tmp.writeText("# Notes\n\nExtracted from disk.\n")
                        val fileDoc = client.extractFileAsync(tmp.absolutePath, defaultOpts())
                        assertEquals(DocumentKind.Markdown, fileDoc.kind)
                        assertTrue(fileDoc.text.contains("Extracted from disk."))
                    } finally {
                        tmp.delete()
                    }

                    assertThrows(Exception::class.java) {
                        tx.invokeSync(
                            DocumentExtractDirectConstants.SERVICE_ID,
                            DocumentExtractDirectConstants.METHOD_DETECT_KIND,
                            byteArrayOf(-1, -1),
                        )
                    }
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
