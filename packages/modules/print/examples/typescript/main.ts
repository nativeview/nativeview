import { ColorMode, DuplexMode, Orientation, PaperSize, PrintClient } from '../../web/ts/print_hybrid.generated.js';

export async function printInvoice(pdfBytes: Uint8Array) {
  // #region print
  const client = new PrintClient();
  const caps = client.capabilities();
  if (!caps.canPrint || !caps.supportsPdf) return null;
  return client.printPdf(pdfBytes, {
    jobName: 'Invoice #1042',
    paperSize: PaperSize.A4,
    customWidthPt: 595.28,
    customHeightPt: 841.89,
    orientation: Orientation.Portrait,
    colorMode: ColorMode.Color,
    duplex: DuplexMode.None,
    margins: { topPt: 54, rightPt: 54, bottomPt: 54, leftPt: 54 },
    copies: 1,
    printBackgrounds: true,
    pageRanges: '',
  });
  // #endregion print
}
