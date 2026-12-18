import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_secure_store_dart/web.dart';

Uint8List? runQuickstart() {
  // #region quickstart
  final store = SecureStoreClient();
  store.setValue('com.example.myapp', 'api-token', Uint8List.fromList(utf8.encode('sk_demo')));
  final secret = store.getValue('com.example.myapp', 'api-token');
  store.delete('com.example.myapp', 'api-token');
  // #endregion quickstart
  return secret;
}

void main() {
  InMemorySecureStoreBackend().registerDefault();
  try {
    final secret = runQuickstart();
    if (secret == null || utf8.decode(secret) != 'sk_demo') {
      throw StateError('unexpected secret');
    }
    print('Dart SecureStoreClient example passed');
  } finally {
    NvServiceRegistry.clear();
  }
}
