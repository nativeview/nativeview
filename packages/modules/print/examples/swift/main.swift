import Foundation
import NativeViewPrintApple

func printInvoice(pdfBytes: [UInt8]) async throws -> PrintResult? {
    // #region print
    let client = PrintClient()
    let caps = try client.capabilities()
    guard caps.canPrint && caps.supportsPdf else { return nil }
    let options = PrintOptions(
        jobName: "Invoice #1042", paperSize: .a4, customWidthPt: 595.28, customHeightPt: 841.89,
        orientation: .portrait, colorMode: .color, duplex: .none,
        margins: PageMargins(topPt: 54, rightPt: 54, bottomPt: 54, leftPt: 54),
        copies: 1, printBackgrounds: true, pageRanges: ""
    )
    return try await client.printPdf(pdfBytes: pdfBytes, options: options)
    // #endregion print
}
