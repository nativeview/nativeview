/// Zero-copy decoder and canonical encoder for `nv.res.shader_uniforms` flat resources
/// (matching `packages/modules/shader/src/uniforms/{mod.rs, flat.rs}`).
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_shader_tables.generated.dart';

/// Maximum number of typed uniform entries permitted in one `nv.res.shader_uniforms` buffer.
const int nvMaxShaderUniforms = 32;

/// Maximum UTF-8 byte length of one shader uniform identifier.
const int nvMaxUniformNameBytes = 64;

/// Discriminant tags stored in `nv.res.shader_uniforms` wire entries.
abstract final class NvShaderUniformTag {
  static const int float = 1;
  static const int vec2 = 2;
  static const int vec3 = 3;
  static const int vec4 = 4;
  static const int color = 5;
  static const int int32 = 6;
}

/// Canonicalizes a float for uniform storage: non-finite values and `-0.0` become `+0.0`,
/// rounded to IEEE-754 binary32 precision.
double sanitizeShaderF32(double value) {
  if (!value.isFinite || value == 0.0) {
    return 0.0;
  }
  final bits = f32ToBits(value);
  if ((bits & 0x7F800000) == 0x7F800000 || bits == 0x80000000) {
    return 0.0;
  }
  return f32FromBits(bits);
}

/// Returns `true` when [bits] is a valid canonical wire `f32` (finite and not `-0.0`).
bool _isValidWireF32Bits(int bits) {
  final u = bits & 0xFFFFFFFF;
  return (u & 0x7F800000) != 0x7F800000 && u != 0x80000000;
}

/// Returns `true` when [name] is a non-empty ASCII shader identifier `[A-Za-z_][A-Za-z0-9_]*`
/// within [nvMaxUniformNameBytes].
bool isValidShaderUniformName(String name) {
  final len = name.length;
  if (len == 0 || len > nvMaxUniformNameBytes) {
    return false;
  }
  final first = name.codeUnitAt(0);
  if (!_isAsciiAlpha(first) && first != 0x5F) {
    return false;
  }
  for (var i = 1; i < len; i++) {
    final c = name.codeUnitAt(i);
    if (!_isAsciiAlpha(c) && !_isAsciiDigit(c) && c != 0x5F) {
      return false;
    }
  }
  return true;
}

bool _isValidUniformNameBytes(Uint8List bytes, int start, int len) {
  if (len == 0 || len > nvMaxUniformNameBytes) {
    return false;
  }
  final first = bytes[start];
  if (!_isAsciiAlpha(first) && first != 0x5F) {
    return false;
  }
  for (var i = 1; i < len; i++) {
    final c = bytes[start + i];
    if (!_isAsciiAlpha(c) && !_isAsciiDigit(c) && c != 0x5F) {
      return false;
    }
  }
  return true;
}

bool _isAsciiAlpha(int c) => (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A);
bool _isAsciiDigit(int c) => c >= 0x30 && c <= 0x39;

int _readU32(Uint8List b, int offset) =>
    b[offset] + (b[offset + 1] << 8) + (b[offset + 2] << 16) + b[offset + 3] * 0x1000000;

void _writeU32(Uint8List b, int offset, int v) {
  b[offset] = v & 0xFF;
  b[offset + 1] = (v >>> 8) & 0xFF;
  b[offset + 2] = (v >>> 16) & 0xFF;
  b[offset + 3] = (v >>> 24) & 0xFF;
}

int _u32ToI32(int raw) {
  final u = raw & 0xFFFFFFFF;
  return u >= 0x80000000 ? u - 0x100000000 : u;
}

/// Packs 8-bit sRGB channels `(r, g, b, a)` into wire `ColorRgba` little-endian `u32`.
int packShaderRgba(int r, int g, int b, [int a = 255]) =>
    (r & 0xFF) + ((g & 0xFF) << 8) + ((b & 0xFF) << 16) + (a & 0xFF) * 0x1000000;

/// Typed value carried by one shader uniform entry.
sealed class NvShaderUniformValue {
  const NvShaderUniformValue();

  /// Wire tag matching [NvShaderUniformTag].
  int get tag;

  /// Returns a finite-sanitized copy (`NaN`, `±Inf`, `-0.0` -> `+0.0`).
  NvShaderUniformValue sanitized();

  /// Extracts normalized RGBA `[r, g, b, a]` floats if this value is a color or vec4.
  (double, double, double, double)? get asRgbaF32 => null;
}

final class NvShaderFloat extends NvShaderUniformValue {
  const NvShaderFloat(this.value);
  final double value;

  @override
  int get tag => NvShaderUniformTag.float;

  @override
  NvShaderFloat sanitized() => NvShaderFloat(sanitizeShaderF32(value));

  @override
  bool operator ==(Object other) => other is NvShaderFloat && other.value == value;

  @override
  int get hashCode => Object.hash(tag, value);
}

final class NvShaderVec2 extends NvShaderUniformValue {
  const NvShaderVec2(this.x, this.y);
  final double x;
  final double y;

  @override
  int get tag => NvShaderUniformTag.vec2;

  @override
  NvShaderVec2 sanitized() => NvShaderVec2(sanitizeShaderF32(x), sanitizeShaderF32(y));

  @override
  bool operator ==(Object other) => other is NvShaderVec2 && other.x == x && other.y == y;

  @override
  int get hashCode => Object.hash(tag, x, y);
}

final class NvShaderVec3 extends NvShaderUniformValue {
  const NvShaderVec3(this.x, this.y, this.z);
  final double x;
  final double y;
  final double z;

  @override
  int get tag => NvShaderUniformTag.vec3;

  @override
  NvShaderVec3 sanitized() =>
      NvShaderVec3(sanitizeShaderF32(x), sanitizeShaderF32(y), sanitizeShaderF32(z));

  @override
  bool operator ==(Object other) =>
      other is NvShaderVec3 && other.x == x && other.y == y && other.z == z;

  @override
  int get hashCode => Object.hash(tag, x, y, z);
}

final class NvShaderVec4 extends NvShaderUniformValue {
  const NvShaderVec4(this.x, this.y, this.z, this.w);
  final double x;
  final double y;
  final double z;
  final double w;

  @override
  int get tag => NvShaderUniformTag.vec4;

  @override
  NvShaderVec4 sanitized() => NvShaderVec4(
        sanitizeShaderF32(x),
        sanitizeShaderF32(y),
        sanitizeShaderF32(z),
        sanitizeShaderF32(w),
      );

  @override
  (double, double, double, double) get asRgbaF32 => (x, y, z, w);

  @override
  bool operator ==(Object other) =>
      other is NvShaderVec4 && other.x == x && other.y == y && other.z == z && other.w == w;

  @override
  int get hashCode => Object.hash(tag, x, y, z, w);
}

final class NvShaderColor extends NvShaderUniformValue {
  const NvShaderColor(this.rgba);
  factory NvShaderColor.rgba(int r, int g, int b, [int a = 255]) =>
      NvShaderColor(packShaderRgba(r, g, b, a));

  /// Packed little-endian `RGBA8888` (`r | g<<8 | b<<16 | a<<24`).
  final int rgba;

  int get r => rgba & 0xFF;
  int get g => (rgba >>> 8) & 0xFF;
  int get b => (rgba >>> 16) & 0xFF;
  int get a => (rgba >>> 24) & 0xFF;

  @override
  int get tag => NvShaderUniformTag.color;

  @override
  NvShaderColor sanitized() => this;

  @override
  (double, double, double, double) get asRgbaF32 =>
      (r * (1.0 / 255.0), g * (1.0 / 255.0), b * (1.0 / 255.0), a * (1.0 / 255.0));

  @override
  bool operator ==(Object other) => other is NvShaderColor && other.rgba == rgba;

  @override
  int get hashCode => Object.hash(tag, rgba);
}

final class NvShaderInt extends NvShaderUniformValue {
  const NvShaderInt(this.value);
  final int value;

  @override
  int get tag => NvShaderUniformTag.int32;

  @override
  NvShaderInt sanitized() => NvShaderInt(_u32ToI32(value & 0xFFFFFFFF));

  @override
  bool operator ==(Object other) => other is NvShaderInt && other.value == value;

  @override
  int get hashCode => Object.hash(tag, value);
}

/// Decoded uniform entry returned when iterating or encoding [NvShaderUniformsView].
final class NvShaderUniformEntry {
  NvShaderUniformEntry(this.name, this.value, [Key64? nameHash])
      : nameHash = nameHash ?? constId(name);

  final Key64 nameHash;
  final String name;
  final NvShaderUniformValue value;

  @override
  bool operator ==(Object other) =>
      other is NvShaderUniformEntry &&
      other.nameHash == nameHash &&
      other.name == name &&
      other.value == value;

  @override
  int get hashCode => Object.hash(nameHash, name, value);
}

/// Zero-copy validated view over a flat `nv.res.shader_uniforms` byte buffer.
final class NvShaderUniformsView {
  NvShaderUniformsView._(this._bytes);

  final Uint8List _bytes;

  /// Validates [bytes] against the exact Rust `ShaderUniforms::validate` contract and returns a
  /// zero-copy view, or `null` if malformed.
  static NvShaderUniformsView? tryDecode(Uint8List bytes) {
    if (!validate(bytes)) {
      return null;
    }
    return NvShaderUniformsView._(bytes);
  }

  /// Validates [bytes] without allocating decoded entry objects.
  static bool validate(Uint8List bytes) {
    final byteLen = bytes.length;
    if (byteLen < 12 || (byteLen & 3) != 0) {
      return false;
    }
    final wordCount = byteLen >>> 2;
    final count = _readU32(bytes, 8);
    if (count > nvMaxShaderUniforms) {
      return false;
    }
    var pos = 3; // word index
    Key64? prevHash;
    var prevNameOff = 0;
    var prevNameLen = 0;

    for (var i = 0; i < count; i++) {
      if (pos + 3 > wordCount) {
        return false;
      }
      final base = pos << 2;
      final hash = Key64(_readU32(bytes, base), _readU32(bytes, base + 4));
      final tag = _readU32(bytes, base + 8);
      pos += 3;

      final int valWords;
      final bool isFloatTag;
      switch (tag) {
        case NvShaderUniformTag.float:
          valWords = 1;
          isFloatTag = true;
        case NvShaderUniformTag.vec2:
          valWords = 2;
          isFloatTag = true;
        case NvShaderUniformTag.vec3:
          valWords = 3;
          isFloatTag = true;
        case NvShaderUniformTag.vec4:
          valWords = 4;
          isFloatTag = true;
        case NvShaderUniformTag.color:
        case NvShaderUniformTag.int32:
          valWords = 1;
          isFloatTag = false;
        default:
          return false;
      }
      if (pos + valWords > wordCount) {
        return false;
      }
      if (isFloatTag) {
        for (var k = 0; k < valWords; k++) {
          if (!_isValidWireF32Bits(_readU32(bytes, (pos + k) << 2))) {
            return false;
          }
        }
      }
      pos += valWords;

      // Length-prefixed string block: `[byte_len: u32, padded_utf8_words...]`
      if (pos >= wordCount) {
        return false;
      }
      final nameLen = _readU32(bytes, pos << 2);
      if (nameLen == 0 || nameLen > nvMaxUniformNameBytes) {
        return false;
      }
      final paddedWords = (nameLen + 3) >>> 2;
      pos += 1;
      if (pos + paddedWords > wordCount) {
        return false;
      }
      final nameOff = pos << 2;
      final padStart = nameOff + nameLen;
      final padEnd = (pos + paddedWords) << 2;
      for (var p = padStart; p < padEnd; p++) {
        if (bytes[p] != 0) {
          return false;
        }
      }
      if (!_isValidUniformNameBytes(bytes, nameOff, nameLen)) {
        return false;
      }
      final computedHash = (Xxh64Hasher()..update(bytes, nameOff, nameOff + nameLen)).digest();
      if (computedHash != hash) {
        return false;
      }
      if (prevHash != null) {
        final cmp = prevHash.compareTo(hash);
        if (cmp > 0) {
          return false;
        }
        if (cmp == 0 && _compareAsciiSlices(bytes, prevNameOff, prevNameLen, nameOff, nameLen) >= 0) {
          return false;
        }
      }
      prevHash = hash;
      prevNameOff = nameOff;
      prevNameLen = nameLen;
      pos += paddedWords;
    }

    if (pos != wordCount) {
      return false;
    }
    final storedHash = Key64(_readU32(bytes, 0), _readU32(bytes, 4));
    final expectedHash =
        (Xxh64Hasher(ShaderTable.uniformsResourceKind)..update(bytes, 8, byteLen)).digest();
    return storedHash == expectedHash;
  }

  static int _compareAsciiSlices(Uint8List b, int aOff, int aLen, int bOff, int bLen) {
    final minLen = aLen < bLen ? aLen : bLen;
    for (var i = 0; i < minLen; i++) {
      final diff = b[aOff + i] - b[bOff + i];
      if (diff != 0) return diff;
    }
    return aLen - bLen;
  }

  /// Underlying validated flat bytes.
  Uint8List get bytes => _bytes;

  /// Deterministic 64-bit `xxh64` content hash from words 0..1.
  Key64 get contentHash => Key64(_readU32(_bytes, 0), _readU32(_bytes, 4));

  /// Number of uniform entries (`0..=32`).
  int get length => _readU32(_bytes, 8);

  /// `true` when the uniform buffer contains zero entries.
  bool get isEmpty => length == 0;

  /// Looks up a uniform by exact [name].
  NvShaderUniformValue? get(String name) => getByHashAndName(constId(name), name);

  /// Hash-collision-safe lookup by precomputed [targetHash] and exact [name].
  NvShaderUniformValue? getByHashAndName(Key64 targetHash, String name) {
    final count = length;
    var pos = 3;
    for (var i = 0; i < count; i++) {
      final base = pos << 2;
      final hash = Key64(_readU32(_bytes, base), _readU32(_bytes, base + 4));
      final tag = _readU32(_bytes, base + 8);
      final valPos = pos + 3;
      final valWords = _valWordCount(tag);
      final nameLenPos = valPos + valWords;
      final nameLen = _readU32(_bytes, nameLenPos << 2);
      final nameOff = (nameLenPos + 1) << 2;
      pos = nameLenPos + 1 + ((nameLen + 3) >>> 2);

      final cmp = hash.compareTo(targetHash);
      if (cmp < 0) continue;
      if (cmp > 0) return null;
      if (_matchesAsciiName(_bytes, nameOff, nameLen, name)) {
        return _readValue(tag, valPos << 2);
      }
    }
    return null;
  }

  /// Looks up a uniform by precomputed [targetHash].
  NvShaderUniformValue? getByHash(Key64 targetHash) {
    final count = length;
    var pos = 3;
    for (var i = 0; i < count; i++) {
      final base = pos << 2;
      final hash = Key64(_readU32(_bytes, base), _readU32(_bytes, base + 4));
      final tag = _readU32(_bytes, base + 8);
      final valPos = pos + 3;
      final valWords = _valWordCount(tag);
      final nameLenPos = valPos + valWords;
      final nameLen = _readU32(_bytes, nameLenPos << 2);
      pos = nameLenPos + 1 + ((nameLen + 3) >>> 2);

      final cmp = hash.compareTo(targetHash);
      if (cmp < 0) continue;
      if (cmp > 0) return null;
      return _readValue(tag, valPos << 2);
    }
    return null;
  }

  /// Returns a scalar float uniform by [hash], or [defaultValue] if absent or mismatched.
  double floatByHashOr(Key64 hash, double defaultValue) {
    final v = getByHash(hash);
    return v is NvShaderFloat ? v.value : defaultValue;
  }

  /// Returns a `Vec2` uniform by [hash], or [defaultValue] if absent or mismatched.
  (double, double) vec2ByHashOr(Key64 hash, (double, double) defaultValue) {
    final v = getByHash(hash);
    return v is NvShaderVec2 ? (v.x, v.y) : defaultValue;
  }

  /// Returns a color/vec4 uniform as normalized RGBA floats by [hash], or [defaultValue].
  (double, double, double, double) rgbaByHashOr(
    Key64 hash,
    (double, double, double, double) defaultValue,
  ) {
    final v = getByHash(hash);
    return v?.asRgbaF32 ?? defaultValue;
  }

  /// Iterates over all entries in canonical sorted order.
  Iterable<NvShaderUniformEntry> get entries sync* {
    final count = length;
    var pos = 3;
    for (var i = 0; i < count; i++) {
      final base = pos << 2;
      final hash = Key64(_readU32(_bytes, base), _readU32(_bytes, base + 4));
      final tag = _readU32(_bytes, base + 8);
      final valPos = pos + 3;
      final valWords = _valWordCount(tag);
      final nameLenPos = valPos + valWords;
      final nameLen = _readU32(_bytes, nameLenPos << 2);
      final nameOff = (nameLenPos + 1) << 2;
      final name = String.fromCharCodes(_bytes, nameOff, nameOff + nameLen);
      final value = _readValue(tag, valPos << 2);
      pos = nameLenPos + 1 + ((nameLen + 3) >>> 2);
      yield NvShaderUniformEntry(name, value, hash);
    }
  }

  static int _valWordCount(int tag) => switch (tag) {
        NvShaderUniformTag.vec2 => 2,
        NvShaderUniformTag.vec3 => 3,
        NvShaderUniformTag.vec4 => 4,
        _ => 1,
      };

  static bool _matchesAsciiName(Uint8List b, int off, int len, String name) {
    if (name.length != len) return false;
    for (var i = 0; i < len; i++) {
      if (b[off + i] != name.codeUnitAt(i)) return false;
    }
    return true;
  }

  NvShaderUniformValue _readValue(int tag, int byteOff) => switch (tag) {
        NvShaderUniformTag.float => NvShaderFloat(f32FromBits(_readU32(_bytes, byteOff))),
        NvShaderUniformTag.vec2 => NvShaderVec2(
            f32FromBits(_readU32(_bytes, byteOff)),
            f32FromBits(_readU32(_bytes, byteOff + 4)),
          ),
        NvShaderUniformTag.vec3 => NvShaderVec3(
            f32FromBits(_readU32(_bytes, byteOff)),
            f32FromBits(_readU32(_bytes, byteOff + 4)),
            f32FromBits(_readU32(_bytes, byteOff + 8)),
          ),
        NvShaderUniformTag.vec4 => NvShaderVec4(
            f32FromBits(_readU32(_bytes, byteOff)),
            f32FromBits(_readU32(_bytes, byteOff + 4)),
            f32FromBits(_readU32(_bytes, byteOff + 8)),
            f32FromBits(_readU32(_bytes, byteOff + 12)),
          ),
        NvShaderUniformTag.color => NvShaderColor(_readU32(_bytes, byteOff)),
        NvShaderUniformTag.int32 => NvShaderInt(_u32ToI32(_readU32(_bytes, byteOff))),
        _ => const NvShaderFloat(0.0),
      };
}

/// Encodes [uniforms] into canonical `nv.res.shader_uniforms` wire bytes (sorted by
/// `(xxh64(name, 0), name)`, finite-sanitized, with `XXH64` content hash).
///
/// Returns `null` if any name is invalid or the unique uniform count exceeds [nvMaxShaderUniforms].
Uint8List? encodeShaderUniforms(Map<String, NvShaderUniformValue> uniforms) {
  if (uniforms.length > nvMaxShaderUniforms) {
    return null;
  }
  final list = <NvShaderUniformEntry>[];
  for (final entry in uniforms.entries) {
    if (!isValidShaderUniformName(entry.key)) {
      return null;
    }
    list.add(NvShaderUniformEntry(entry.key, entry.value.sanitized()));
  }
  list.sort((a, b) {
    final cmp = a.nameHash.compareTo(b.nameHash);
    return cmp != 0 ? cmp : a.name.compareTo(b.name);
  });

  var totalWords = 3;
  for (final e in list) {
    totalWords += 3 + NvShaderUniformsView._valWordCount(e.value.tag) + 1 + ((e.name.length + 3) >>> 2);
  }
  final out = Uint8List(totalWords << 2);
  _writeU32(out, 8, list.length);
  var pos = 3;
  for (final e in list) {
    final base = pos << 2;
    _writeU32(out, base, e.nameHash.lo);
    _writeU32(out, base + 4, e.nameHash.hi);
    _writeU32(out, base + 8, e.value.tag);
    pos += 3;
    switch (e.value) {
      case NvShaderFloat(:final value):
        _writeU32(out, pos << 2, f32ToBits(sanitizeShaderF32(value)));
        pos += 1;
      case NvShaderVec2(:final x, :final y):
        _writeU32(out, pos << 2, f32ToBits(sanitizeShaderF32(x)));
        _writeU32(out, (pos + 1) << 2, f32ToBits(sanitizeShaderF32(y)));
        pos += 2;
      case NvShaderVec3(:final x, :final y, :final z):
        _writeU32(out, pos << 2, f32ToBits(sanitizeShaderF32(x)));
        _writeU32(out, (pos + 1) << 2, f32ToBits(sanitizeShaderF32(y)));
        _writeU32(out, (pos + 2) << 2, f32ToBits(sanitizeShaderF32(z)));
        pos += 3;
      case NvShaderVec4(:final x, :final y, :final z, :final w):
        _writeU32(out, pos << 2, f32ToBits(sanitizeShaderF32(x)));
        _writeU32(out, (pos + 1) << 2, f32ToBits(sanitizeShaderF32(y)));
        _writeU32(out, (pos + 2) << 2, f32ToBits(sanitizeShaderF32(z)));
        _writeU32(out, (pos + 3) << 2, f32ToBits(sanitizeShaderF32(w)));
        pos += 4;
      case NvShaderColor(:final rgba):
        _writeU32(out, pos << 2, rgba & 0xFFFFFFFF);
        pos += 1;
      case NvShaderInt(:final value):
        _writeU32(out, pos << 2, value & 0xFFFFFFFF);
        pos += 1;
    }
    final nameLen = e.name.length;
    _writeU32(out, pos << 2, nameLen);
    pos += 1;
    final nameOff = pos << 2;
    for (var i = 0; i < nameLen; i++) {
      out[nameOff + i] = e.name.codeUnitAt(i);
    }
    pos += (nameLen + 3) >>> 2;
  }

  final hash = (Xxh64Hasher(ShaderTable.uniformsResourceKind)..update(out, 8, out.length)).digest();
  _writeU32(out, 0, hash.lo);
  _writeU32(out, 4, hash.hi);
  return out;
}
