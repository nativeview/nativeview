/// Native `dart:ffi` Direct-FFI helpers, chunked bump arena, and isolate scratch slices shared
/// by every `nativeview-codegen` generated Dart hybrid module.
///
/// Zero external package dependencies (uses libc `calloc` / `free` directly via `dart:ffi`).
/// Pure-Dart web-safe types live in `package:nativeview_host/nativeview_host.dart`.
library;

import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import '../codec/bin.dart';
import '../runtime/direct_hybrid.dart';
import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_abi_ffi.generated.dart';
import '../generated/nv_runtime_abi.generated.dart';
import 'native_heap.dart';
import '../runtime/service_transport.dart' show NvCancelToken;
import '../codec/utf8.dart';
import '../codec/wire.dart' show nvRawBytes;

part 'hybrid_direct.dart';

/// Chunked, zero-initialized native bump arena backing synchronous `dart:ffi` hybrid calls.
///
/// Use [HybridArena.using] so every slab is deterministically released even when an encoding or
/// native call throws. Earlier chunks never move until [dispose], so interior pointers inside
/// `NvValue` trees and `NvMapEntry[]` slices remain stable for the entire call.
final class HybridArena {
  HybridArena({int initialChunkBytes = 4096}) : _chunkSize = _validateInitialChunk(initialChunkBytes);

  static const int _minChunkBytes = 256;
  static const int _maxDoublingChunkBytes = 16 * 1024 * 1024;
  static const int _maxAllocBytes = 0x3FFFFFFF;

  static int _validateInitialChunk(int initialChunkBytes) {
    RangeError.checkValueInInterval(initialChunkBytes, 0, _maxAllocBytes, 'initialChunkBytes');
    return initialChunkBytes < _minChunkBytes ? _minChunkBytes : initialChunkBytes;
  }

  final int _chunkSize;
  final List<ffi.Pointer<ffi.Uint8>> _chunks = <ffi.Pointer<ffi.Uint8>>[];
  ffi.Pointer<ffi.Uint8> _current = ffi.nullptr;
  int _capacity = 0;
  int _offset = 0;
  bool _disposed = false;

  /// Number of live native heap slabs currently owned by this arena (0 after [dispose]).
  int get allocatedChunkCount => _chunks.length;

  /// Whether [dispose] has already released all native slabs.
  bool get isDisposed => _disposed;

  /// Runs [body] synchronously with a scoped [HybridArena] and frees all native slabs in `finally`.
  ///
  /// Throws [StateError] if [body] returns a [Future] (the arena is disposed before async work completes).
  static T using<T>(T Function(HybridArena arena) body, {int initialChunkBytes = 4096}) {
    final arena = HybridArena(initialChunkBytes: initialChunkBytes);
    try {
      final result = body(arena);
      if (result is Future<Object?>) {
        throw StateError('HybridArena.using is synchronous; do not return a Future');
      }
      return result;
    } finally {
      arena.dispose();
    }
  }

  void _ensureLive() {
    if (_disposed) {
      throw StateError('HybridArena has already been disposed');
    }
  }

  /// Allocates [byteCount] zero-initialized bytes aligned to [align] (power of two in `1..=8`).
  ffi.Pointer<ffi.Uint8> allocBytes(int byteCount, {int align = 8}) {
    _ensureLive();
    RangeError.checkNotNegative(byteCount, 'byteCount');
    if (align <= 0 || align > 8 || (align & (align - 1)) != 0) {
      throw RangeError.value(align, 'align', 'must be a power of two in 1..=8');
    }
    if (byteCount > _maxAllocBytes) {
      throw BinCodecException(BinErrorKind.tooLarge, 'arena allocation $byteCount bytes');
    }
    final size = byteCount == 0 ? 1 : byteCount;
    final aligned = (_offset + (align - 1)) & ~(align - 1);
    if (_current != ffi.nullptr && aligned + size <= _capacity) {
      final ptr = ffi.Pointer<ffi.Uint8>.fromAddress(_current.address + aligned);
      _offset = aligned + size;
      return ptr;
    }
    final int doubled;
    if (_capacity <= 0) {
      doubled = _chunkSize;
    } else {
      final twice = _capacity * 2;
      doubled = twice > _maxDoublingChunkBytes ? _maxDoublingChunkBytes : twice;
    }
    final nextCap = size > doubled ? size : doubled;
    final chunk = NativeHeap.zeroed<ffi.Uint8>(nextCap);
    _chunks.add(chunk);
    _current = chunk;
    _capacity = nextCap;
    _offset = size;
    return chunk;
  }

  /// Allocates a single zero-initialized `ffi.Struct` slot of [byteSize] bytes.
  ffi.Pointer<T> allocStruct<T extends ffi.Struct>(int byteSize) =>
      allocBytes(byteSize, align: 8).cast<T>();

  /// Allocates a contiguous zero-initialized array of [count] `ffi.Struct` items.
  ffi.Pointer<T> allocStructArray<T extends ffi.Struct>(int elementSize, int count) {
    _ensureLive();
    RangeError.checkNotNegative(count, 'count');
    if (count == 0) {
      return ffi.nullptr.cast<T>();
    }
    if (elementSize <= 0 || count > _maxAllocBytes ~/ elementSize) {
      throw BinCodecException(BinErrorKind.tooLarge, 'array $count * $elementSize');
    }
    return allocBytes(elementSize * count, align: 8).cast<T>();
  }

  /// Encodes non-empty [value] as strict UTF-8 once into this arena.
  ffi.Pointer<ffi.Uint8> _encodeStr(String value, int byteLen) {
    final buf = allocBytes(byteLen, align: 1);
    encodeUtf8Into(value, buf.asTypedList(byteLen), 0);
    return buf;
  }

  /// Encodes [value] as strict UTF-8 directly into this arena (zero intermediate list) and writes
  /// the resulting slice into [target]. Throws [BinCodecException] (`invalidUtf8`) on a lone
  /// UTF-16 surrogate.
  void writeStrSlice(NvStrSlice target, String value) {
    _ensureLive();
    final byteLen = utf8EncodedLength(value);
    target
      ..ptr = byteLen == 0 ? ffi.nullptr : _encodeStr(value, byteLen)
      ..len = byteLen;
  }

  ffi.Pointer<ffi.Uint8> _copyBytes(List<int> bytes) {
    _ensureLive();
    if (bytes.isEmpty) return ffi.nullptr;
    final buf = allocBytes(bytes.length, align: 1);
    buf.asTypedList(bytes.length).setAll(0, bytes);
    return buf;
  }

  /// Copies pre-validated UTF-8 [utf8Bytes] into this arena and writes the slice into [target].
  void writeUtf8BytesSlice(NvStrSlice target, List<int> utf8Bytes) {
    final buf = _copyBytes(utf8Bytes);
    target
      ..ptr = buf
      ..len = utf8Bytes.length;
  }

  /// Copies raw bytes ([Uint8List] / [List<int>]), or encodes a strict UTF-8 [String], once into
  /// this arena and writes the slice into [target].
  void writeBytesSlice(NvBufferSlice target, Object data) {
    _ensureLive();
    if (data is String) {
      final byteLen = utf8EncodedLength(data);
      target
        ..ptr = byteLen == 0 ? ffi.nullptr : _encodeStr(data, byteLen)
        ..len = byteLen;
      return;
    }
    final bytes = nvRawBytes(data);
    target
      ..ptr = _copyBytes(bytes)
      ..len = bytes.length;
  }

  /// Returns a borrowed [NvStrSlice] containing strict UTF-8 bytes of [value].
  /// An empty string returns a zero-initialized struct without allocating a native slab.
  NvStrSlice strSlice(String value) {
    _ensureLive();
    if (value.isEmpty) {
      return ffi.Struct.create<NvStrSlice>();
    }
    final slot = allocStruct<NvStrSlice>(ffi.sizeOf<NvStrSlice>());
    writeStrSlice(slot.ref, value);
    return slot.ref;
  }

  /// Returns a borrowed [NvBufferSlice] holding [data] ([Uint8List], [List<int>], or UTF-8 [String]).
  /// An empty input returns a zero-initialized struct without allocating a native slab.
  NvBufferSlice bufferSlice(Object data) {
    _ensureLive();
    if (data is String ? data.isEmpty : nvRawBytes(data).isEmpty) {
      return ffi.Struct.create<NvBufferSlice>();
    }
    final slot = allocStruct<NvBufferSlice>(ffi.sizeOf<NvBufferSlice>());
    writeBytesSlice(slot.ref, data);
    return slot.ref;
  }

  /// Releases every native slab owned by this arena. Idempotent.
  void dispose() {
    if (_disposed) {
      return;
    }
    _disposed = true;
    for (final chunk in _chunks) {
      NativeHeap.free(chunk);
    }
    _chunks.clear();
    _current = ffi.nullptr;
    _capacity = 0;
    _offset = 0;
  }
}

/// Package-internal validator for a `(ptr, len)` pair returned across the C ABI (guarding signed
/// `ffi.Size` and `(nullptr, len != 0)`), returning a zero-copy native view (or empty `Uint8List`).
Uint8List checkedNativeBytes(ffi.Pointer<ffi.Uint8> ptr, int len) {
  if (len < 0 || len > 0xFFFFFFFF) {
    throw BinCodecException(BinErrorKind.tooLarge, 'invalid native buffer length $len');
  }
  if (len == 0) {
    return Uint8List(0);
  }
  if (ptr == ffi.nullptr) {
    throw const BinCodecException(BinErrorKind.truncated, 'null native buffer pointer with non-zero length');
  }
  return ptr.asTypedList(len);
}

// Reusable isolate-local scratch block with re-entrancy guard (avoids per-call HybridArena calloc/free).
ffi.Pointer<ffi.Uint8> _isolateScratchPtr = ffi.nullptr;
int _isolateScratchCap = 0;
bool _isolateScratchInUse = false;

/// Runs [body] with a native `(ptr, len)` staging buffer containing [bytes] using a reusable
/// isolate-local scratch block (0 `calloc`/`free` in steady state; falls back to temporary
/// allocation on nested re-entrancy).
T withNativeScratchSlice<T>(
  Uint8List bytes,
  T Function(ffi.Pointer<ffi.Uint8> ptr, int len) body,
) {
  final len = bytes.length;
  if (len == 0) {
    return body(ffi.nullptr, 0);
  }
  if (_isolateScratchInUse) {
    final temp = NativeHeap.zeroed<ffi.Uint8>(len);
    try {
      temp.asTypedList(len).setRange(0, len, bytes);
      return body(temp, len);
    } finally {
      NativeHeap.free(temp);
    }
  }
  _isolateScratchInUse = true;
  try {
    if (len > _isolateScratchCap) {
      final cap = len < 4096 ? 4096 : len * 2;
      final next = NativeHeap.zeroed<ffi.Uint8>(cap);
      NativeHeap.free(_isolateScratchPtr);
      _isolateScratchPtr = next;
      _isolateScratchCap = cap;
    }
    _isolateScratchPtr.asTypedList(len).setRange(0, len, bytes);
    return body(_isolateScratchPtr, len);
  } finally {
    _isolateScratchInUse = false;
  }
}
