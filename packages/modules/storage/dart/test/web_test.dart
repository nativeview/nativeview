import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_storage_dart/web.dart';
import 'package:test/test.dart';

void main() {
  group('web.dart entrypoint (zero dart:ffi)', () {
    test('provides InMemoryStorageStore and validateStorageKey without dart:ffi', () {
      final StorageStore store = InMemoryStorageStore();
      final mem = store as InMemoryStorageStore;

      validateStorageKey('prefs', 'theme');
      store.put('prefs', 'theme', 'midnight');
      expect(utf8.decode(store.getValue('prefs', 'theme')!), 'midnight');
      expect(store.getValue('cache', 'theme'), isNull);
      expect(mem.entryCount, 1);
      expect(mem.namespaces, <String>['prefs']);

      expect(store.delete('prefs', 'theme'), isTrue);
      expect(store.delete('prefs', 'theme'), isFalse);
      expect(mem.entryCount, 0);
    });

    test('rejects invalid namespaces and empty keys via web.dart', () {
      expect(() => validateStorageKey('', 'k'), throwsException);
      expect(() => validateStorageKey('bad\u0000ns', 'k'), throwsException);
      expect(() => validateStorageKey('prefs', Uint8List(0)), throwsException);
    });
  });
}
