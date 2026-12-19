import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_image_flutter/src/hybrid_asset_ffi.dart';

typedef _ResolveOwnedNative = ffi.Int32 Function(
  ffi.Pointer<ffi.Uint8> uriPtr,
  ffi.Size uriLen,
  ffi.Uint64 maxBytes,
  ffi.Pointer<ffi.Uint64> sizeOut,
  ffi.Pointer<ffi.Void> out,
);

/// Compiles a tiny C mock of `nv_assets_hybrid_resolve_default_owned` + `nv_assets_owned_bytes_release`
/// to verify zero-copy external typed data transfer and 0 steady-state URI scratch `malloc`s.
String? _compileMockDylib(Directory tmp) {
  if (!Platform.isMacOS && !Platform.isLinux) return null;
  final cFile = File('${tmp.path}/mock_asset_owned.c');
  final ext = Platform.isMacOS ? 'dylib' : 'so';
  final outLib = '${tmp.path}/libmock_asset_owned.$ext';
  cFile.writeAsStringSync('''
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
  const uint8_t *ptr;
  size_t len;
  void *token;
} NvAssetOwnedBytes;

static int64_t g_releases = 0;

void mock_release(void *token) {
  if (token != NULL) {
    g_releases += 1;
    free(token);
  }
}

int64_t mock_release_count(void) { return g_releases; }

int32_t mock_resolve_owned(
    const uint8_t *uri_ptr,
    size_t uri_len,
    uint64_t max_bytes,
    uint64_t *size_out,
    NvAssetOwnedBytes *out) {
  (void)size_out;
  if (uri_ptr == NULL || uri_len == 0 || out == NULL) return 2;
  const size_t n = 65536u;
  if (n > max_bytes) return 7;
  uint8_t *buf = (uint8_t *)malloc(n);
  if (buf == NULL) return 8;
  memset(buf, (int)(uri_ptr[uri_len - 1u] & 0x7Fu), n);
  buf[0] = (uint8_t)uri_len;
  out->ptr = buf;
  out->len = n;
  out->token = buf;
  return 0;
}
''');
  final args = Platform.isMacOS
      ? <String>['-O2', '-dynamiclib', cFile.path, '-o', outLib]
      : <String>['-O2', '-shared', '-fPIC', cFile.path, '-o', outLib];
  final res = Process.runSync('cc', args);
  return res.exitCode == 0 ? outLib : null;
}

void main() {
  test('resolveOwnedAssetWithPointers reuses URI scratch buffer (0 steady-state mallocs) and wraps external typed data',
      () async {
    final tmp = Directory.systemTemp.createTempSync('nv_hybrid_asset_ffi_test_');
    addTearDown(() {
      if (tmp.existsSync()) tmp.deleteSync(recursive: true);
    });
    final dylibPath = _compileMockDylib(tmp);
    if (dylibPath == null) return;

    final lib = ffi.DynamicLibrary.open(dylibPath);
    final resolvePtr = lib.lookup<ffi.NativeFunction<ffi.Int32 Function(
      ffi.Pointer<ffi.Uint8>,
      ffi.Size,
      ffi.Uint64,
      ffi.Pointer<ffi.Uint64>,
      ffi.Pointer<ffi.Void>,
    )>>('mock_resolve_owned');
    final releasePtr = lib.lookup<ffi.NativeFinalizerFunction>('mock_release');

    // Warm up the pooled scratch slot once.
    final first = await resolveOwnedAssetWithPointers(
      resolveFnPtr: resolvePtr.cast(),
      releaseFnPtr: releasePtr,
      uri: 'asset://icons/logo.png',
      maxBytes: 1024 * 1024,
    );
    expect(first, isNotNull);
    expect(first!.length, 65536);
    expect(first[0], 'asset://icons/logo.png'.length);
    expect(first[1], 'g'.codeUnitAt(0));

    // Steady-state guard: 20 subsequent calls must perform 0 URI scratch `malloc` calls.
    debugResetHybridAssetScratchMallocCount();
    for (var i = 0; i < 20; i++) {
      final bytes = await resolveOwnedAssetWithPointers(
        resolveFnPtr: resolvePtr.cast(),
        releaseFnPtr: releasePtr,
        uri: 'asset://gallery/item_$i.png',
        maxBytes: 1024 * 1024,
      );
      expect(bytes, isNotNull);
      expect(bytes!.length, 65536);
      expect(bytes[0], 'asset://gallery/item_$i.png'.length);
    }
    expect(
      debugHybridAssetScratchMallocCount,
      0,
      reason: 'URI scratch buffer must be reused with 0 mallocs in steady state',
    );
  });
}
