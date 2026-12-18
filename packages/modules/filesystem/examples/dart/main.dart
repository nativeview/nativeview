import 'package:nativeview_filesystem_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

String runQuickstart() {
  // #region quickstart
  final fs = FilesystemClient();
  final docs = fs.standardPath(StandardPathKind.documents);
  // #endregion quickstart
  return docs;
}

void main() {
  InMemoryFilesystemLocalProvider().registerDefault();
  try {
    final docs = runQuickstart();
    if (docs != '/mem/documents') {
      throw StateError('unexpected path: $docs');
    }
    print('Dart FilesystemClient example passed: $docs');
  } finally {
    NvServiceRegistry.clear();
  }
}
