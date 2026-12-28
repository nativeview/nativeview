package io.github.nativeview.print.example

import io.github.nativeview.hybrid.*

suspend fun printInvoice(client: PrintClient, pdfBytes: ByteArray): PrintResult? {
    // #region print
    val caps = client.capabilities()
    if (!caps.canPrint || !caps.supportsPdf) return null
    val options = PrintOptions(
        jobName = "Invoice #1042", paperSize = PaperSize.A4,
        customWidthPt = 595.28, customHeightPt = 841.89,
        orientation = Orientation.Portrait, colorMode = ColorMode.Color, duplex = DuplexMode.None,
        margins = PageMargins(54.0, 54.0, 54.0, 54.0),
        copies = 1u, printBackgrounds = true, pageRanges = ""
    )
    return client.printPdf(pdfBytes, options)
    // #endregion print
}
