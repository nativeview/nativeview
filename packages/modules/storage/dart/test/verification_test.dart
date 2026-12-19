import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_storage_dart/nativeview_storage_dart.dart';
import 'package:test/test.dart';

Uint8List _utf8(String text) => Uint8List.fromList(utf8.encode(text));

void main() {
  group('InMemoryStorageStore & validation', () {
    test('isolates namespaces, copies bytes defensively, and handles binary keys', () {
      final store = InMemoryStorageStore();
      final key = Uint8List.fromList(<int>[0x00, 0xFF, 0x10, 0x2A]);
      final value = Uint8List.fromList(<int>[1, 2, 3, 4]);

      store.put('alpha', key, value);
      value[0] = 99;

      expect(store.entryCount, 1);
      expect(store.namespaces, <String>['alpha']);
      expect(store.getValue('beta', key), isNull);

      final read = store.getValue('alpha', key);
      expect(read, Uint8List.fromList(<int>[1, 2, 3, 4]));
      expect(() => read![1] = 88, throwsUnsupportedError);
      // Zero-copy read guard: repeated reads return the exact same view without copying.
      expect(identical(store.getValue('alpha', key), read), isTrue);
      // Zero-copy put guard: already-unmodifiable input is stored without copying.
      final frozen = Uint8List.fromList(<int>[5, 6, 7, 8]).asUnmodifiableView();
      store.put('alpha', key, frozen);
      expect(identical(store.getValue('alpha', key), frozen), isTrue);

      expect(store.delete('alpha', key), isTrue);
      expect(store.delete('alpha', key), isFalse);
      expect(store.entryCount, 0);
      expect(store.namespaces, isEmpty);
    });

    test('rejects empty namespace, NUL namespace, and empty key', () {
      final store = InMemoryStorageStore();
      expect(() => store.put('', _utf8('k'), _utf8('v')), throwsA(isA<DirectException>()));
      expect(() => store.put('ns\u0000bad', _utf8('k'), _utf8('v')), throwsA(isA<DirectException>()));
      expect(() => store.put('ns', Uint8List(0), _utf8('v')), throwsA(isA<DirectException>()));
    });
  });

  group('StorageBatch wire encoding', () {
    test('encodes put/get/delete ops and resets cleanly', () {
      final batch = StorageBatch();
      expect(batch.isBatchEmpty, isTrue);

      batch.put('prefs', _utf8('theme'), _utf8('dark'));
      final getTok = batch.getValue('prefs', _utf8('theme'));
      final delTok = batch.delete('prefs', _utf8('theme'));

      expect(batch.opCount, 3);
      expect(batch.expectedReplies, 2);
      expect(getTok, isA<BatchReplyToken<Uint8List?>>());
      expect(delTok, isA<BatchReplyToken<bool>>());
      expect(batch.batchBytes().length, greaterThan(16));

      batch.resetBatch();
      expect(batch.isBatchEmpty, isTrue);
      expect(batch.opCount, 0);
      expect(batch.expectedReplies, 0);
    });
  });

  group('StorageClient live Rust WAL FFI', () {
    final dylibPath = Platform.environment['NV_STORAGE_DYLIB'];

    test(
      'executes put, getValue, delete, and atomic StorageBatch against libnativeview_storage',
      () {
        final lib = ffi.DynamicLibrary.open(dylibPath!);
        final client = StorageClient.resolve(lib);
        try {
          client.put('app', _utf8('greeting'), _utf8('hello-dart-ffi'));
          final single = client.getValue('app', _utf8('greeting'));
          expect(single, isNotNull);
          expect(utf8.decode(single!), 'hello-dart-ffi');

          // Coalesced batch: 2 puts + get + delete + post-delete get in 1 FFI call.
          final batch = StorageBatch();
          batch
            ..put('batch', _utf8('k1'), _utf8('v1'))
            ..put('batch', _utf8('k2'), _utf8('v2'));
          final tokK1 = batch.getValue('batch', _utf8('k1'));
          final tokDel = batch.delete('batch', _utf8('k1'));
          final tokGone = batch.getValue('batch', _utf8('k1'));

          final replies = client.submitBatch(batch);
          expect(utf8.decode(replies.read(tokK1)!), 'v1');
          expect(replies.read(tokDel), isTrue);
          expect(replies.read(tokGone), isNull);

          // Single read confirms k2 persisted and greeting deletes cleanly.
          expect(utf8.decode(client.getValue('batch', _utf8('k2'))!), 'v2');
          expect(client.delete('app', _utf8('greeting')), isTrue);
          expect(client.getValue('app', _utf8('greeting')), isNull);
        } finally {
          client.dispose();
        }
      },
      skip: (dylibPath == null || dylibPath.isEmpty)
          ? 'set NV_STORAGE_DYLIB to libnativeview_storage to run live Rust WAL FFI test'
          : false,
    );
  });
}
