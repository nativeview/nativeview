/// Web-safe test suite verifying `package:nativeview_secure_store_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_secure_store_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe secure-store validates keys and supports MemorySecureStoreBackend', () {
    expect(
      () => validateSecureStoreKey('', 'alice'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(
      () => validateSecureStoreKey('svc', 'bad\u0000key'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    validateSecureStoreKey('dev.nativeview.app', 'session');

    final mem = InMemorySecureStoreBackend();
    final secret = Uint8List.fromList(const <int>[1, 2, 3, 4]);
    mem.set('dev.nativeview.app', 'session', secret);
    expect(mem.get('dev.nativeview.app', 'session'), secret);
    expect(mem.delete('dev.nativeview.app', 'session'), isTrue);
    expect(mem.get('dev.nativeview.app', 'session'), isNull);
  });
}
