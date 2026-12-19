import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_document_extract_dart/ffi.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

String? _findRepoRoot() {
  final envRoot = Platform.environment['NV_REPO_ROOT'];
  if (envRoot != null && envRoot.isNotEmpty && File('$envRoot/Cargo.lock').existsSync()) {
    return envRoot;
  }
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      return dir.path;
    }
  }
  return null;
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

ExtractOptions _defaultOpts() => const ExtractOptions(
      maxFileBytes: 32 * 1024 * 1024,
      maxOutputChars: 500000,
      ocrLanguages: <String>['en-US'],
      enableOcr: false,
    );

Future<void> _verifyClient(DocumentExtractClient client, String tmpMdPath) async {
  final html = Uint8List.fromList(
    utf8.encode('<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>'),
  );

  final kind = client.detectKind('notice.html', html);
  expect(kind, DocumentKind.html);
  expect(client.detectMime(kind, 'notice.html', html), 'text/html');
  expect(
    client.detectKind('upload.bin', Uint8List.fromList(utf8.encode('%PDF-1.7\n'))),
    DocumentKind.pdf,
  );

  final doc = client.extractBytes('notice.html', html, _defaultOpts());
  expect(doc.kind, DocumentKind.html);
  expect(doc.mime, 'text/html');
  expect(doc.text, contains('1,500 € & utilities.'));
  expect(doc.truncated, isFalse);

  const tinyOpts = ExtractOptions(
    maxFileBytes: 8,
    maxOutputChars: 500000,
    ocrLanguages: <String>['en-US'],
    enableOcr: false,
  );
  expect(
    () => client.extractBytes('notice.html', html, tinyOpts),
    throwsA(isA<DirectException>()),
  );

  final asyncDoc = await client.extractBytesAsync('notice.html', html, _defaultOpts());
  expect(asyncDoc.text, doc.text);
  expect(asyncDoc.kind, DocumentKind.html);

  final fileDoc = await client.extractFileAsync(tmpMdPath, _defaultOpts());
  expect(fileDoc.kind, DocumentKind.markdown);
  expect(fileDoc.text, contains('Extracted from disk.'));
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_DOCUMENT_EXTRACT_LIB'] ??
      Platform.environment['NV_DOCUMENT_EXTRACT_DYLIB'] ??
      (repoRoot != null
          ? '$repoRoot/target/debug/${_dylibName('nativeview_document_extract')}'
          : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'DocumentExtractClient executes live Rust DirectDocumentExtractEngine via both NvRuntimeRouterTransport and direct FFI',
    () async {
      final api = RuntimeApi.open(rtPath!);
      final docMod = DocumentExtractModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = DocumentExtractClient.transport(router);
      final directClient = DocumentExtractClient.resolve(docMod.library);
      final tmpDir = Directory.systemTemp.createTempSync('nv_doc_extract_dart_');
      final tmpFile = File('${tmpDir.path}/notes.md')
        ..writeAsStringSync('# Notes\n\nExtracted from disk.\n');

      try {
        await _verifyClient(routedClient, tmpFile.path);
        await _verifyClient(directClient, tmpFile.path);

        expect(
          () => router.invokeSync(
            DocumentExtractDirectConstants.serviceId,
            DocumentExtractDirectConstants.methodDetectKind,
            Uint8List.fromList(const <int>[0xFF, 0xFF]),
          ),
          throwsA(isA<DirectException>()),
        );
      } finally {
        tmpDir.deleteSync(recursive: true);
        directClient.dispose();
        router.dispose();
        docMod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build document-extract` to run live libnv_runtime DocumentExtractClient test',
  );
}
