/// Zero-copy decoder and canonical encoder for `nv.res.shader_uniforms` flat resources
/// (matching `packages/modules/shader/src/uniforms/{mod.rs, flat.rs}`).
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_shader_policy.generated.dart';
import 'nv_shader_tables.generated.dart';

/// Maximum number of typed uniform entries permitted in one `nv.res.shader_uniforms` buffer.
const int nvMaxShaderUniforms = NvShaderPolicy.maxShaderUniforms;

/// Maximum UTF-8 byte length of one shader uniform identifier.
const int nvMaxUniformNameBytes = NvShaderPolicy.maxUniformNameBytes;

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
  if (!value.isFinite || value == 0.0) return 0.0;
  final bits = f32ToBits(value);
  return ((bits & 0x7F800000) == 0x7F800000 || bits == 0x80000000) ? 0.0 : f32FromBits(bits);
}

bool _isValidWireF32Bits(int bits) {
  final u = bits & 0xFFFFFFFF;
  return (u & 0x7F800000) != 0x7F800000 && u != 0x80000000;
}

bool isValidShaderUniformName(String name) {
  final len = name.length;
  if (len == 0 || len > nvMaxUniformNameBytes) return false;
  final first = name.codeUnitAt(0);
  if (!_isAsciiAlpha(first) && first != 0x5F) return false;
  for (var i = 1; i < len; i++) {
    final c = name.codeUnitAt(i);
    if (!_isAsciiAlpha(c) && !_isAsciiDigit(c) && c != 0x5F) return false;
  }
  return true;
}

bool _isValidUniformNameBytes(Uint8List bytes, int start, int len) {
  if (len == 0 || len > nvMaxUniformNameBytes) return false;
  final first = bytes[start];
  if (!_isAsciiAlpha(first) && first != 0x5F) return false;
  for (var i = 1; i < len; i++) {
    final c = bytes[start + i];
    if (!_isAsciiAlpha(c) && !_isAsciiDigit(c) && c != 0x5F) return false;
  }
  return true;
}

bool _isAsciiAlpha(int c) => (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A);
bool _isAsciiDigit(int c) => c >= 0x30 && c <= 0x39;
int _u32ToI32(int raw) => (raw & 0xFFFFFFFF).toSigned(32);

/// Packs 8-bit sRGB channels `(r, g, b, a)` into wire `ColorRgba` little-endian `u32`.
int packShaderRgba(int r, int g, int b, [int a = 255]) =>
    (r & 0xFF) + ((g & 0xFF) << 8) + ((b & 0xFF) << 16) + (a & 0xFF) * 0x1000000;

/// Typed value carried by one shader uniform entry.
sealed class NvShaderUniformValue {
  const NvShaderUniformValue();
  int get tag;
  NvShaderUniformValue sanitized();
  (double, double, double, double)? get asRgbaF32 => null;
}

final class NvShaderFloat extends NvShaderUniformValue {
  const NvShaderFloat(this.value);
  final double value;
  @override int get tag => NvShaderUniformTag.float;
  @override NvShaderFloat sanitized() => NvShaderFloat(sanitizeShaderF32(value));
  @override bool operator ==(Object other) => other is NvShaderFloat && other.value == value;
  @override int get hashCode => Object.hash(tag, value);
}

final class NvShaderVec2 extends NvShaderUniformValue {
  const NvShaderVec2(this.x, this.y);
  final double x, y;
  @override int get tag => NvShaderUniformTag.vec2;
  @override NvShaderVec2 sanitized() => NvShaderVec2(sanitizeShaderF32(x), sanitizeShaderF32(y));
  @override bool operator ==(Object other) => other is NvShaderVec2 && other.x == x && other.y == y;
  @override int get hashCode => Object.hash(tag, x, y);
}

final class NvShaderVec3 extends NvShaderUniformValue {
  const NvShaderVec3(this.x, this.y, this.z);
  final double x, y, z;
  @override int get tag => NvShaderUniformTag.vec3;
  @override NvShaderVec3 sanitized() => NvShaderVec3(sanitizeShaderF32(x), sanitizeShaderF32(y), sanitizeShaderF32(z));
  @override bool operator ==(Object other) => other is NvShaderVec3 && other.x == x && other.y == y && other.z == z;
  @override int get hashCode => Object.hash(tag, x, y, z);
}

final class NvShaderVec4 extends NvShaderUniformValue {
  const NvShaderVec4(this.x, this.y, this.z, this.w);
  final double x, y, z, w;
  @override int get tag => NvShaderUniformTag.vec4;
  @override NvShaderVec4 sanitized() =>
      NvShaderVec4(sanitizeShaderF32(x), sanitizeShaderF32(y), sanitizeShaderF32(z), sanitizeShaderF32(w));
  @override (double, double, double, double) get asRgbaF32 => (x, y, z, w);
  @override bool operator ==(Object other) =>
      other is NvShaderVec4 && other.x == x && other.y == y && other.z == z && other.w == w;
  @override int get hashCode => Object.hash(tag, x, y, z, w);
}

final class NvShaderColor extends NvShaderUniformValue {
  const NvShaderColor(this.rgba);
  factory NvShaderColor.rgba(int r, int g, int b, [int a = 255]) => NvShaderColor(packShaderRgba(r, g, b, a));
  final int rgba;
  int get r => rgba & 0xFF;
  int get g => (rgba >>> 8) & 0xFF;
  int get b => (rgba >>> 16) & 0xFF;
  int get a => (rgba >>> 24) & 0xFF;
  @override int get tag => NvShaderUniformTag.color;
  @override NvShaderColor sanitized() => this;
  @override (double, double, double, double) get asRgbaF32 =>
      (r * (1.0 / 255.0), g * (1.0 / 255.0), b * (1.0 / 255.0), a * (1.0 / 255.0));
  @override bool operator ==(Object other) => other is NvShaderColor && other.rgba == rgba;
  @override int get hashCode => Object.hash(tag, rgba);
}

final class NvShaderInt extends NvShaderUniformValue {
  const NvShaderInt(this.value);
  final int value;
  @override int get tag => NvShaderUniformTag.int32;
  @override NvShaderInt sanitized() => NvShaderInt(_u32ToI32(value & 0xFFFFFFFF));
  @override bool operator ==(Object other) => other is NvShaderInt && other.value == value;
  @override int get hashCode => Object.hash(tag, value);
}

/// Decoded uniform entry returned when iterating or encoding [NvShaderUniformsView].
final class NvShaderUniformEntry {
  NvShaderUniformEntry(this.name, this.value, [Key64? nameHash]) : nameHash = nameHash ?? constId(name);
  final Key64 nameHash;
  final String name;
  final NvShaderUniformValue value;
  @override bool operator ==(Object other) =>
      other is NvShaderUniformEntry && other.nameHash == nameHash && other.name == name && other.value == value;
  @override int get hashCode => Object.hash(nameHash, name, value);
}

/// Zero-copy validated view over a flat `nv.res.shader_uniforms` byte buffer.
final class NvShaderUniformsView {
  NvShaderUniformsView._(this._bytes);

  final Uint8List _bytes;

  static NvShaderUniformsView? tryDecode(Uint8List bytes) => validate(bytes) ? NvShaderUniformsView._(bytes) : null;

  static bool validate(Uint8List bytes) {
    final byteLen = bytes.length;
    if (byteLen < 12 || (byteLen & 3) != 0) return false;
    final wordCount = byteLen >>> 2;
    final count = read32LE(bytes, 8);
    if (count > nvMaxShaderUniforms) return false;
    var pos = 3;
    Key64? prevHash;
    var prevNameOff = 0, prevNameLen = 0;

    for (var i = 0; i < count; i++) {
      if (pos + 3 > wordCount) return false;
      final base = pos << 2;
      final hash = Key64(read32LE(bytes, base), read32LE(bytes, base + 4));
      final tag = read32LE(bytes, base + 8);
      pos += 3;

      final int valWords;
      final bool isFloatTag;
      switch (tag) {
        case NvShaderUniformTag.float: valWords = 1; isFloatTag = true;
        case NvShaderUniformTag.vec2: valWords = 2; isFloatTag = true;
        case NvShaderUniformTag.vec3: valWords = 3; isFloatTag = true;
        case NvShaderUniformTag.vec4: valWords = 4; isFloatTag = true;
        case NvShaderUniformTag.color:
        case NvShaderUniformTag.int32: valWords = 1; isFloatTag = false;
        default: return false;
      }
      if (pos + valWords > wordCount) return false;
      if (isFloatTag) {
        for (var k = 0; k < valWords; k++) {
          if (!_isValidWireF32Bits(read32LE(bytes, (pos + k) << 2))) return false;
        }
      }
      pos += valWords;
      if (pos >= wordCount) return false;
      final nameLen = read32LE(bytes, pos << 2);
      if (nameLen == 0 || nameLen > nvMaxUniformNameBytes) return false;
      final paddedWords = (nameLen + 3) >>> 2;
      pos += 1;
      if (pos + paddedWords > wordCount) return false;
      final nameOff = pos << 2;
      for (var p = nameOff + nameLen, padEnd = (pos + paddedWords) << 2; p < padEnd; p++) {
        if (bytes[p] != 0) return false;
      }
      if (!_isValidUniformNameBytes(bytes, nameOff, nameLen)) return false;
      if ((Xxh64Hasher()..update(bytes, nameOff, nameOff + nameLen)).digest() != hash) return false;
      if (prevHash != null) {
        final cmp = prevHash.compareTo(hash);
        if (cmp > 0 || (cmp == 0 && _compareAsciiSlices(bytes, prevNameOff, prevNameLen, nameOff, nameLen) >= 0)) {
          return false;
        }
      }
      prevHash = hash;
      prevNameOff = nameOff;
      prevNameLen = nameLen;
      pos += paddedWords;
    }

    if (pos != wordCount) return false;
    final storedHash = Key64(read32LE(bytes, 0), read32LE(bytes, 4));
    return storedHash == (Xxh64Hasher(ShaderTable.uniformsResourceKind)..update(bytes, 8, byteLen)).digest();
  }

  static int _compareAsciiSlices(Uint8List b, int aOff, int aLen, int bOff, int bLen) {
    final minLen = aLen < bLen ? aLen : bLen;
    for (var i = 0; i < minLen; i++) {
      final diff = b[aOff + i] - b[bOff + i];
      if (diff != 0) return diff;
    }
    return aLen - bLen;
  }

  /// Unmodifiable view over the underlying validated flat bytes.
  Uint8List get bytes => _bytes.asUnmodifiableView();

  /// Deterministic 64-bit `xxh64` content hash from words 0..1.
  Key64 get contentHash => Key64(read32LE(_bytes, 0), read32LE(_bytes, 4));

  /// Number of uniform entries (`0..=32`).
  int get length => read32LE(_bytes, 8);

  /// `true` when the uniform buffer contains zero entries.
  bool get isEmpty => length == 0;

  /// Looks up a uniform by exact [name].
  NvShaderUniformValue? get(String name) => getByHashAndName(constId(name), name);

  NvShaderUniformValue? getByHashAndName(Key64 targetHash, String name) => _lookup(targetHash, name);
  NvShaderUniformValue? getByHash(Key64 targetHash) => _lookup(targetHash, null);

  NvShaderUniformValue? _lookup(Key64 targetHash, String? exactName) {
    final count = length;
    var pos = 3;
    for (var i = 0; i < count; i++) {
      final base = pos << 2;
      final hash = Key64(read32LE(_bytes, base), read32LE(_bytes, base + 4));
      final tag = read32LE(_bytes, base + 8);
      final valPos = pos + 3;
      final nameLenPos = valPos + _valWordCount(tag);
      final nameLen = read32LE(_bytes, nameLenPos << 2);
      final nameOff = (nameLenPos + 1) << 2;
      pos = nameLenPos + 1 + ((nameLen + 3) >>> 2);
      final cmp = hash.compareTo(targetHash);
      if (cmp < 0) continue;
      if (cmp > 0) return null;
      if (exactName == null || _matchesAsciiName(_bytes, nameOff, nameLen, exactName)) {
        return _readValue(tag, valPos << 2);
      }
    }
    return null;
  }

  double floatByHashOr(Key64 hash, double defaultValue) =>
      switch (getByHash(hash)) { final NvShaderFloat v => v.value, _ => defaultValue };

  (double, double) vec2ByHashOr(Key64 hash, (double, double) defaultValue) =>
      switch (getByHash(hash)) { final NvShaderVec2 v => (v.x, v.y), _ => defaultValue };

  (double, double, double, double) rgbaByHashOr(Key64 hash, (double, double, double, double) defaultValue) =>
      getByHash(hash)?.asRgbaF32 ?? defaultValue;

  /// Iterates over all entries in canonical sorted order.
  Iterable<NvShaderUniformEntry> get entries sync* {
    final count = length;
    var pos = 3;
    for (var i = 0; i < count; i++) {
      final base = pos << 2;
      final hash = Key64(read32LE(_bytes, base), read32LE(_bytes, base + 4));
      final tag = read32LE(_bytes, base + 8);
      final valPos = pos + 3;
      final valWords = _valWordCount(tag);
      final nameLenPos = valPos + valWords;
      final nameLen = read32LE(_bytes, nameLenPos << 2);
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
        NvShaderUniformTag.float => NvShaderFloat(f32FromBits(read32LE(_bytes, byteOff))),
        NvShaderUniformTag.vec2 => NvShaderVec2(
            f32FromBits(read32LE(_bytes, byteOff)),
            f32FromBits(read32LE(_bytes, byteOff + 4)),
          ),
        NvShaderUniformTag.vec3 => NvShaderVec3(
            f32FromBits(read32LE(_bytes, byteOff)),
            f32FromBits(read32LE(_bytes, byteOff + 4)),
            f32FromBits(read32LE(_bytes, byteOff + 8)),
          ),
        NvShaderUniformTag.vec4 => NvShaderVec4(
            f32FromBits(read32LE(_bytes, byteOff)),
            f32FromBits(read32LE(_bytes, byteOff + 4)),
            f32FromBits(read32LE(_bytes, byteOff + 8)),
            f32FromBits(read32LE(_bytes, byteOff + 12)),
          ),
        NvShaderUniformTag.color => NvShaderColor(read32LE(_bytes, byteOff)),
        NvShaderUniformTag.int32 => NvShaderInt(_u32ToI32(read32LE(_bytes, byteOff))),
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
  write32LE(out, 8, list.length);
  var pos = 3;
  for (final e in list) {
    final base = pos << 2;
    write32LE(out, base, e.nameHash.lo);
    write32LE(out, base + 4, e.nameHash.hi);
    write32LE(out, base + 8, e.value.tag);
    pos += 3;
    switch (e.value) {
      case NvShaderFloat(:final value):
        write32LE(out, pos << 2, f32ToBits(sanitizeShaderF32(value)));
        pos += 1;
      case NvShaderVec2(:final x, :final y):
        write32LE(out, pos << 2, f32ToBits(sanitizeShaderF32(x)));
        write32LE(out, (pos + 1) << 2, f32ToBits(sanitizeShaderF32(y)));
        pos += 2;
      case NvShaderVec3(:final x, :final y, :final z):
        write32LE(out, pos << 2, f32ToBits(sanitizeShaderF32(x)));
        write32LE(out, (pos + 1) << 2, f32ToBits(sanitizeShaderF32(y)));
        write32LE(out, (pos + 2) << 2, f32ToBits(sanitizeShaderF32(z)));
        pos += 3;
      case NvShaderVec4(:final x, :final y, :final z, :final w):
        write32LE(out, pos << 2, f32ToBits(sanitizeShaderF32(x)));
        write32LE(out, (pos + 1) << 2, f32ToBits(sanitizeShaderF32(y)));
        write32LE(out, (pos + 2) << 2, f32ToBits(sanitizeShaderF32(z)));
        write32LE(out, (pos + 3) << 2, f32ToBits(sanitizeShaderF32(w)));
        pos += 4;
      case NvShaderColor(:final rgba):
        write32LE(out, pos << 2, rgba & 0xFFFFFFFF);
        pos += 1;
      case NvShaderInt(:final value):
        write32LE(out, pos << 2, value & 0xFFFFFFFF);
        pos += 1;
    }
    final nameLen = e.name.length;
    write32LE(out, pos << 2, nameLen);
    pos += 1;
    final nameOff = pos << 2;
    for (var i = 0; i < nameLen; i++) {
      out[nameOff + i] = e.name.codeUnitAt(i);
    }
    pos += (nameLen + 3) >>> 2;
  }

  final hash = (Xxh64Hasher(ShaderTable.uniformsResourceKind)..update(out, 8, out.length)).digest();
  write32LE(out, 0, hash.lo);
  write32LE(out, 4, hash.hi);
  return out;
}

/// Zero-copy O(log N) lookup view over one node's sorted `NvParamOverride` slab range, with
/// strict kind matching and deterministic `XXH64` content hashing.
final class NvShaderParamOverrides {
  NvShaderParamOverrides._(this._words, this._floats, this._start, this._end);

  static final Uint32List _emptyWords = Uint32List(0);
  static final Float32List _emptyFloats = Float32List(0);
  static final NvShaderParamOverrides empty = NvShaderParamOverrides._(_emptyWords, _emptyFloats, 0, 0);

  /// Zero-copy view over [scene]'s `paramOverrides` slice for [nodeId].
  factory NvShaderParamOverrides.fromScene(SceneReader scene, int nodeId) {
    if (scene.paramOverrideCount == 0) return empty;
    final (start, end) = scene.paramOverridesRange(nodeId);
    return fromRange(scene.paramOverrides, start, end, scene.paramOverridesF);
  }

  /// Zero-copy view over `[start, end)` in a validated `NvParamOverride` `Uint32List` slab.
  static NvShaderParamOverrides fromRange(Uint32List words, int start, int end, [Float32List? floats]) =>
      start >= end
          ? empty
          : NvShaderParamOverrides._(
              words,
              floats != null && floats.length == words.length ? floats : Float32List.sublistView(words),
              start,
              end,
            );

  /// Packs a list of [ParamOverride] records sorted by unsigned 64-bit `key`.
  factory NvShaderParamOverrides.fromList(List<ParamOverride> overrides) {
    if (overrides.isEmpty) return empty;
    final sorted = List<ParamOverride>.of(overrides)..sort((a, b) => a.key.compareTo(b.key));
    final words = Uint32List(sorted.length * paramOverrideWords);
    final floats = Float32List.sublistView(words);
    for (var i = 0; i < sorted.length; i++) {
      final o = sorted[i], b = i * paramOverrideWords;
      words[b] = o.nodeId;
      words[b + 1] = o.kind;
      words[b + 2] = o.key.lo;
      words[b + 3] = o.key.hi;
      if (o.kind == nvParamOverrideI32) {
        words[b + 4] = o.rawInt & 0xFFFFFFFF;
      } else {
        floats[b + 4] = o.v0;
        floats[b + 5] = o.v1;
        floats[b + 6] = o.v2;
        floats[b + 7] = o.v3;
      }
    }
    return NvShaderParamOverrides._(words, floats, 0, sorted.length);
  }

  final Uint32List _words;
  final Float32List _floats;
  final int _start;
  final int _end;
  Key64? _cachedHash;

  bool get isEmpty => _start >= _end;
  int get length => _end - _start;

  /// Deterministic `XXH64` hash over all active overrides for this node (`Key64.zero` when empty).
  Key64 get contentHash {
    if (isEmpty) return Key64.zero;
    final cached = _cachedHash;
    if (cached != null) return cached;
    final h = Xxh64Hasher(Xxh64Primes.prime1);
    for (var i = _start; i < _end; i++) {
      final b = i * paramOverrideWords, kind = _words[b + 1];
      h
        ..updateU32(kind)
        ..updateU32(_words[b + 2])
        ..updateU32(_words[b + 3]);
      for (var lane = 0; lane < 4; lane++) {
        h.updateU32(_canonicalLaneBits(b, kind, lane));
      }
    }
    return _cachedHash = h.digest();
  }

  /// Mixes an override [ovHash] into [base] (`base` unchanged when `ovHash == Key64.zero`).
  static Key64 mixHash(Key64 base, Key64 ovHash) =>
      ovHash == Key64.zero ? base : (Xxh64Hasher(base)..updateU64(ovHash)).digest();

  int _canonicalLaneBits(int b, int kind, int lane) => switch (kind) {
        nvParamOverrideF32 => lane == 0 ? f32ToBits(sanitizeShaderF32(_floats[b + 4])) : 0,
        nvParamOverrideVec2 => lane < 2 ? f32ToBits(sanitizeShaderF32(_floats[b + 4 + lane])) : 0,
        nvParamOverrideVec3 => lane < 3 ? f32ToBits(sanitizeShaderF32(_floats[b + 4 + lane])) : 0,
        nvParamOverrideVec4 => f32ToBits(sanitizeShaderF32(_floats[b + 4 + lane])),
        nvParamOverrideColorRgba => f32ToBits(_clampUnit(_floats[b + 4 + lane])),
        nvParamOverrideI32 => lane == 0 ? _words[b + 4] : 0,
        _ => 0,
      };

  static double _clampUnit(double v) {
    final s = sanitizeShaderF32(v);
    return s < 0.0 ? 0.0 : (s > 1.0 ? 1.0 : s);
  }

  int _findIndex(Key64 key) {
    var lo = _start, hi = _end - 1;
    final thi = key.hi, tlo = key.lo;
    while (lo <= hi) {
      final mid = (lo + hi) >>> 1;
      final b = mid * paramOverrideWords;
      final hiW = _words[b + 3], loW = _words[b + 2];
      if (hiW == thi && loW == tlo) return mid;
      if (hiW < thi || (hiW == thi && loW < tlo)) {
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    return -1;
  }

  double? tryFloat(Key64 key) {
    final idx = _findIndex(key);
    if (idx < 0) return null;
    final b = idx * paramOverrideWords;
    return _words[b + 1] == nvParamOverrideF32 ? sanitizeShaderF32(_floats[b + 4]) : null;
  }

  (double, double)? tryVec2(Key64 key) {
    final idx = _findIndex(key);
    if (idx < 0) return null;
    final b = idx * paramOverrideWords;
    return _words[b + 1] == nvParamOverrideVec2
        ? (sanitizeShaderF32(_floats[b + 4]), sanitizeShaderF32(_floats[b + 5]))
        : null;
  }

  (double, double, double)? tryVec3(Key64 key) {
    final idx = _findIndex(key);
    if (idx < 0) return null;
    final b = idx * paramOverrideWords;
    return _words[b + 1] == nvParamOverrideVec3
        ? (sanitizeShaderF32(_floats[b + 4]), sanitizeShaderF32(_floats[b + 5]), sanitizeShaderF32(_floats[b + 6]))
        : null;
  }

  (double, double, double, double)? tryVec4(Key64 key) {
    final idx = _findIndex(key);
    if (idx < 0) return null;
    final b = idx * paramOverrideWords, kind = _words[b + 1];
    if (kind == nvParamOverrideColorRgba) {
      return (_clampUnit(_floats[b + 4]), _clampUnit(_floats[b + 5]), _clampUnit(_floats[b + 6]), _clampUnit(_floats[b + 7]));
    }
    if (kind == nvParamOverrideVec4) {
      return (sanitizeShaderF32(_floats[b + 4]), sanitizeShaderF32(_floats[b + 5]), sanitizeShaderF32(_floats[b + 6]), sanitizeShaderF32(_floats[b + 7]));
    }
    return null;
  }

  int? tryInt(Key64 key) {
    final idx = _findIndex(key);
    if (idx < 0) return null;
    final b = idx * paramOverrideWords;
    return _words[b + 1] == nvParamOverrideI32 ? _u32ToI32(_words[b + 4]) : null;
  }

  double floatOr(Key64 key, NvShaderUniformsView? base, double def) =>
      tryFloat(key) ?? base?.floatByHashOr(key, def) ?? def;

  (double, double) vec2Or(Key64 key, NvShaderUniformsView? base, (double, double) def) =>
      tryVec2(key) ?? base?.vec2ByHashOr(key, def) ?? def;

  (double, double, double) vec3Or(Key64 key, NvShaderUniformsView? base, (double, double, double) def) =>
      tryVec3(key) ?? switch (base?.getByHash(key)) { final NvShaderVec3 v => (v.x, v.y, v.z), _ => def };

  (double, double, double, double) rgbaOr(Key64 key, NvShaderUniformsView? base, (double, double, double, double) def) =>
      tryVec4(key) ?? base?.rgbaByHashOr(key, def) ?? def;

  int intOr(Key64 key, NvShaderUniformsView? base, int def) =>
      tryInt(key) ?? switch (base?.getByHash(key)) { final NvShaderInt v => v.value, _ => def };
}
