/// Positional little-endian binary codec ([WireWriter] / [WireReader]) bit-identical to Rust
/// `nativeview-codec` (`ByteWriter` / `ByteReader`). Pure Dart (VM + web, zero `dart:ffi` / `dart:io`).
library;

import 'dart:typed_data';

import 'bin_codec.dart' show BinCodecException;
import 'utf8.dart' show decodeUtf8PreserveBom, encodeUtf8Strict;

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
  WireWriter([int initialCapacity = 64])
      : _buf = Uint8List(initialCapacity < 16 ? 16 : initialCapacity);

  Uint8List _buf;
  int _len = 0;

  void clear() => _len = 0;
  int get length => _len;
  Uint8List toBytes() => Uint8List.fromList(_buf.sublist(0, _len));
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

  void putBytes(Uint8List bytes) {
    if (bytes.length > maxWireBytes) {
      throw WireCodecException('bytes length ${bytes.length} exceeds cap', WireCodecErrorKind.lenOverflow);
    }
    putU32(bytes.length);
    putRaw(bytes);
  }

  void putStr(String s) {
    final Uint8List encoded;
    try {
      encoded = encodeUtf8Strict(s);
    } on BinCodecException catch (e) {
      throw WireCodecException('invalid UTF-8: ${e.message}', WireCodecErrorKind.invalidUtf8);
    }
    if (encoded.length > maxWireBytes) {
      throw WireCodecException('string length ${encoded.length} exceeds cap', WireCodecErrorKind.lenOverflow);
    }
    putU32(encoded.length);
    putRaw(encoded);
  }
}

final class WireReader {
  WireReader(this._data);

  final Uint8List _data;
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

  int readI64() {
    final lo = readU32();
    final hi = readU32();
    return (BigInt.from(lo) | (BigInt.from(hi) << 32)).toSigned(64).toInt();
  }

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
    return Uint8List.fromList(readExact(len));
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
