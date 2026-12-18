/// Zero-copy decoder, validator, and canonical encoder for `nv.res.shader_source` flat resources
/// (matching `packages/modules/shader/src/source/`).
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_shader_policy.generated.dart';
import 'nv_shader_tables.generated.dart';

/// Maximum UTF-8 byte length permitted per text shading language target in one `ShaderSource`.
const int nvMaxShaderSourceBytes = NvShaderPolicy.maxShaderSourceBytes;

/// Maximum binary byte length permitted for an aligned SPIR-V payload in one `ShaderSource`.
const int nvMaxShaderSpirvBytes = NvShaderPolicy.maxShaderSpirvBytes;

/// Maximum 32-bit word count permitted for an aligned SPIR-V payload in one `ShaderSource`.
const int nvMaxShaderSpirvWords = nvMaxShaderSpirvBytes >>> 2;

/// Little-endian SPIR-V binary magic word (`0x07230203`).
const int nvShaderSpirvMagic = NvShaderPolicy.shaderSpirvMagic;

/// Minimum SPIR-V module header length in 32-bit words.
const int nvShaderSpirvMinWords = NvShaderPolicy.shaderSpirvMinWords;

/// Fixed header words (hash lo/hi, language mask, SPIR-V word count) before the SPIR-V words.
const int _headerWords = NvShaderPolicy.shaderSourceHeaderWords;

/// Byte offset of the first SPIR-V word (just past the fixed header).
const int _headerBytes = _headerWords * 4;

/// Text shading-language slots (SkSL, GLSL ES 3.00, WGSL, MSL, HLSL) in the string pack.
const int _textTargets = NvShaderPolicy.shaderSourceTextTargets;

const int _bitSksl = 1 << 0;
const int _bitGlslEs300 = 1 << 1;
const int _bitWgsl = 1 << 2;
const int _bitMsl = 1 << 3;
const int _bitHlsl = 1 << 4;
const int _bitSpirv = 1 << 5;
const int _allLangMask =
    _bitSksl | _bitGlslEs300 | _bitWgsl | _bitMsl | _bitHlsl | _bitSpirv;

/// Target shading language supported by Native View Engine renderers.
enum NvShaderLanguage {
  sksl(1, 'sksl'),
  glslEs300(2, 'glsl-es300'),
  wgsl(3, 'wgsl'),
  msl(4, 'msl'),
  hlsl(5, 'hlsl'),
  spirv(6, 'spirv');

  const NvShaderLanguage(this.wireValue, this.token);
  final int wireValue;
  final String token;
}

/// Validation failure returned by [validateShaderText], [validateSpirvWords], and
/// [validateSpirvBytes].
enum NvShaderValidationError {
  empty,
  tooLarge,
  disallowedControlChar,
  unbalancedDelimiters,
  missingEntryPoint,
  invalidSpirv,
  binaryTargetNotText,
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
const List<int> _tokFsMain = <int>[0x66, 0x73, 0x5F, 0x6D, 0x61, 0x69, 0x6E]; // "fs_main"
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

int _langBit(NvShaderLanguage lang) => switch (lang) {
      NvShaderLanguage.sksl => _bitSksl,
      NvShaderLanguage.glslEs300 => _bitGlslEs300,
      NvShaderLanguage.wgsl => _bitWgsl,
      NvShaderLanguage.msl => _bitMsl,
      NvShaderLanguage.hlsl => _bitHlsl,
      NvShaderLanguage.spirv => _bitSpirv,
    };

/// Validates an aligned SPIR-V 32-bit word stream matching Rust `validate_spirv_words`.
NvShaderValidationError? validateSpirvWords(List<int> words) {
  if (words.isEmpty) {
    return NvShaderValidationError.empty;
  }
  if (words.length > nvMaxShaderSpirvWords) {
    return NvShaderValidationError.tooLarge;
  }
  if (words.length < nvShaderSpirvMinWords) {
    return NvShaderValidationError.invalidSpirv;
  }
  if (words is! Uint32List) {
    for (var i = 0; i < words.length; i++) {
      final w = words[i];
      if (w < 0 || w > 0xFFFFFFFF) {
        return NvShaderValidationError.invalidSpirv;
      }
    }
  }
  if (words[0] != nvShaderSpirvMagic || words[3] == 0 || words[4] != 0) {
    return NvShaderValidationError.invalidSpirv;
  }
  return null;
}

/// Validates a 4-byte-aligned little-endian SPIR-V byte slice matching Rust `validate_spirv_bytes`.
NvShaderValidationError? validateSpirvBytes(Uint8List bytes, [int start = 0, int? end]) {
  final hi = end ?? bytes.length;
  if (start < 0 || hi < start || hi > bytes.length) {
    return NvShaderValidationError.invalidSpirv;
  }
  final len = hi - start;
  if (len == 0) {
    return NvShaderValidationError.empty;
  }
  if ((len & 3) != 0) {
    return NvShaderValidationError.invalidSpirv;
  }
  if (len > nvMaxShaderSpirvBytes) {
    return NvShaderValidationError.tooLarge;
  }
  if (len < nvShaderSpirvMinWords * 4) {
    return NvShaderValidationError.invalidSpirv;
  }
  final magic = read32LE(bytes, start);
  final bound = read32LE(bytes, start + 12);
  final schema = read32LE(bytes, start + 16);
  if (magic != nvShaderSpirvMagic || bound == 0 || schema != 0) {
    return NvShaderValidationError.invalidSpirv;
  }
  return null;
}

/// Validates a custom shader source string matching Rust `validate_shader_text` (size bounds,
/// control-char check, comment-aware delimiter balance, and target entry point presence).
NvShaderValidationError? validateShaderText(NvShaderLanguage lang, String src) {
  if (lang == NvShaderLanguage.spirv) {
    return NvShaderValidationError.binaryTargetNotText;
  }
  if (src.isEmpty) {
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
  if (lang == NvShaderLanguage.spirv) {
    return NvShaderValidationError.binaryTargetNotText;
  }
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
        NvShaderLanguage.hlsl => (b == 0x6D && _matchesIdentToken(bytes, start, i, end, _tokMain)) ||
            (b == 0x66 && _matchesIdentToken(bytes, start, i, end, _tokFsMain)),
        NvShaderLanguage.spirv => false,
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
    if (byteLen < (_headerWords + _textTargets) * 4 || (byteLen & 3) != 0) {
      return false;
    }
    final wordCount = byteLen >>> 2;
    final mask = read32LE(bytes, 8);
    if (mask == 0 || (mask & ~_allLangMask) != 0) {
      return false;
    }
    final spirvWc = read32LE(bytes, 12);
    if ((mask & _bitSpirv) != 0) {
      if (spirvWc < nvShaderSpirvMinWords || spirvWc > nvMaxShaderSpirvWords) {
        return false;
      }
    } else if (spirvWc != 0) {
      return false;
    }
    final packWordOffset = _headerWords + spirvWc;
    if (wordCount < packWordOffset + _textTargets) {
      return false;
    }
    if (spirvWc > 0) {
      if (validateSpirvBytes(bytes, _headerBytes, _headerBytes + (spirvWc << 2)) != null) {
        return false;
      }
    }
    final packBase = packWordOffset << 2;
    final l0 = read32LE(bytes, packBase + 0);
    final l1 = read32LE(bytes, packBase + 4);
    final l2 = read32LE(bytes, packBase + 8);
    final l3 = read32LE(bytes, packBase + 12);
    final l4 = read32LE(bytes, packBase + 16);
    if (l0 > nvMaxShaderSourceBytes ||
        l1 > nvMaxShaderSourceBytes ||
        l2 > nvMaxShaderSourceBytes ||
        l3 > nvMaxShaderSourceBytes ||
        l4 > nvMaxShaderSourceBytes) {
      return false;
    }
    final totalBytes = l0 + l1 + l2 + l3 + l4;
    final payloadWords = (totalBytes + 3) >>> 2;
    if (wordCount != packWordOffset + _textTargets + payloadWords) {
      return false;
    }
    final payloadStart = packBase + _textTargets * 4;
    for (var p = payloadStart + totalBytes; p < byteLen; p++) {
      if (bytes[p] != 0) {
        return false;
      }
    }
    var off = payloadStart;
    bool checkSlot(int len, int bit, NvShaderLanguage lang) {
      final end = off + len;
      if ((mask & bit) != 0) {
        if (!isValidUtf8(bytes, off, end)) {
          return false;
        }
        if (_validateShaderUtf8Bytes(lang, bytes, off, end) != null) {
          return false;
        }
      } else if (len != 0) {
        return false;
      }
      off = end;
      return true;
    }

    if (!checkSlot(l0, _bitSksl, NvShaderLanguage.sksl) ||
        !checkSlot(l1, _bitGlslEs300, NvShaderLanguage.glslEs300) ||
        !checkSlot(l2, _bitWgsl, NvShaderLanguage.wgsl) ||
        !checkSlot(l3, _bitMsl, NvShaderLanguage.msl) ||
        !checkSlot(l4, _bitHlsl, NvShaderLanguage.hlsl)) {
      return false;
    }
    final storedHash = Key64(read32LE(bytes, 0), read32LE(bytes, 4));
    final expectedHash =
        (Xxh64Hasher(ShaderTable.sourceResourceKind)..update(bytes, 8, byteLen)).digest();
    return storedHash == expectedHash;
  }

  Uint8List get bytes => _bytes.asUnmodifiableView();

  Key64 get contentHash => Key64(read32LE(_bytes, 0), read32LE(_bytes, 4));

  int get languageMask => read32LE(_bytes, 8);

  int get spirvWordCount => read32LE(_bytes, 12);

  bool has(NvShaderLanguage lang) => (languageMask & _langBit(lang)) != 0;

  /// Zero-copy unmodifiable byte view over the attached SPIR-V binary payload, or `null`.
  Uint8List? get spirvBytes {
    if ((languageMask & _bitSpirv) == 0) return null;
    final count = spirvWordCount;
    return Uint8List.sublistView(_bytes, _headerBytes, _headerBytes + (count << 2)).asUnmodifiableView();
  }

  /// Unmodifiable 32-bit word view over the attached SPIR-V binary payload (zero-copy when
  /// 4-byte aligned on little-endian hosts), or `null` if not attached.
  Uint32List? get spirvWords {
    if ((languageMask & _bitSpirv) == 0) return null;
    final count = spirvWordCount;
    final byteOffset = _bytes.offsetInBytes + _headerBytes;
    if ((byteOffset & 3) == 0 && Endian.host == Endian.little) {
      return Uint32List.view(_bytes.buffer, byteOffset, count).asUnmodifiableView();
    }
    final out = Uint32List(count);
    for (var i = 0; i < count; i++) {
      out[i] = read32LE(_bytes, _headerBytes + (i << 2));
    }
    return out.asUnmodifiableView();
  }

  String? _readSlot(int bit, int slot) {
    if ((languageMask & bit) == 0) return null;
    final packBase = (_headerWords + spirvWordCount) << 2;
    var off = packBase + _textTargets * 4;
    for (var i = 0; i < slot; i++) {
      off += read32LE(_bytes, packBase + i * 4);
    }
    final len = read32LE(_bytes, packBase + slot * 4);
    return decodeUtf8PreserveBom(Uint8List.sublistView(_bytes, off, off + len));
  }

  String? get sksl => _readSlot(_bitSksl, 0);
  String? get glslEs300 => _readSlot(_bitGlslEs300, 1);
  String? get wgsl => _readSlot(_bitWgsl, 2);
  String? get msl => _readSlot(_bitMsl, 3);
  String? get hlsl => _readSlot(_bitHlsl, 4);

  String? forLanguage(NvShaderLanguage lang) => switch (lang) {
        NvShaderLanguage.sksl => sksl,
        NvShaderLanguage.glslEs300 => glslEs300,
        NvShaderLanguage.wgsl => wgsl,
        NvShaderLanguage.msl => msl,
        NvShaderLanguage.hlsl => hlsl,
        NvShaderLanguage.spirv => null,
      };
}

/// Encodes a validated multi-target `nv.res.shader_source` bundle matching Rust
/// `ShaderSource::write_words`. Returns `null` if empty or any attached target fails validation.
Uint8List? encodeShaderSource({
  String? sksl,
  String? glslEs300,
  String? wgsl,
  String? msl,
  String? hlsl,
  List<int>? spirv,
  Uint8List? spirvBytes,
}) {
  if (spirv != null && spirvBytes != null) {
    return null;
  }
  var mask = 0;
  var spirvWc = 0;
  if (spirv != null) {
    if (validateSpirvWords(spirv) != null) return null;
    mask |= _bitSpirv;
    spirvWc = spirv.length;
  } else if (spirvBytes != null) {
    if (validateSpirvBytes(spirvBytes) != null) return null;
    mask |= _bitSpirv;
    spirvWc = spirvBytes.length >>> 2;
  }

  Uint8List? b0;
  Uint8List? b1;
  Uint8List? b2;
  Uint8List? b3;
  Uint8List? b4;

  Uint8List? check(String? text, NvShaderLanguage lang, int bit) {
    if (text == null) return null;
    if (text.isEmpty) return null;
    final Uint8List encoded;
    try {
      encoded = encodeUtf8Strict(text);
    } catch (_) {
      return null;
    }
    if (_validateShaderUtf8Bytes(lang, encoded, 0, encoded.length) != null) {
      return null;
    }
    mask |= bit;
    return encoded;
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
  if (hlsl != null) {
    b4 = check(hlsl, NvShaderLanguage.hlsl, _bitHlsl);
    if (b4 == null) return null;
  }
  if (mask == 0) {
    return null;
  }

  final l0 = b0?.length ?? 0;
  final l1 = b1?.length ?? 0;
  final l2 = b2?.length ?? 0;
  final l3 = b3?.length ?? 0;
  final l4 = b4?.length ?? 0;
  final totalBytes = l0 + l1 + l2 + l3 + l4;
  final payloadWords = (totalBytes + 3) >>> 2;
  final packWordOffset = _headerWords + spirvWc;
  final out = Uint8List((packWordOffset + _textTargets + payloadWords) << 2);

  write32LE(out, 8, mask);
  write32LE(out, 12, spirvWc);
  if (spirv != null) {
    for (var i = 0; i < spirvWc; i++) {
      write32LE(out, _headerBytes + (i << 2), spirv[i]);
    }
  } else if (spirvBytes != null) {
    out.setRange(_headerBytes, _headerBytes + spirvBytes.length, spirvBytes);
  }

  final packBase = packWordOffset << 2;
  write32LE(out, packBase + 0, l0);
  write32LE(out, packBase + 4, l1);
  write32LE(out, packBase + 8, l2);
  write32LE(out, packBase + 12, l3);
  write32LE(out, packBase + 16, l4);

  var off = packBase + _textTargets * 4;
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
    off += l3;
  }
  if (b4 != null) {
    out.setRange(off, off + l4, b4);
  }

  final hash = (Xxh64Hasher(ShaderTable.sourceResourceKind)..update(out, 8, out.length)).digest();
  write32LE(out, 0, hash.lo);
  write32LE(out, 4, hash.hi);
  return out;
}
