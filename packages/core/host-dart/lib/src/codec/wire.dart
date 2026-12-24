/// Positional little-endian binary codec ([WireWriter] / [WireReader]) bit-identical to Rust
/// `nativeview-codec` (`ByteWriter` / `ByteReader`). Pure Dart (VM + web, zero `dart:ffi` / `dart:io`).
library;

import 'dart:typed_data';

import 'bin.dart' show BinCodecException;
import 'utf8.dart'
    show
        decodeUtf8PreserveBom,
        encodeUtf8Into,
        encodeUtf8Strict,
        utf8EncodedLength;

/// Shared immutable empty wire buffer (zero allocations for empty requests/replies).
final Uint8List emptyWireBytes = Uint8List(0);
final Uint8List _optNoneBytes = Uint8List.fromList(<int>[0]);

/// Maximum byte payload length accepted on the wire (`16 MiB`).
const int maxWireBytes = 16 * 1024 * 1024;

/// Maximum `Vec<T>` element count accepted on the wire (prevents OOM DoS from corrupt lengths).
const int maxWireVecItems = 65536;

/// Maximum recursive nesting depth for `Option<T>` / `Vec<T>` wire decoding (`64`).
const int maxWireDepth = 64;

enum WireCodecErrorKind {
  truncated,
  trailingBytes,
  badBool,
  invalidUtf8,
  invalidEnum,
  lenOverflow,
  depthExceeded,
  invalidHandle,
}

final class WireCodecException implements Exception {
  const WireCodecException(this.message, [this.kind = WireCodecErrorKind.truncated]);
  final String message;
  final WireCodecErrorKind kind;

  @override
  String toString() => 'WireCodecException(${kind.name}): $message';
}

final ByteData _f32Scratch = ByteData(4);
final ByteData _f64Scratch = ByteData(8);

int canonicalF32Bits(double v) {
  if (v.isNaN) return 0x7FC00000;
  if (v == 0.0) return 0;
  _f32Scratch.setFloat32(0, v, Endian.little);
  return _f32Scratch.getUint32(0, Endian.little);
}

int canonicalF64Lo(double v) {
  if (v.isNaN) return 0;
  if (v == 0.0) return 0;
  _f64Scratch.setFloat64(0, v, Endian.little);
  return _f64Scratch.getUint32(0, Endian.little);
}

int canonicalF64Hi(double v) {
  if (v.isNaN) return 0x7FF80000;
  if (v == 0.0) return 0;
  _f64Scratch.setFloat64(0, v, Endian.little);
  return _f64Scratch.getUint32(4, Endian.little);
}

final class WireWriter {
  /// Strings up to this many UTF-16 units get worst-case room instead of a measuring pass.
  static const int _singlePassUnits = 64 * 1024 ~/ 3;

  WireWriter([int initialCapacity = 64])
      : _buf = Uint8List(initialCapacity < 16 ? 16 : initialCapacity);

  Uint8List _buf;
  int _len = 0;

  void clear() => _len = 0;
  int get length => _len;
  Uint8List toBytes() => _buf.sublist(0, _len);
  Uint8List asView() => Uint8List.sublistView(_buf, 0, _len);

  void patchU32(int offset, int v) {
    if (offset < 0 || offset > _len - 4) {
      throw WireCodecException('patchU32 offset $offset out of bounds', WireCodecErrorKind.lenOverflow);
    }
    _buf[offset] = v & 0xFF;
    _buf[offset + 1] = (v >>> 8) & 0xFF;
    _buf[offset + 2] = (v >>> 16) & 0xFF;
    _buf[offset + 3] = (v >>> 24) & 0xFF;
  }

  void _ensure(int extra) {
    final needed = _len + extra;
    if (needed <= _buf.length) return;
    var next = _buf.length;
    while (next < needed) {
      next *= 2;
    }
    final grown = Uint8List(next);
    grown.setRange(0, _len, _buf);
    _buf = grown;
  }

  void putRaw(List<int> data) {
    if (data.isEmpty) return;
    _ensure(data.length);
    _buf.setRange(_len, _len + data.length, data);
    _len += data.length;
  }

  void putU8(int v) {
    _ensure(1);
    _buf[_len++] = v & 0xFF;
  }

  void putBool(bool v) => putU8(v ? 1 : 0);

  void putU16(int v) {
    _ensure(2);
    _buf[_len++] = v & 0xFF;
    _buf[_len++] = (v >>> 8) & 0xFF;
  }

  void putU32(int v) {
    _ensure(4);
    _buf[_len++] = v & 0xFF;
    _buf[_len++] = (v >>> 8) & 0xFF;
    _buf[_len++] = (v >>> 16) & 0xFF;
    _buf[_len++] = (v >>> 24) & 0xFF;
  }

  void putI32(int v) => putU32(v);

  void putU64(int v) {
    putU32(v & 0xFFFFFFFF);
    // Use BigInt shift so Dart-web (32-bit JS bitwise) stays exact for 53-bit ints too.
    final hi = (BigInt.from(v) >> 32).toUnsigned(32).toInt();
    putU32(hi);
  }

  /// Encodes a non-negative `usize` as LE `u64`, rejecting negative values.
  void putUsize(int v) {
    if (v < 0) {
      throw WireCodecException('negative usize: $v', WireCodecErrorKind.lenOverflow);
    }
    putU64(v);
  }

  void putI64(int v) {
    final bits = BigInt.from(v).toUnsigned(64);
    putU32((bits & BigInt.from(0xFFFFFFFF)).toInt());
    putU32((bits >> 32).toInt());
  }

  void putF32(double v) => putU32(canonicalF32Bits(v));

  void putF64(double v) {
    putU32(canonicalF64Lo(v));
    putU32(canonicalF64Hi(v));
  }

  /// Writes a length-prefixed byte payload from raw bytes ([Uint8List] / [List<int>]) or a strict
  /// UTF-8 [String], which is encoded once into this writer's buffer.
  void putBytes(Object data) {
    if (data is String) {
      putStr(data);
      return;
    }
    final bytes = nvRawBytes(data);
    if (bytes.length > maxWireBytes) {
      throw WireCodecException('bytes length ${bytes.length} exceeds cap', WireCodecErrorKind.lenOverflow);
    }
    putU32(bytes.length);
    putRaw(bytes);
  }

  void putStr(String s) {
    final units = s.length;
    if (units <= _singlePassUnits || (units <= maxWireBytes ~/ 3 && 4 + units * 3 <= _buf.length - _len)) {
      // Room for the worst case: encode in one pass, then fill in the length.
      _ensure(4 + units * 3);
      final start = _len + 4;
      final int end;
      try {
        end = encodeUtf8Into(s, _buf, start);
      } on BinCodecException catch (e) {
        throw WireCodecException('invalid UTF-8: ${e.message}', WireCodecErrorKind.invalidUtf8);
      }
      final byteLen = end - start;
      _buf[_len] = byteLen & 0xFF;
      _buf[_len + 1] = (byteLen >>> 8) & 0xFF;
      _buf[_len + 2] = (byteLen >>> 16) & 0xFF;
      _buf[_len + 3] = (byteLen >>> 24) & 0xFF;
      _len = end;
      return;
    }
    final int byteLen;
    try {
      byteLen = utf8EncodedLength(s);
    } on BinCodecException catch (e) {
      throw WireCodecException('invalid UTF-8: ${e.message}', WireCodecErrorKind.invalidUtf8);
    }
    if (byteLen > maxWireBytes) {
      throw WireCodecException('string length $byteLen exceeds cap', WireCodecErrorKind.lenOverflow);
    }
    _ensure(4 + byteLen);
    _buf[_len++] = byteLen & 0xFF;
    _buf[_len++] = (byteLen >>> 8) & 0xFF;
    _buf[_len++] = (byteLen >>> 16) & 0xFF;
    _buf[_len++] = (byteLen >>> 24) & 0xFF;
    _len = encodeUtf8Into(s, _buf, _len);
  }
}

final class WireReader {
  WireReader(this._data, {bool borrowed = false}) : _borrowed = borrowed;

  final Uint8List _data;
  final bool _borrowed;
  int _pos = 0;
  int _depth = 0;

  int get remaining => _data.length - _pos;

  void enterDepth() {
    if (_depth >= maxWireDepth) {
      throw const WireCodecException('wire nesting depth exceeded', WireCodecErrorKind.depthExceeded);
    }
    _depth++;
  }

  void leaveDepth() {
    if (_depth > 0) _depth--;
  }

  void requireEnd() {
    if (_pos != _data.length) {
      throw WireCodecException('trailing bytes: $remaining', WireCodecErrorKind.trailingBytes);
    }
  }

  void _ensure(int n) {
    if (n < 0 || n > _data.length - _pos) {
      throw WireCodecException('truncated wire payload (needed $n, remaining $remaining)');
    }
  }

  Uint8List readExact(int n) {
    _ensure(n);
    final out = Uint8List.sublistView(_data, _pos, _pos + n);
    _pos += n;
    return out;
  }

  int readU8() {
    _ensure(1);
    return _data[_pos++];
  }

  bool readBool() {
    final b = readU8();
    if (b == 0) return false;
    if (b == 1) return true;
    throw WireCodecException('invalid bool byte: $b');
  }

  int readU16() {
    _ensure(2);
    final v = _data[_pos] | (_data[_pos + 1] << 8);
    _pos += 2;
    return v;
  }

  int readU32() {
    _ensure(4);
    final b0 = _data[_pos];
    final b1 = _data[_pos + 1];
    final b2 = _data[_pos + 2];
    final b3 = _data[_pos + 3];
    _pos += 4;
    return b0 + (b1 << 8) + (b2 << 16) + b3 * 0x1000000;
  }

  int readI32() {
    final u = readU32();
    return u >= 0x80000000 ? u - 0x100000000 : u;
  }

  int readU64() {
    final lo = readU32();
    final hi = readU32();
    return (BigInt.from(lo) | (BigInt.from(hi) << 32)).toSigned(64).toInt();
  }

  int readI64() => readU64();

  double readF32() {
    final bits = readU32();
    _f32Scratch.setUint32(0, bits, Endian.little);
    final v = _f32Scratch.getFloat32(0, Endian.little);
    _f32Scratch.setUint32(0, canonicalF32Bits(v), Endian.little);
    return _f32Scratch.getFloat32(0, Endian.little);
  }

  double readF64() {
    final lo = readU32();
    final hi = readU32();
    _f64Scratch.setUint32(0, lo, Endian.little);
    _f64Scratch.setUint32(4, hi, Endian.little);
    final v = _f64Scratch.getFloat64(0, Endian.little);
    _f64Scratch.setUint32(0, canonicalF64Lo(v), Endian.little);
    _f64Scratch.setUint32(4, canonicalF64Hi(v), Endian.little);
    return _f64Scratch.getFloat64(0, Endian.little);
  }

  Uint8List readBytes() {
    final len = readU32();
    if (len > maxWireBytes) {
      throw WireCodecException('bytes length $len exceeds cap', WireCodecErrorKind.lenOverflow);
    }
    final slice = readExact(len);
    if (!_borrowed) return slice;
    return len == 0 ? emptyWireBytes : Uint8List.fromList(slice);
  }

  String readStr() {
    final len = readU32();
    if (len > maxWireBytes) {
      throw WireCodecException('string length $len exceeds cap', WireCodecErrorKind.lenOverflow);
    }
    final slice = readExact(len);
    try {
      return decodeUtf8PreserveBom(slice);
    } on FormatException catch (e) {
      throw WireCodecException('invalid UTF-8: ${e.message}', WireCodecErrorKind.invalidUtf8);
    }
  }
}

/// Decodes a raw UTF-8 payload (strict UTF-8, preserving BOM).
String nvDecodeRawStr(Uint8List bytes) {
  try {
    return decodeUtf8PreserveBom(bytes);
  } on FormatException catch (e) {
    throw WireCodecException('invalid UTF-8: ${e.message}', WireCodecErrorKind.invalidUtf8);
  }
}

/// Decodes an `OptRawStr` payload (`[0]` for `null`, `[1, utf8...]` for `String`), rejecting
/// empty payloads, trailing bytes after `0`, unknown tags, and invalid UTF-8.
String? nvDecodeOptRawStr(Uint8List bytes) {
  if (bytes.isEmpty) {
    throw const WireCodecException('empty OptRawStr payload', WireCodecErrorKind.truncated);
  }
  final tag = bytes[0];
  if (tag == 0) {
    if (bytes.length != 1) {
      throw const WireCodecException('trailing bytes after OptRawStr None', WireCodecErrorKind.trailingBytes);
    }
    return null;
  }
  if (tag != 1) {
    throw WireCodecException('invalid OptRawStr tag: $tag', WireCodecErrorKind.badBool);
  }
  return nvDecodeRawStr(Uint8List.sublistView(bytes, 1));
}

/// Decodes an `OptRawBytes` payload (`[0]` for `null`, `[1, bytes...]` for `Uint8List`).
///
/// Returns a zero-copy [Uint8List.sublistView] by default (when [bytes] is already owned or
/// external typed data). Pass `copy: true` only when [bytes] borrows ephemeral scratch memory.
Uint8List? nvDecodeOptRawBytes(Uint8List bytes, {bool copy = false}) {
  if (bytes.isEmpty) {
    throw const WireCodecException('empty OptRawBytes payload', WireCodecErrorKind.truncated);
  }
  final tag = bytes[0];
  if (tag == 0) {
    if (bytes.length != 1) {
      throw const WireCodecException('trailing bytes after OptRawBytes None', WireCodecErrorKind.trailingBytes);
    }
    return null;
  }
  if (tag != 1) {
    throw WireCodecException('invalid OptRawBytes tag: $tag', WireCodecErrorKind.badBool);
  }
  if (bytes.length == 1) return emptyWireBytes;
  final view = Uint8List.sublistView(bytes, 1);
  return copy ? Uint8List.fromList(view) : view;
}

/// Encodes an `OptRawStr` payload (`[0]` or `[1, strict-utf8...]`) in a single allocation.
Uint8List nvEncodeOptRawStr(String? value) {
  if (value == null) return _optNoneBytes;
  final byteLen = utf8EncodedLength(value);
  final out = Uint8List(1 + byteLen);
  out[0] = 1;
  encodeUtf8Into(value, out, 1);
  return out;
}

/// The non-string half of a bytes argument: [data] itself, or an [ArgumentError] when it is not a
/// byte list. [Uint8List] is tested first because its type check is the cheapest.
List<int> nvRawBytes(Object data) {
  if (data is Uint8List) return data;
  if (data is List<int>) return data;
  throw ArgumentError.value(data, 'data', 'expected String, Uint8List, or List<int>');
}

/// A bytes argument as [Uint8List]: identity for [Uint8List], one encode for a [String], one copy
/// for any other [List<int>].
Uint8List nvWireBytes(Object data) {
  if (data is Uint8List) return data;
  if (data is String) return encodeUtf8Strict(data);
  return Uint8List.fromList(nvRawBytes(data));
}

/// Encodes an `OptRawBytes` payload (`[0]` or `[1, bytes...]`) from a nullable bytes argument.
Uint8List nvEncodeOptRawBytes(Object? value) {
  if (value == null) return _optNoneBytes;
  if (value is String) return nvEncodeOptRawStr(value);
  final bytes = nvRawBytes(value);
  final out = Uint8List(1 + bytes.length);
  out[0] = 1;
  out.setRange(1, out.length, bytes);
  return out;
}
