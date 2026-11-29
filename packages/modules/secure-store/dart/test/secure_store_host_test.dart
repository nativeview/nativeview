import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';
import 'package:nve_secure_store_dart/nve_secure_store_dart.dart';
import 'package:test/test.dart';

typedef _GetDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _SetDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _DeleteDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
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
      () => host.getValue(nveSurfaceToken(), 'svc', 'acct'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.setValue(nveSurfaceToken(), 'svc', 'acct', Uint8List.fromList(<int>[1, 2, 3])),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.delete(nveSurfaceToken(), 'svc', 'acct'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    // Validation runs before backend check.
    expect(
      () => host.setValue(nveSurfaceToken(), '', 'acct', Uint8List(1)),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(
      () => host.getValue(nveSurfaceToken(), 'svc', 'bad\u0000acct'),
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
      final surface = nveSurfaceToken(surfaceId: 5, reloadGen: 1);

      final secret = Uint8List.fromList(List<int>.generate(18432, (i) => (i * 29 + 13) & 0xFF));

      HybridArena.using<void>((arena) {
        final svc = arena.strSlice('dev.nve.dart.test');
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
}
