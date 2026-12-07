/// Zero-copy decoder, validator, and canonical encoder for `nv.res.shader_source` flat resources
/// (matching `packages/modules/shader/src/source.rs`).
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_shader_tables.generated.dart';

/// Maximum UTF-8 byte length permitted per shading language target in one `ShaderSource`.
const int nvMaxShaderSourceBytes = 64 * 1024;

const int _bitSksl = 1 << 0;
const int _bitGlslEs300 = 1 << 1;
const int _bitWgsl = 1 << 2;
const int _bitMsl = 1 << 3;
const int _allLangMask = _bitSksl | _bitGlslEs300 | _bitWgsl | _bitMsl;

/// Target shading language supported by Native View Engine renderers.
enum NvShaderLanguage {
  sksl(1, 'sksl'),
  glslEs300(2, 'glsl-es300'),
  wgsl(3, 'wgsl'),
  msl(4, 'msl');

  const NvShaderLanguage(this.wireValue, this.token);
  final int wireValue;
  final String token;
}

/// Validation failure returned by [validateShaderText].
enum NvShaderValidationError {
  empty,
  tooLarge,
  disallowedControlChar,
  unbalancedDelimiters,
  missingEntryPoint,
}

bool _isDisallowedControlByte(int b) =>
    b == 0 || (b < 0x20 && b != 0x0A && b != 0x0D && b != 0x09) || b == 0x7F;

bool _isIdByte(int b) =>
    (b >= 0x41 && b <= 0x5A) ||
    (b >= 0x61 && b <= 0x7A) ||
    (b >= 0x30 && b <= 0x39) ||
    b == 0x5F;

bool _isAsciiWs(int b) => b == 0x20 || b == 0x09 || b == 0x0D || b == 0x0A;

bool _startsWithBytes(Uint8List bytes, int off, int end, List<int> token) {
  if (end - off < token.length) return false;
  for (var k = 0; k < token.length; k++) {
    if (bytes[off + k] != token[k]) return false;
  }
  return true;
}

bool _matchesIdentToken(Uint8List bytes, int start, int i, int end, List<int> token) {
  if (!_startsWithBytes(bytes, i, end, token)) return false;
  final beforeOk = i == start || !_isIdByte(bytes[i - 1]);
  final afterIdx = i + token.length;
  final afterOk = afterIdx >= end || !_isIdByte(bytes[afterIdx]);
  return beforeOk && afterOk;
}

const List<int> _tokMain = <int>[0x6D, 0x61, 0x69, 0x6E]; // "main"
const List<int> _tokFragment = <int>[0x66, 0x72, 0x61, 0x67, 0x6D, 0x65, 0x6E, 0x74]; // "fragment"
const List<int> _tokStitchable = <int>[0x73, 0x74, 0x69, 0x74, 0x63, 0x68, 0x61, 0x62, 0x6C, 0x65]; // "stitchable"

bool _matchesWgslFragmentAttr(Uint8List bytes, int i, int end) {
  if (bytes[i] != 0x40) return false; // '@'
  var j = i + 1;
  while (j < end && _isAsciiWs(bytes[j])) {
    j++;
  }
  if (!_startsWithBytes(bytes, j, end, _tokFragment)) return false;
  final after = j + _tokFragment.length;
  return after >= end || !_isIdByte(bytes[after]);
}

bool _matchesMslStitchableAttr(Uint8List bytes, int i, int end) {
  if (end - i < 2 || bytes[i] != 0x5B || bytes[i + 1] != 0x5B) return false; // "[["
  var j = i + 2;
  while (j < end && _isAsciiWs(bytes[j])) {
    j++;
  }
  if (!_startsWithBytes(bytes, j, end, _tokStitchable)) return false;
  j += _tokStitchable.length;
  while (j < end && _isAsciiWs(bytes[j])) {
    j++;
  }
  return end - j >= 2 && bytes[j] == 0x5D && bytes[j + 1] == 0x5D; // "]]"
}

/// Validates a custom shader source string matching Rust `validate_shader_text` (size bounds,
/// control-char check, comment-aware delimiter balance, and target entry point presence).
NvShaderValidationError? validateShaderText(NvShaderLanguage lang, String src) {
  if (src.trim().isEmpty) {
    return NvShaderValidationError.empty;
  }
  final Uint8List bytes;
  try {
    bytes = encodeUtf8Strict(src);
  } catch (_) {
    return NvShaderValidationError.disallowedControlChar;
  }
  return _validateShaderUtf8Bytes(lang, bytes, 0, bytes.length);
}

NvShaderValidationError? _validateShaderUtf8Bytes(
  NvShaderLanguage lang,
  Uint8List bytes,
  int start,
  int end,
) {
  final len = end - start;
  if (len == 0) {
    return NvShaderValidationError.empty;
  }
  if (len > nvMaxShaderSourceBytes) {
    return NvShaderValidationError.tooLarge;
  }
  var allWs = true;
  var i = start;
  var parenDepth = 0;
  var braceDepth = 0;
  var inLineComment = false;
  var blockDepth = 0;
  var hasEntry = false;

  while (i < end) {
    final b = bytes[i];
    if (_isDisallowedControlByte(b)) {
      return NvShaderValidationError.disallowedControlChar;
    }
    if (allWs && !_isAsciiWs(b)) {
      allWs = false;
    }

    if (inLineComment) {
      if (b == 0x0A) {
        inLineComment = false;
      }
      i++;
      continue;
    }

    if (blockDepth > 0) {
      if (lang == NvShaderLanguage.wgsl && b == 0x2F && i + 1 < end && bytes[i + 1] == 0x2A) {
        blockDepth++;
        i += 2;
        continue;
      }
      if (b == 0x2A && i + 1 < end && bytes[i + 1] == 0x2F) {
        blockDepth--;
        i += 2;
        continue;
      }
      i++;
      continue;
    }

    if (b == 0x2F && i + 1 < end && bytes[i + 1] == 0x2F) {
      inLineComment = true;
      i += 2;
      continue;
    }
    if (b == 0x2F && i + 1 < end && bytes[i + 1] == 0x2A) {
      blockDepth = 1;
      i += 2;
      continue;
    }

    if (b == 0x28) {
      parenDepth++;
    } else if (b == 0x29) {
      parenDepth--;
      if (parenDepth < 0) return NvShaderValidationError.unbalancedDelimiters;
    } else if (b == 0x7B) {
      braceDepth++;
    } else if (b == 0x7D) {
      braceDepth--;
      if (braceDepth < 0) return NvShaderValidationError.unbalancedDelimiters;
    }

    if (!hasEntry) {
      hasEntry = switch (lang) {
        NvShaderLanguage.sksl || NvShaderLanguage.glslEs300 =>
          b == 0x6D && _matchesIdentToken(bytes, start, i, end, _tokMain),
        NvShaderLanguage.wgsl => b == 0x40 && _matchesWgslFragmentAttr(bytes, i, end),
        NvShaderLanguage.msl => (b == 0x5B && _matchesMslStitchableAttr(bytes, i, end)) ||
            (b == 0x66 && _matchesIdentToken(bytes, start, i, end, _tokFragment)),
      };
    }

    i++;
  }

  if (allWs) {
    return NvShaderValidationError.empty;
  }
  if (blockDepth != 0 || parenDepth != 0 || braceDepth != 0) {
    return NvShaderValidationError.unbalancedDelimiters;
  }
  if (!hasEntry) {
    return NvShaderValidationError.missingEntryPoint;
  }
  return null;
}

int _readU32(Uint8List b, int offset) =>
    b[offset] + (b[offset + 1] << 8) + (b[offset + 2] << 16) + b[offset + 3] * 0x1000000;

void _writeU32(Uint8List b, int offset, int v) {
  b[offset] = v & 0xFF;
  b[offset + 1] = (v >>> 8) & 0xFF;
  b[offset + 2] = (v >>> 16) & 0xFF;
  b[offset + 3] = (v >>> 24) & 0xFF;
}

/// Zero-copy validated view over a flat `nv.res.shader_source` byte buffer.
final class NvShaderSourceView {
  NvShaderSourceView._(this._bytes);

  final Uint8List _bytes;

  /// Validates [bytes] against the exact Rust `ShaderSource::validate` contract and returns a
  /// zero-copy view, or `null` if malformed.
  static NvShaderSourceView? tryDecode(Uint8List bytes) {
    if (!validate(bytes)) {
      return null;
    }
    return NvShaderSourceView._(bytes);
  }

  /// Validates [bytes] without allocating decoded strings.
  static bool validate(Uint8List bytes) {
    final byteLen = bytes.length;
    if (byteLen < 28 || (byteLen & 3) != 0) {
      return false;
    }
    final wordCount = byteLen >>> 2;
    final mask = _readU32(bytes, 8);
    if (mask == 0 || (mask & ~_allLangMask) != 0) {
      return false;
    }
    final l0 = _readU32(bytes, 12);
    final l1 = _readU32(bytes, 16);
    final l2 = _readU32(bytes, 20);
    final l3 = _readU32(bytes, 24);
    if (l0 > nvMaxShaderSourceBytes ||
        l1 > nvMaxShaderSourceBytes ||
        l2 > nvMaxShaderSourceBytes ||
        l3 > nvMaxShaderSourceBytes) {
      return false;
    }
    final totalBytes = l0 + l1 + l2 + l3;
    final payloadWords = (totalBytes + 3) >>> 2;
    if (wordCount != 7 + payloadWords) {
      return false;
    }
    const payloadStart = 28;
    for (var p = payloadStart + totalBytes; p < byteLen; p++) {
      if (bytes[p] != 0) {
        return false;
      }
    }
    final lens = <int>[l0, l1, l2, l3];
    const bits = <int>[_bitSksl, _bitGlslEs300, _bitWgsl, _bitMsl];
    const langs = <NvShaderLanguage>[
      NvShaderLanguage.sksl,
      NvShaderLanguage.glslEs300,
      NvShaderLanguage.wgsl,
      NvShaderLanguage.msl,
    ];
    var off = payloadStart;
    for (var idx = 0; idx < 4; idx++) {
      final len = lens[idx];
      final end = off + len;
      if ((mask & bits[idx]) != 0) {
        if (!isValidUtf8(bytes, off, end)) {
          return false;
        }
        if (_validateShaderUtf8Bytes(langs[idx], bytes, off, end) != null) {
          return false;
        }
      } else if (len != 0) {
        return false;
      }
      off = end;
    }
    final storedHash = Key64(_readU32(bytes, 0), _readU32(bytes, 4));
    final expectedHash =
        (Xxh64Hasher(ShaderTable.sourceResourceKind)..update(bytes, 8, byteLen)).digest();
    return storedHash == expectedHash;
  }

  Uint8List get bytes => _bytes;

  Key64 get contentHash => Key64(_readU32(_bytes, 0), _readU32(_bytes, 4));

  int get languageMask => _readU32(_bytes, 8);

  String? _readSlot(int bit, int slot) {
    if ((languageMask & bit) == 0) return null;
    var off = 28;
    for (var i = 0; i < slot; i++) {
      off += _readU32(_bytes, 12 + i * 4);
    }
    final len = _readU32(_bytes, 12 + slot * 4);
    return decodeUtf8PreserveBom(Uint8List.sublistView(_bytes, off, off + len));
  }

  String? get sksl => _readSlot(_bitSksl, 0);
  String? get glslEs300 => _readSlot(_bitGlslEs300, 1);
  String? get wgsl => _readSlot(_bitWgsl, 2);
  String? get msl => _readSlot(_bitMsl, 3);

  String? forLanguage(NvShaderLanguage lang) => switch (lang) {
        NvShaderLanguage.sksl => sksl,
        NvShaderLanguage.glslEs300 => glslEs300,
        NvShaderLanguage.wgsl => wgsl,
        NvShaderLanguage.msl => msl,
      };
}

/// Encodes a validated multi-target `nv.res.shader_source` bundle matching Rust
/// `ShaderSource::write_words`. Returns `null` if empty or any attached target fails validation.
Uint8List? encodeShaderSource({
  String? sksl,
  String? glslEs300,
  String? wgsl,
  String? msl,
}) {
  var mask = 0;
  Uint8List? b0;
  Uint8List? b1;
  Uint8List? b2;
  Uint8List? b3;

  Uint8List? check(String? text, NvShaderLanguage lang, int bit) {
    if (text == null) return null;
    if (validateShaderText(lang, text) != null) return null;
    mask |= bit;
    return encodeUtf8Strict(text);
  }

  if (sksl != null) {
    b0 = check(sksl, NvShaderLanguage.sksl, _bitSksl);
    if (b0 == null) return null;
  }
  if (glslEs300 != null) {
    b1 = check(glslEs300, NvShaderLanguage.glslEs300, _bitGlslEs300);
    if (b1 == null) return null;
  }
  if (wgsl != null) {
    b2 = check(wgsl, NvShaderLanguage.wgsl, _bitWgsl);
    if (b2 == null) return null;
  }
  if (msl != null) {
    b3 = check(msl, NvShaderLanguage.msl, _bitMsl);
    if (b3 == null) return null;
  }
  if (mask == 0) {
    return null;
  }

  final l0 = b0?.length ?? 0;
  final l1 = b1?.length ?? 0;
  final l2 = b2?.length ?? 0;
  final l3 = b3?.length ?? 0;
  final totalBytes = l0 + l1 + l2 + l3;
  final payloadWords = (totalBytes + 3) >>> 2;
  final out = Uint8List((7 + payloadWords) << 2);

  _writeU32(out, 8, mask);
  _writeU32(out, 12, l0);
  _writeU32(out, 16, l1);
  _writeU32(out, 20, l2);
  _writeU32(out, 24, l3);

  var off = 28;
  if (b0 != null) {
    out.setRange(off, off + l0, b0);
    off += l0;
  }
  if (b1 != null) {
    out.setRange(off, off + l1, b1);
    off += l1;
  }
  if (b2 != null) {
    out.setRange(off, off + l2, b2);
    off += l2;
  }
  if (b3 != null) {
    out.setRange(off, off + l3, b3);
  }

  final hash = (Xxh64Hasher(ShaderTable.sourceResourceKind)..update(out, 8, out.length)).digest();
  _writeU32(out, 0, hash.lo);
  _writeU32(out, 4, hash.hi);
  return out;
}
