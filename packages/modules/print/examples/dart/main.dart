import 'dart:typed_data';
import 'package:nativeview_print_dart/web.dart';

Future<PrintResult?> printInvoice(Uint8List pdfBytes) async {
  // #region print
  final client = PrintClient();
  final caps = client.capabilities();
  if (!caps.canPrint || !caps.supportsPdf) return null;
  final options = PrintOptions(
    jobName: 'Invoice #1042',
    paperSize: PaperSize.a4,
    customWidthPt: 595.28,
    customHeightPt: 841.89,
    orientation: Orientation.portrait,
    colorMode: ColorMode.color,
    duplex: DuplexMode.none,
    margins: PageMargins(topPt: 54, rightPt: 54, bottomPt: 54, leftPt: 54),
    copies: 1,
    printBackgrounds: true,
    pageRanges: '',
  );
  return client.printPdf(pdfBytes, options);
  // #endregion print
}
