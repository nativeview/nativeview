import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show visibleForTesting;

final class _NvAssetOwnedBytes extends ffi.Struct {
  external ffi.Pointer<ffi.Uint8> ptr;

  @ffi.Size()
  external int len;

  external ffi.Pointer<ffi.Void> token;
}

typedef _NvBytesCbNative = ffi.Void Function(
  ffi.Pointer<ffi.Void> ctx,
  ffi.Pointer<ffi.Uint8> ptr,
  ffi.Size len,
);

typedef _NvResolveDefaultNative = ffi.Int32 Function(
  ffi.Pointer<ffi.Uint8> uriPtr,
  ffi.Size uriLen,
  ffi.Uint64 maxBytes,
  ffi.Pointer<ffi.Uint64> sizeOut,
  ffi.Pointer<ffi.NativeFunction<_NvBytesCbNative>> onBytes,
  ffi.Pointer<ffi.Void> ctx,
);

typedef _NvResolveDefaultDart = int Function(
  ffi.Pointer<ffi.Uint8> uriPtr,
  int uriLen,
  int maxBytes,
  ffi.Pointer<ffi.Uint64> sizeOut,
  ffi.Pointer<ffi.NativeFunction<_NvBytesCbNative>> onBytes,
  ffi.Pointer<ffi.Void> ctx,
);

typedef _NvResolveDefaultOwnedNative = ffi.Int32 Function(
  ffi.Pointer<ffi.Uint8> uriPtr,
  ffi.Size uriLen,
  ffi.Uint64 maxBytes,
  ffi.Pointer<ffi.Uint64> sizeOut,
  ffi.Pointer<_NvAssetOwnedBytes> out,
);

typedef _NvResolveDefaultOwnedDart = int Function(
  ffi.Pointer<ffi.Uint8> uriPtr,
  int uriLen,
  int maxBytes,
  ffi.Pointer<ffi.Uint64> sizeOut,
  ffi.Pointer<_NvAssetOwnedBytes> out,
);

typedef _NvReleaseOwnedDart = void Function(ffi.Pointer<ffi.Void>);
typedef _MallocFn = ffi.Pointer<ffi.Uint8> Function(int);
typedef _FreeFn = void Function(ffi.Pointer<ffi.Uint8>);

ffi.Pointer<ffi.NativeFunction<_NvResolveDefaultOwnedNative>>? _ownedFnPtr;
ffi.Pointer<ffi.NativeFinalizerFunction>? _ownedReleasePtr;
bool _ownedLookedUp = false;

_NvResolveDefaultDart? _resolvedFn;
bool _lookedUp = false;

_MallocFn? _mallocFn;
_FreeFn? _freeFn;
bool _allocatorLookedUp = false;

bool _lookupHybridOwned() {
  if (_ownedLookedUp) return _ownedFnPtr != null && _ownedReleasePtr != null;
  _ownedLookedUp = true;
  try {
    final lib = ffi.DynamicLibrary.process();
    _ownedFnPtr = lib.lookup<ffi.NativeFunction<_NvResolveDefaultOwnedNative>>(
      'nv_assets_hybrid_resolve_default_owned',
    );
    _ownedReleasePtr = lib.lookup<ffi.NativeFinalizerFunction>(
      'nv_assets_owned_bytes_release',
    );
  } catch (_) {
    _ownedFnPtr = null;
    _ownedReleasePtr = null;
  }
  return _ownedFnPtr != null && _ownedReleasePtr != null;
}

_NvResolveDefaultDart? _lookupHybridResolve() {
  if (_lookedUp) return _resolvedFn;
  _lookedUp = true;
  try {
    final lib = ffi.DynamicLibrary.process();
    _resolvedFn = lib.lookupFunction<_NvResolveDefaultNative, _NvResolveDefaultDart>(
      'nv_assets_hybrid_resolve_default',
    );
  } catch (_) {
    _resolvedFn = null;
  }
  return _resolvedFn;
}

bool _ensureAllocator() {
  if (_allocatorLookedUp) return _mallocFn != null && _freeFn != null;
  _allocatorLookedUp = true;
  try {
    final lib = Platform.isWindows
        ? ffi.DynamicLibrary.open('ucrtbase.dll')
        : ffi.DynamicLibrary.process();
    _mallocFn = lib.lookupFunction<
        ffi.Pointer<ffi.Uint8> Function(ffi.Size),
        _MallocFn>('malloc');
    _freeFn = lib.lookupFunction<
        ffi.Void Function(ffi.Pointer<ffi.Uint8>),
        _FreeFn>('free');
  } catch (_) {
    _mallocFn = null;
    _freeFn = null;
  }
  return _mallocFn != null && _freeFn != null;
}

/// Reusable grow-only native scratch buffer for URI bytes + `NvAssetOwnedBytes` out-struct,
/// eliminating per-call `malloc`/`free` churn in steady state.
final class _ScratchSlot {
  _ScratchSlot(this.ptr, this.cap);
  ffi.Pointer<ffi.Uint8> ptr;
  int cap;
}

const int _kMaxPooledScratch = 4;
const int _kMinScratchCap = 256;
final List<_ScratchSlot> _scratchPool = <_ScratchSlot>[];
int _scratchMallocCount = 0;

/// Exposes total native scratch `malloc` calls on this isolate for zero-alloc regression tests.
@visibleForTesting
int get debugHybridAssetScratchMallocCount => _scratchMallocCount;

/// Resets the scratch `malloc` counter for tests (keeps pooled buffers warm).
@visibleForTesting
void debugResetHybridAssetScratchMallocCount() {
  _scratchMallocCount = 0;
}

_ScratchSlot? _checkoutScratch(int neededBytes) {
  final malloc = _mallocFn!;
  final free = _freeFn!;
  final cap = neededBytes < _kMinScratchCap ? _kMinScratchCap : neededBytes;
  if (_scratchPool.isNotEmpty) {
    final slot = _scratchPool.removeLast();
    if (slot.cap >= cap) return slot;
    free(slot.ptr);
    final grown = malloc(cap);
    if (grown == ffi.nullptr) return null;
    _scratchMallocCount++;
    slot.ptr = grown;
    slot.cap = cap;
    return slot;
  }
  final ptr = malloc(cap);
  if (ptr == ffi.nullptr) return null;
  _scratchMallocCount++;
  return _ScratchSlot(ptr, cap);
}

void _releaseScratch(_ScratchSlot slot) {
  if (_scratchPool.length < _kMaxPooledScratch) {
    _scratchPool.add(slot);
  } else {
    _freeFn!(slot.ptr);
  }
}

/// Encodes [uri] as UTF-8 directly into [dst] (ASCII fast-path avoids allocating a Dart `Uint8List`).
/// Returns the byte length written, or `-1` if [dst] is too small.
int _writeUtf8Into(String uri, ffi.Pointer<ffi.Uint8> dst, int dstCap) {
  final n = uri.length;
  var isAscii = true;
  for (var i = 0; i < n; i++) {
    if (uri.codeUnitAt(i) >= 0x80) {
      isAscii = false;
      break;
    }
  }
  if (isAscii) {
    if (n > dstCap) return -1;
    final view = dst.asTypedList(n);
    for (var i = 0; i < n; i++) {
      view[i] = uri.codeUnitAt(i);
    }
    return n;
  }
  final encoded = utf8.encode(uri);
  if (encoded.length > dstCap) return -1;
  dst.asTypedList(encoded.length).setAll(0, encoded);
  return encoded.length;
}

/// Runs on the worker isolate: invokes `nv_assets_hybrid_resolve_default_owned` and returns the
/// owned `(status, ptrAddr, len, tokenAddr)` tuple (0 bytes copied across isolates).
(int, int, int, int) _invokeOwnedOnWorker(
  int fnAddr,
  int uriAddr,
  int uriLen,
  int maxBytes,
  int outAddr,
) {
  final fn = ffi.Pointer<ffi.NativeFunction<_NvResolveDefaultOwnedNative>>.fromAddress(fnAddr)
      .asFunction<_NvResolveDefaultOwnedDart>();
  final uriPtr = ffi.Pointer<ffi.Uint8>.fromAddress(uriAddr);
  final outPtr = ffi.Pointer<_NvAssetOwnedBytes>.fromAddress(outAddr);
  final status = fn(uriPtr, uriLen, maxBytes, ffi.nullptr, outPtr);
  final ref = outPtr.ref;
  return (status, ref.ptr.address, ref.len, ref.token.address);
}

Uint8List? _capturedBytes;

void _onAssetBytes(
  ffi.Pointer<ffi.Void> ctx,
  ffi.Pointer<ffi.Uint8> ptr,
  int len,
) {
  if (ptr == ffi.nullptr || len <= 0) return;
  _capturedBytes = Uint8List.fromList(ptr.asTypedList(len));
}

Uint8List? _resolveHybridAssetBytesFallbackSync(int uriAddr, int uriLen, int maxBytes) {
  final fn = _lookupHybridResolve();
  if (fn == null || uriLen <= 0) return null;
  _capturedBytes = null;
  final cb = ffi.Pointer.fromFunction<_NvBytesCbNative>(_onAssetBytes);
  final status = fn(
    ffi.Pointer<ffi.Uint8>.fromAddress(uriAddr),
    uriLen,
    maxBytes,
    ffi.nullptr,
    cb,
    ffi.nullptr,
  );
  final result = status == 0 ? _capturedBytes : null;
  _capturedBytes = null;
  return result;
}

/// Zero-copy owned-bytes helper shared by [resolveHybridAssetBytes] and FFI unit tests.
@visibleForTesting
Future<Uint8List?> resolveOwnedAssetWithPointers({
  required ffi.Pointer<ffi.NativeFunction<_NvResolveDefaultOwnedNative>> resolveFnPtr,
  required ffi.Pointer<ffi.NativeFinalizerFunction> releaseFnPtr,
  required String uri,
  required int maxBytes,
}) async {
  if (uri.isEmpty || !_ensureAllocator()) return null;
  final outSize = ffi.sizeOf<_NvAssetOwnedBytes>();
  // Worst-case UTF-8 expansion is 3 bytes per UTF-16 code unit; ASCII fast-path uses `uri.length`.
  final maxUriBytes = uri.length * 3;
  final slot = _checkoutScratch(outSize + maxUriBytes);
  if (slot == null) return null;
  try {
    final uriPtr = ffi.Pointer<ffi.Uint8>.fromAddress(slot.ptr.address + outSize);
    final uriLen = _writeUtf8Into(uri, uriPtr, slot.cap - outSize);
    if (uriLen <= 0) return null;
    final (status, ptrAddr, len, tokenAddr) = await Isolate.run(
      () => _invokeOwnedOnWorker(resolveFnPtr.address, uriPtr.address, uriLen, maxBytes, slot.ptr.address),
    );
    if (status != 0) {
      if (tokenAddr != 0) {
        releaseFnPtr.asFunction<_NvReleaseOwnedDart>()(ffi.Pointer<ffi.Void>.fromAddress(tokenAddr));
      }
      return null;
    }
    if (len <= 0 || ptrAddr == 0) {
      if (tokenAddr != 0) {
        releaseFnPtr.asFunction<_NvReleaseOwnedDart>()(ffi.Pointer<ffi.Void>.fromAddress(tokenAddr));
      }
      return Uint8List(0);
    }
    // Zero-copy Dart external typed data: GC invokes `nv_assets_owned_bytes_release(token)`.
    return ffi.Pointer<ffi.Uint8>.fromAddress(ptrAddr).asTypedList(
      len,
      finalizer: releaseFnPtr,
      token: ffi.Pointer<ffi.Void>.fromAddress(tokenAddr),
    );
  } finally {
    _releaseScratch(slot);
  }
}

/// Resolves `asset://<rel>` off the UI isolate via the linked Rust
/// `nv_assets_hybrid_resolve_default_owned` C ABI (`HybridAssetSource`: `NVAM0001` manifest +
/// SSRF-hardened HTTP + SHA-256 + disk cache), wrapping the owned native buffer as zero-copy
/// Dart external typed data (`Pointer.asTypedList` with native finalizer) and reusing a pooled
/// URI scratch buffer (0 `malloc`/`free` per call in steady state).
///
/// Falls back to borrowed `nv_assets_hybrid_resolve_default` if an older native library is linked.
Future<Uint8List?> resolveHybridAssetBytes(String uri, int maxBytes) async {
  if (uri.isEmpty || !_ensureAllocator()) return null;
  if (_lookupHybridOwned()) {
    return resolveOwnedAssetWithPointers(
      resolveFnPtr: _ownedFnPtr!,
      releaseFnPtr: _ownedReleasePtr!,
      uri: uri,
      maxBytes: maxBytes,
    );
  }
  if (_lookupHybridResolve() == null) return null;
  final slot = _checkoutScratch(uri.length * 3);
  if (slot == null) return null;
  try {
    final uriLen = _writeUtf8Into(uri, slot.ptr, slot.cap);
    if (uriLen <= 0) return null;
    final uriAddr = slot.ptr.address;
    return await Isolate.run(() => _resolveHybridAssetBytesFallbackSync(uriAddr, uriLen, maxBytes));
  } finally {
    _releaseScratch(slot);
  }
}
