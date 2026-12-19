package io.github.nativeview.documentextract.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.DocumentExtractClient
import io.github.nativeview.hybrid.DocumentExtractDirectConstants
import io.github.nativeview.hybrid.DocumentKind
import io.github.nativeview.hybrid.ExtractOptions
import io.github.nativeview.hybrid.ExtractedDocument

/**
 * Minimal wire [NvTransport] for standalone desktop JVM execution.
 * In an Android app, load `DocumentExtractModule.load()` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalDocumentExtractTransport : NvTransport {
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
            DocumentExtractDirectConstants.METHOD_DETECT_MIME -> "text/html".toByteArray(Charsets.UTF_8)
            DocumentExtractDirectConstants.METHOD_EXTRACT_BYTES -> {
                val r = WireCodec.Reader(request)
                val name = r.readStr()
                r.readBytes()
                ExtractOptions.decodeWire(r)
                r.requireEnd()
                val doc = ExtractedDocument(
                    name = name,
                    kind = DocumentKind.Html,
                    mime = "text/html",
                    text = "Lease Notice\nRent: 1,500 € & utilities.",
                    pageCount = null,
                    usedOcr = false,
                    truncated = false,
                    warnings = emptyList(),
                )
                WireCodec.Writer().apply { doc.encodeWire(this) }.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() {
    NvServiceRegistry.setDefaultTransport(LocalDocumentExtractTransport())

    // #region quickstart
    DocumentExtractClient().use { extractor ->
        val html = "<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>"
            .toByteArray(Charsets.UTF_8)

        val kind = extractor.detectKind("notice.html", html)
        check(kind == DocumentKind.Html)
        check(extractor.detectMime(kind, "notice.html", html) == "text/html")

        val opts = ExtractOptions(
            maxFileBytes = 32L * 1024L * 1024L,
            maxOutputChars = 500_000,
            ocrLanguages = listOf("en-US"),
            enableOcr = false,
        )
        val doc = extractor.extractBytes("notice.html", html, opts)
        check(doc.text.contains("1,500 € & utilities.") && !doc.truncated)
        println("Kotlin DocumentExtractClient example passed: ${doc.mime}")
    }
    // #endregion quickstart
}
