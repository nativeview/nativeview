import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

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

typedef _MallocFn = ffi.Pointer<ffi.Uint8> Function(int);
typedef _FreeFn = void Function(ffi.Pointer<ffi.Uint8>);

_NvResolveDefaultDart? _resolvedFn;
bool _lookedUp = false;

_MallocFn? _mallocFn;
_FreeFn? _freeFn;
bool _allocatorLookedUp = false;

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

Uint8List? _capturedBytes;

void _onAssetBytes(
  ffi.Pointer<ffi.Void> ctx,
  ffi.Pointer<ffi.Uint8> ptr,
  int len,
) {
  if (ptr == ffi.nullptr || len <= 0) return;
  _capturedBytes = Uint8List.fromList(ptr.asTypedList(len));
}

Uint8List? _resolveHybridAssetBytesSync(String uri, int maxBytes) {
  final fn = _lookupHybridResolve();
  if (fn == null || !_ensureAllocator() || uri.isEmpty) return null;
  final malloc = _mallocFn!;
  final free = _freeFn!;
  final utf8Bytes = utf8.encode(uri);
  if (utf8Bytes.isEmpty) return null;
  final uriPtr = malloc(utf8Bytes.length);
  if (uriPtr == ffi.nullptr) return null;
  try {
    uriPtr.asTypedList(utf8Bytes.length).setAll(0, utf8Bytes);
    _capturedBytes = null;
    final cb = ffi.Pointer.fromFunction<_NvBytesCbNative>(_onAssetBytes);
    final status = fn(
      uriPtr,
      utf8Bytes.length,
      maxBytes,
      ffi.nullptr,
      cb,
      ffi.nullptr,
    );
    final result = status == 0 ? _capturedBytes : null;
    _capturedBytes = null;
    return result;
  } finally {
    free(uriPtr);
  }
}

/// Resolves `asset://<rel>` off the UI isolate via the linked Rust
/// `nv_assets_hybrid_resolve_default` C ABI (`HybridAssetSource`: `NVAM0001` manifest +
/// SSRF-hardened HTTP + SHA-256 + disk cache).
/// Returns `null` when the native library is not linked or the asset cannot be resolved.
Future<Uint8List?> resolveHybridAssetBytes(String uri, int maxBytes) async {
  if (uri.isEmpty || _lookupHybridResolve() == null || !_ensureAllocator()) {
    return null;
  }
  return Isolate.run(() => _resolveHybridAssetBytesSync(uri, maxBytes));
}
