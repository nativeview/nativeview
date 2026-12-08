import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_storage_dart/web.dart';
import 'package:test/test.dart';

Uint8List _utf8(String text) => Uint8List.fromList(utf8.encode(text));

void main() {
  group('web.dart entrypoint (zero dart:ffi)', () {
    test('provides InMemoryStorageStore and validateStorageKey without dart:ffi', () {
      final StorageStore store = InMemoryStorageStore();
      final mem = store as InMemoryStorageStore;

      validateStorageKey('prefs', _utf8('theme'));
      store.put('prefs', _utf8('theme'), _utf8('midnight'));
      expect(utf8.decode(store.getValue('prefs', _utf8('theme'))!), 'midnight');
      expect(store.getValue('cache', _utf8('theme')), isNull);
      expect(mem.entryCount, 1);
      expect(mem.namespaces, <String>['prefs']);

      expect(store.delete('prefs', _utf8('theme')), isTrue);
      expect(store.delete('prefs', _utf8('theme')), isFalse);
      expect(mem.entryCount, 0);
    });

    test('rejects invalid namespaces and empty keys via web.dart', () {
      expect(() => validateStorageKey('', _utf8('k')), throwsException);
      expect(() => validateStorageKey('bad\u0000ns', _utf8('k')), throwsException);
      expect(() => validateStorageKey('prefs', Uint8List(0)), throwsException);
    });
  });
}
