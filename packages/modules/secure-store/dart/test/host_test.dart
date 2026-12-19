import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_secure_store_dart/nativeview_secure_store_dart.dart';
import 'package:test/test.dart';

typedef _GetDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _SetDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _DeleteDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
);

void main() {
  test('default DartSecureStoreHost fails with Unsupported and never falls back to plaintext', () {
    final host = DartSecureStoreHost();
    expect(
      () => host.getValue(nvSurfaceToken(), 'svc', 'acct'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.setValue(nvSurfaceToken(), 'svc', 'acct', Uint8List.fromList(<int>[1, 2, 3])),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.delete(nvSurfaceToken(), 'svc', 'acct'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    // Validation runs before backend check.
    expect(
      () => host.setValue(nvSurfaceToken(), '', 'acct', Uint8List(1)),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(
      () => host.getValue(nvSurfaceToken(), 'svc', 'bad\u0000acct'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
  });

  test('SecureStoreHostRegistration round-trips >18 KiB binary secrets with defensive copying', () {
    final backend = InMemorySecureStoreBackend();
    final host = DartSecureStoreHost(backend: backend);
    final reg = SecureStoreHostRegistration(host);

    try {
      final ops = reg.opsPointer.ref;
      final getFn = ops.getValue.asFunction<_GetDart>();
      final setFn = ops.setValue.asFunction<_SetDart>();
      final delFn = ops.delete.asFunction<_DeleteDart>();
      final surface = nvSurfaceToken(surfaceId: 5, reloadGen: 1);

      final secret = Uint8List.fromList(List<int>.generate(18432, (i) => (i * 29 + 13) & 0xFF));

      HybridArena.using<void>((arena) {
        final svc = arena.strSlice('io.github.nativeview.dart.test');
        final acct = arena.strSlice('master-key');
        final secSlice = arena.bufferSlice(secret);

        // Missing key returns OkNone (1).
        final emptySink = DirectBytesSink();
        try {
          expect(
            getFn(ops.hostCtx, surface, svc.ptr, svc.len, acct.ptr, acct.len, emptySink.nativeFunction, emptySink.context),
            ModStatus.okNone.code,
          );
        } finally {
          emptySink.close();
        }

        expect(setFn(ops.hostCtx, surface, svc.ptr, svc.len, acct.ptr, acct.len, secSlice.ptr, secSlice.len), ModStatus.ok.code);
        // Mutating the original buffer does not alter stored secret.
        secret[0] ^= 0xFF;

        final readSink = DirectBytesSink();
        try {
          expect(
            getFn(ops.hostCtx, surface, svc.ptr, svc.len, acct.ptr, acct.len, readSink.nativeFunction, readSink.context),
            ModStatus.ok.code,
          );
          expect(readSink.bytes.length, 18432);
          expect(readSink.bytes[0], 13);
          expect(readSink.bytes[18431], (18431 * 29 + 13) & 0xFF);
        } finally {
          readSink.close();
        }

        final outDel = arena.allocBytes(1);
        expect(delFn(ops.hostCtx, surface, svc.ptr, svc.len, acct.ptr, acct.len, outDel), ModStatus.ok.code);
        expect(outDel.value, 1);
        expect(delFn(ops.hostCtx, surface, svc.ptr, svc.len, acct.ptr, acct.len, outDel), ModStatus.ok.code);
        expect(outDel.value, 0);
      });
    } finally {
      reg.close();
    }
  });

  test('InMemorySecureStoreBackend, DartSecureStoreHost, and local client avoid defensive copy churn', () {
    final backend = InMemorySecureStoreBackend();
    final host = DartSecureStoreHost(backend: backend);
    final client = backend.toClient();
    final surface = nvSurfaceToken(surfaceId: 1, reloadGen: 1);

    // Mutable secret is copied once into an UnmodifiableUint8ListView; caller mutation is isolated.
    final secret = Uint8List.fromList(const <int>[10, 20, 30, 40]);
    host.setValue(surface, 'svc', 'acct', secret);
    secret[0] = 99;

    final fromBackend = backend.get('svc', 'acct')!;
    final fromHost = host.getValue(surface, 'svc', 'acct')!;
    final fromClient = client.getValue('svc', 'acct')!;
    expect(fromHost, const <int>[10, 20, 30, 40]);
    expect(() => fromHost[0] = 0, throwsUnsupportedError);
    expect(identical(fromBackend, fromHost), isTrue, reason: 'DartSecureStoreHost must not re-copy backend bytes');
    expect(identical(fromBackend, fromClient), isTrue, reason: '_BackendLocalProvider must not re-copy backend bytes');

    // Already-unmodifiable input is stored with 0 copies end-to-end.
    final frozen = Uint8List.fromList(const <int>[1, 2, 3, 4]).asUnmodifiableView();
    client.setValue('svc', 'frozen', frozen);
    expect(identical(client.getValue('svc', 'frozen'), frozen), isTrue);
  });
}
