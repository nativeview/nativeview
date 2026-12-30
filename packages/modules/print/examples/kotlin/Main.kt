package io.github.nativeview.print.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import kotlinx.coroutines.runBlocking

private class DemoPrintProvider : PrintProvider {
    val queue = mutableListOf<PrintOptions>()

    override fun capabilities(surfaceToken: Long) =
        PrintCapabilities(canPrint = true, supportsPdf = true, supportsColorMode = true)

    override fun printPdf(
        surfaceToken: Long,
        requestId: Long,
        pdfBytes: ByteArray,
        options: PrintOptions,
        onDone: (Int, PrintResult?) -> Unit,
    ) {
        if (pdfBytes.isEmpty() || options.copies < 1) {
            onDone(ModStatus.INVALID_ARG.code, null)
            return
        }
        queue.add(options)
        onDone(ModStatus.OK.code, PrintResult(outcome = PrintOutcome.Queued, jobId = "job-${queue.size}"))
    }

    override fun printCurrent(
        surfaceToken: Long,
        requestId: Long,
        options: PrintOptions,
        onDone: (Int, PrintResult?) -> Unit,
    ) = onDone(ModStatus.UNSUPPORTED.code, null)

    override fun printHtml(
        surfaceToken: Long,
        requestId: Long,
        html: String,
        options: PrintOptions,
        onDone: (Int, PrintResult?) -> Unit,
    ) = onDone(ModStatus.UNSUPPORTED.code, null)

    override fun cancelActive(surfaceToken: Long) {}
}

suspend fun printInvoice(client: PrintClient, pdfBytes: ByteArray): PrintResult? {
    // #region print
    val caps = client.capabilities()
    if (!caps.canPrint || !caps.supportsPdf) return null
    val options = PrintOptions(
        jobName = "Invoice #1042", paperSize = PaperSize.A4,
        customWidthPt = 595.28, customHeightPt = 841.89,
        orientation = Orientation.Portrait, colorMode = ColorMode.Color, duplex = DuplexMode.None,
        margins = PageMargins(54.0, 54.0, 54.0, 54.0),
        copies = 1, printBackgrounds = true, pageRanges = ""
    )
    return client.printPdf(pdfBytes, options)
    // #endregion print
}

fun main() = runBlocking {
    val provider = DemoPrintProvider()
    NvServiceRegistry.registerProvider(PrintDirectConstants.SERVICE_ID, provider)
    try {
        val pdf = "%PDF-1.4\n%%EOF\n".encodeToByteArray()
        val result = checkNotNull(printInvoice(PrintClient(), pdf))
        check(result == PrintResult(outcome = PrintOutcome.Queued, jobId = "job-1"))
        val job = provider.queue.single()
        check(job.jobName == "Invoice #1042" && job.paperSize == PaperSize.A4 && job.copies == 1)
        println("Kotlin PrintClient example passed: ${result.jobId}")
    } finally {
        NvServiceRegistry.clear()
    }
}
