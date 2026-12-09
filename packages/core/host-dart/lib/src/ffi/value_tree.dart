/// Native `NvValue` FFI tree builder and direct hybrid view props encoder backed by [HybridArena].
///
/// Matches `nv::host::NvValueTree` in `packages/core/host-cxx`: materializes `DynamicValue` and
/// Dart object graphs into true C-ABI `NvValue` trees (`NULL`/`BOOL`/`I64`/`F64`/`STR`/`BYTES`/
/// `ARRAY`/`MAP`) inside a single scoped [HybridArena] so `HybridType::Value` props and parameters
/// cross FFI losslessly without ever double-wrapping in `NV_VAL_BYTES`.
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import '../codec/bin.dart';
import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_abi_ffi.generated.dart';
import 'hybrid.dart';
import '../runtime/hybrid.dart';
import '../codec/utf8.dart';

/// Native `NvValue` tree allocated inside a caller-owned [HybridArena].
///
/// Strings, bytes, map keys, and nested container arrays (`NvValue[]` / `NvMapEntry[]`) all
/// borrow the arena's slabs and are freed deterministically when `HybridArena.using` finishes.
final class NvValueTree {
  NvValueTree._(this.rootPtr);

  /// Materializes a validated [DynamicValue] into [arena] with its true `NvValue` tags.
  factory NvValueTree.fromDynamic(HybridArena arena, DynamicValue value) {
    final slot = arena.allocStruct<NvValue>(ffi.sizeOf<NvValue>());
    writeDynamic(arena, slot.ref, value);
    return NvValueTree._(slot);
  }

  /// Validates and materializes the next `NvBinValue` from [reader] into [arena].
  factory NvValueTree.fromReader(HybridArena arena, BinReader reader) {
    final slot = arena.allocStruct<NvValue>(ffi.sizeOf<NvValue>());
    writeFromReader(arena, slot.ref, reader);
    return NvValueTree._(slot);
  }

  /// Materializes a Dart value graph (`null`, `bool`, `int`, `double`, `String`, `Uint8List`,
  /// [DynamicValue], `List<Object?>`, `Map<String, Object?>`) directly into [arena].
  factory NvValueTree.fromObject(HybridArena arena, Object? value) {
    final slot = arena.allocStruct<NvValue>(ffi.sizeOf<NvValue>());
    writeObject(arena, slot.ref, value);
    return NvValueTree._(slot);
  }

  /// Pointer to the root `NvValue` inside the backing [HybridArena].
  final ffi.Pointer<NvValue> rootPtr;

  /// Root `NvValue` struct by value (for C ABI signatures taking `NvValue`).
  NvValue get root => rootPtr.ref;

  /// Writes a validated [DynamicValue] directly into [target] using [arena] for nested storage.
  static void writeDynamic(HybridArena arena, NvValue target, DynamicValue value) {
    _writeValidated(arena, target, value.reader, 0);
  }

  /// Validates the next `NvBinValue` from [reader] and writes it directly into [target].
  static void writeFromReader(HybridArena arena, NvValue target, BinReader reader) {
    final raw = reader.readCheckedValue();
    _writeValidated(arena, target, BinReader(raw), 0);
  }

  /// Materializes a Dart value graph directly into [target] using [arena] for nested storage.
  static void writeObject(HybridArena arena, NvValue target, Object? value) {
    _writeObject(arena, target, value, 0);
  }

  /// Encodes a native [NvValue] tree back into a validated [DynamicValue] (`NvBinValue` bytes).
  ///
  /// Invalid UTF-8 in a string or map key throws, unless [lossyUtf8] replaces it with U+FFFD
  /// (for app-emitted values, where one malformed string must not drop the whole event batch).
  static DynamicValue toDynamicValue(NvValue value, {bool lossyUtf8 = false}) {
    final writer = BinWriter();
    _encodeNativeValue(writer, value, 0, lossyUtf8);
    return DynamicValue(writer.bytes);
  }

  /// UTF-8 bytes of a native string slice, validated, or repaired to U+FFFD when [lossy].
  static Uint8List _utf8Of(NvStrSlice s, bool lossy, String what) {
    final bytes = checkedNativeBytes(s.ptr, s.len);
    if (isValidUtf8(bytes)) {
      return bytes;
    }
    if (lossy) {
      return utf8.encode(utf8.decode(bytes, allowMalformed: true));
    }
    throw BinCodecException(BinErrorKind.invalidUtf8, 'invalid UTF-8 in $what');
  }

  static void _writeObject(HybridArena arena, NvValue target, Object? value, int depth) {
    if (value == null) {
      target.tag = NvValueTag.nullValue.code;
      target.data.i64Val = 0;
      return;
    }
    if (value is bool) {
      target.tag = NvValueTag.boolValue.code;
      target.data.boolVal = value ? 1 : 0;
      return;
    }
    if (value is int) {
      target.tag = NvValueTag.i64.code;
      target.data.i64Val = value;
      return;
    }
    if (value is double) {
      target.tag = NvValueTag.f64.code;
      target.data.f64Val = value;
      return;
    }
    if (value is String) {
      target.tag = NvValueTag.str.code;
      arena.writeStrSlice(target.data.strVal, value);
      return;
    }
    if (value is Uint8List) {
      target.tag = NvValueTag.bytes.code;
      arena.writeBytesSlice(target.data.bytesVal, value);
      return;
    }
    if (value is DynamicValue) {
      _writeValidated(arena, target, value.reader, depth);
      return;
    }
    if (value is List<Object?>) {
      if (depth >= binValueMaxDepth) {
        throw BinCodecException(BinErrorKind.maxDepth, 'depth $depth');
      }
      target.tag = NvValueTag.array.code;
      if (value.isEmpty) {
        target.data.arrayVal
          ..ptr = ffi.nullptr
          ..len = 0;
        return;
      }
      final itemsPtr = arena.allocStructArray<NvValue>(ffi.sizeOf<NvValue>(), value.length);
      for (var i = 0; i < value.length; i++) {
        _writeObject(arena, itemsPtr[i], value[i], depth + 1);
      }
      target.data.arrayVal
        ..ptr = itemsPtr
        ..len = value.length;
      return;
    }
    if (value is Map<Object?, Object?>) {
      if (depth >= binValueMaxDepth) {
        throw BinCodecException(BinErrorKind.maxDepth, 'depth $depth');
      }
      target.tag = NvValueTag.map.code;
      if (value.isEmpty) {
        target.data.mapVal
          ..ptr = ffi.nullptr
          ..len = 0;
        return;
      }
      final entriesPtr = arena.allocStructArray<NvMapEntry>(ffi.sizeOf<NvMapEntry>(), value.length);
      var idx = 0;
      for (final entry in value.entries) {
        final key = entry.key;
        if (key is! String) {
          throw ArgumentError('NvMapEntry key must be a String, got ${key.runtimeType}');
        }
        arena.writeStrSlice(entriesPtr[idx].key, key);
        _writeObject(arena, entriesPtr[idx].value, entry.value, depth + 1);
        idx++;
      }
      target.data.mapVal
        ..ptr = entriesPtr
        ..len = idx;
      return;
    }
    throw ArgumentError('Unsupported NvValue type: ${value.runtimeType}');
  }

  static void _writeValidated(HybridArena arena, NvValue target, BinReader r, int depth) {
    switch (r.peekTag()) {
      case BinTag.nullValue:
        r.readNull();
        target.tag = NvValueTag.nullValue.code;
        target.data.i64Val = 0;
      case BinTag.boolValue:
        target.tag = NvValueTag.boolValue.code;
        target.data.boolVal = r.readBool() ? 1 : 0;
      case BinTag.i64:
        target.tag = NvValueTag.i64.code;
        target.data.i64Val = r.readI64();
      case BinTag.f64:
        target.tag = NvValueTag.f64.code;
        target.data.f64Val = r.readF64();
      case BinTag.str:
        target.tag = NvValueTag.str.code;
        arena.writeUtf8BytesSlice(target.data.strVal, r.readStrUtf8());
      case BinTag.bytes:
        target.tag = NvValueTag.bytes.code;
        arena.writeBytesSlice(target.data.bytesVal, r.readBytes());
      case BinTag.array:
        if (depth >= binValueMaxDepth) {
          throw BinCodecException(BinErrorKind.maxDepth, 'depth $depth');
        }
        target.tag = NvValueTag.array.code;
        r.readArrayScope<void>((count) {
          if (count == 0) {
            target.data.arrayVal
              ..ptr = ffi.nullptr
              ..len = 0;
            return;
          }
          final itemsPtr = arena.allocStructArray<NvValue>(ffi.sizeOf<NvValue>(), count);
          for (var i = 0; i < count; i++) {
            _writeValidated(arena, itemsPtr[i], r, depth + 1);
          }
          target.data.arrayVal
            ..ptr = itemsPtr
            ..len = count;
        });
      case BinTag.map:
        if (depth >= binValueMaxDepth) {
          throw BinCodecException(BinErrorKind.maxDepth, 'depth $depth');
        }
        target.tag = NvValueTag.map.code;
        r.readMapScope<void>((count) {
          if (count == 0) {
            target.data.mapVal
              ..ptr = ffi.nullptr
              ..len = 0;
            return;
          }
          final entriesPtr = arena.allocStructArray<NvMapEntry>(ffi.sizeOf<NvMapEntry>(), count);
          for (var i = 0; i < count; i++) {
            arena.writeUtf8BytesSlice(entriesPtr[i].key, r.readMapKeyUtf8());
            _writeValidated(arena, entriesPtr[i].value, r, depth + 1);
          }
          target.data.mapVal
            ..ptr = entriesPtr
            ..len = count;
        });
    }
  }

  static void _encodeNativeValue(BinWriter writer, NvValue v, int depth, bool lossy) {
    final tag = NvValueTag.fromCode(v.tag);
    if (tag == null) {
      throw BinCodecException(BinErrorKind.invalidTag, 'tag ${v.tag}');
    }
    switch (tag) {
      case NvValueTag.nullValue:
        writer.writeNull();
      case NvValueTag.boolValue:
        if (v.data.boolVal > 1) {
          throw BinCodecException(BinErrorKind.invalidBool, 'byte ${v.data.boolVal}');
        }
        writer.writeBool(v.data.boolVal == 1);
      case NvValueTag.i64:
        writer.writeI64(v.data.i64Val);
      case NvValueTag.f64:
        writer.writeF64(v.data.f64Val);
      case NvValueTag.str:
        final utf8Bytes = _utf8Of(v.data.strVal, lossy, 'NvStrSlice');
        writer
          ..u8(BinTag.str.index)
          ..u32(utf8Bytes.length)
          ..raw(utf8Bytes);
      case NvValueTag.bytes:
        final b = v.data.bytesVal;
        writer.writeBytes(checkedNativeBytes(b.ptr, b.len));
      case NvValueTag.array:
        final arr = v.data.arrayVal;
        _validateNativeContainer(arr.ptr, arr.len, depth, 'NvValueArray');
        final mark = writer.beginArray(arr.len);
        for (var i = 0; i < arr.len; i++) {
          _encodeNativeValue(writer, arr.ptr[i], depth + 1, lossy);
        }
        writer.end(mark);
      case NvValueTag.map:
        final map = v.data.mapVal;
        _validateNativeContainer(map.ptr, map.len, depth, 'NvValueMap');
        final mark = writer.beginMap(map.len);
        for (var i = 0; i < map.len; i++) {
          final entry = map.ptr[i];
          final keyUtf8 = _utf8Of(entry.key, lossy, 'NvMapEntry key');
          writer
            ..u32(keyUtf8.length)
            ..raw(keyUtf8);
          _encodeNativeValue(writer, entry.value, depth + 1, lossy);
        }
        writer.end(mark);
    }
  }

  static void _validateNativeContainer(
    ffi.Pointer<ffi.NativeType> ptr,
    int len,
    int depth,
    String kind,
  ) {
    if (depth >= binValueMaxDepth) {
      throw BinCodecException(BinErrorKind.maxDepth, 'depth $depth');
    }
    if (len < 0 || len > 0xFFFFFFFF) {
      throw BinCodecException(BinErrorKind.tooLarge, 'invalid $kind length $len');
    }
    if (len > 0) {
      if (ptr == ffi.nullptr) {
        throw BinCodecException(BinErrorKind.truncated, 'null $kind pointer');
      }
      if ((ptr.address & 7) != 0) {
        throw BinCodecException(
          BinErrorKind.invalidAlignment,
          '$kind pointer 0x${ptr.address.toRadixString(16)} must be 8-byte aligned',
        );
      }
    }
  }
}

/// Strongly typed Dart hybrid view props implement [HybridPropsEncodable] to write directly into
/// a [HybridArena] for `set_props_direct` with zero `Map` boxing and zero double-wrapping.
abstract interface class HybridPropsEncodable {
  int get directPropCount;
  void encodeDirect(HybridPropsBuilder builder);
}

/// Arena-backed builder populating contiguous `NvMapEntry` slots for `set_props_direct`.
final class HybridPropsBuilder {
  HybridPropsBuilder._(this.arena, this._entries, this._capacity);

  final HybridArena arena;
  final ffi.Pointer<NvMapEntry> _entries;
  final int _capacity;
  int _count = 0;

  int get count => _count;
  ffi.Pointer<NvMapEntry> get entriesPtr => _entries;

  NvMapEntry _next(String key) {
    if (_count >= _capacity) {
      throw StateError('HybridPropsBuilder exceeded declared directPropCount ($_capacity)');
    }
    final entry = _entries[_count++];
    arena.writeStrSlice(entry.key, key);
    return entry;
  }

  void writeNull(String key) {
    final entry = _next(key);
    entry.value.tag = NvValueTag.nullValue.code;
    entry.value.data.i64Val = 0;
  }

  void writeBool(String key, bool? value) {
    if (value == null) {
      writeNull(key);
      return;
    }
    final entry = _next(key);
    entry.value.tag = NvValueTag.boolValue.code;
    entry.value.data.boolVal = value ? 1 : 0;
  }

  void writeInt64(String key, int? value) {
    if (value == null) {
      writeNull(key);
      return;
    }
    final entry = _next(key);
    entry.value.tag = NvValueTag.i64.code;
    entry.value.data.i64Val = value;
  }

  void writeDouble(String key, double? value) {
    if (value == null) {
      writeNull(key);
      return;
    }
    final entry = _next(key);
    entry.value.tag = NvValueTag.f64.code;
    entry.value.data.f64Val = value;
  }

  void writeString(String key, String? value) {
    if (value == null) {
      writeNull(key);
      return;
    }
    final entry = _next(key);
    entry.value.tag = NvValueTag.str.code;
    arena.writeStrSlice(entry.value.data.strVal, value);
  }

  void writeBytes(String key, List<int>? value) {
    if (value == null) {
      writeNull(key);
      return;
    }
    final entry = _next(key);
    entry.value.tag = NvValueTag.bytes.code;
    arena.writeBytesSlice(entry.value.data.bytesVal, value);
  }

  /// Materializes a [DynamicValue] losslessly into `entry.value` with its true `NvValue` tags
  /// (never double-wrapped in `NV_VAL_BYTES`).
  ///
  /// Passing `null` encodes `NV_VAL_NULL` (indistinguishable on the wire from
  /// `DynamicValue.nullValue`; hybrid schema validation rejects `Option<NvValue>` for this reason).
  void writeDynamicValue(String key, DynamicValue? value) {
    if (value == null) {
      writeNull(key);
      return;
    }
    final entry = _next(key);
    NvValueTree.writeDynamic(arena, entry.value, value);
  }
}

/// Scoped runner allocating `NvMapEntry[]` and nested `NvValue` trees in a single [HybridArena].
abstract final class HybridPropsWriter {
  static T withEncodedProps<T>(
    HybridPropsEncodable props,
    T Function(ffi.Pointer<NvMapEntry> entries, int count) body,
  ) {
    final capacity = props.directPropCount;
    if (capacity <= 0) {
      return body(ffi.nullptr, 0);
    }
    return HybridArena.using<T>((arena) {
      final entriesPtr = arena.allocStructArray<NvMapEntry>(ffi.sizeOf<NvMapEntry>(), capacity);
      final builder = HybridPropsBuilder._(arena, entriesPtr, capacity);
      props.encodeDirect(builder);
      return body(builder.entriesPtr, builder.count);
    });
  }
}
