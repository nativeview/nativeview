import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_document_extract_dart/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Minimal wire [NvServiceTransport] for standalone Dart execution.
/// In an app, load `DocumentExtractModule.load(path)` and pass `NvRuntimeRouterTransport`
/// or `DocumentExtractClient.resolve`.
final class _LocalDocumentExtractTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != DocumentExtractDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final w = WireWriter();
    if (methodId == DocumentExtractDirectConstants.methodDetectKind) {
      final r = WireReader(request);
      final name = r.readStr();
      r.readBytes();
      r.requireEnd();
      final kind = name.endsWith('.html') ? DocumentKind.html : DocumentKind.plainText;
      w.putU32(kind.rawValue);
      return w.toBytes();
    }
    if (methodId == DocumentExtractDirectConstants.methodDetectMime) {
      return Uint8List.fromList(utf8.encode('text/html'));
    }
    if (methodId == DocumentExtractDirectConstants.methodExtractBytes) {
      final r = WireReader(request);
      final name = r.readStr();
      r.readBytes();
      ExtractOptions.decodeWire(r);
      r.requireEnd();
      ExtractedDocument(
        name: name,
        kind: DocumentKind.html,
        mime: 'text/html',
        text: 'Lease Notice\nRent: 1,500 € & utilities.',
        pageCount: null,
        usedOcr: false,
        truncated: false,
        warnings: const <String>[],
      ).encodeWire(w);
      return w.toBytes();
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown method');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  NvServiceRegistry.setDefaultTransport(_LocalDocumentExtractTransport());
  // #region quickstart
  final extractor = DocumentExtractClient();
  final html = Uint8List.fromList(
    utf8.encode('<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>'),
  );

  final kind = extractor.detectKind('notice.html', html);
  assert(kind == DocumentKind.html);
  assert(extractor.detectMime(kind, 'notice.html', html) == 'text/html');

  const opts = ExtractOptions(
    maxFileBytes: 32 * 1024 * 1024,
    maxOutputChars: 500000,
    ocrLanguages: <String>['en-US'],
    enableOcr: false,
  );
  final doc = extractor.extractBytes('notice.html', html, opts);
  assert(doc.text.contains('1,500 € & utilities.') && !doc.truncated);
  // #endregion quickstart
  print('Dart DocumentExtractClient example passed: ${doc.mime}');
}
