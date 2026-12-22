/// Zero-copy validator and decoder for `nv.res.mask_image` (`Visual.maskImage`),
/// `MaskMode` (`Alpha | Luminance`), and `BlendMode` (`0..=16`), shared by Flutter and Dart hosts.
library;

import 'dart:typed_data';

import '../codec/utf8.dart';
import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_tables.generated.dart';

/// Returns `true` when `raw` is a valid `BlendMode` discriminant (`0..=16`).
bool isValidNvBlendMode(int raw) => raw >= 0 && raw <= nvOverrideMixBlendModeMax;

/// Zero-copy view over a validated `nv.res.mask_image` payload.
final class NvMaskImageView {
  NvMaskImageView._({
    required this.tag,
    required this.mode,
    required this.angleDeg,
    required this.cx,
    required this.cy,
    required this.rx,
    required this.ry,
    required this.startAngleRad,
    required this.stopCount,
    required ByteData? stopsData,
    required int stopsByteOffset,
    required this.uri,
  })  : _stopsData = stopsData,
        _stopsByteOffset = stopsByteOffset;

  final int tag;
  final int mode;
  final double angleDeg;
  final double cx;
  final double cy;
  final double rx;
  final double ry;
  final double startAngleRad;
  final int stopCount;
  final ByteData? _stopsData;
  final int _stopsByteOffset;
  final String? uri;

  bool get isLuminance => mode == nvMaskModeLuminance;

  /// Zero-copy stop offset read (`0 <= index < stopCount`).
  double stopOffset(int index) {
    final d = _stopsData;
    if (d == null || index < 0 || index >= stopCount) return 0.0;
    return d.getFloat32(_stopsByteOffset + index * 8, Endian.little);
  }

  /// Zero-copy stop packed RGBA read (`0 <= index < stopCount`).
  int stopColor(int index) {
    final d = _stopsData;
    if (d == null || index < 0 || index >= stopCount) return 0;
    return d.getUint32(_stopsByteOffset + index * 8 + 4, Endian.little);
  }

  /// Validates and decodes an `nv.res.mask_image` byte slice (`null` when malformed).
  static NvMaskImageView? decode(Uint8List bytes) {
    if ((bytes.lengthInBytes & 3) != 0 || bytes.lengthInBytes < 4) return null;
    final data = ByteData.sublistView(bytes);
    final words = bytes.lengthInBytes >>> 2;
    final hdr = data.getUint32(0, Endian.little);
    if ((hdr & nvMaskImageReservedMask) != 0) return null;
    final mode = (hdr & nvMaskImageModeMask) >>> nvMaskImageModeShift;
    if (mode > nvMaskModeMax) return null;
    final tag = hdr & nvMaskImageTagMask;

    switch (tag) {
      case nvMaskImageTagLinear:
        if (words < nvMaskImageLinearHdrWords) return null;
        final angle = data.getFloat32(4, Endian.little);
        final count = data.getUint32(8, Endian.little);
        if (!angle.isFinite) return null;
        if (!_validateStops(data, words, nvMaskImageLinearHdrWords, count)) return null;
        return NvMaskImageView._(
          tag: tag,
          mode: mode,
          angleDeg: angle,
          cx: 0.5,
          cy: 0.5,
          rx: 1.0,
          ry: 1.0,
          startAngleRad: 0.0,
          stopCount: count,
          stopsData: data,
          stopsByteOffset: nvMaskImageLinearHdrWords * 4,
          uri: null,
        );

      case nvMaskImageTagRadial:
        if (words < nvMaskImageRadialHdrWords) return null;
        final cx = data.getFloat32(4, Endian.little);
        final cy = data.getFloat32(8, Endian.little);
        final rx = data.getFloat32(12, Endian.little);
        final ry = data.getFloat32(16, Endian.little);
        final count = data.getUint32(20, Endian.little);
        if (!cx.isFinite || !cy.isFinite || !rx.isFinite || !ry.isFinite) return null;
        if (rx < 0.0 || ry < 0.0) return null;
        if (!_validateStops(data, words, nvMaskImageRadialHdrWords, count)) return null;
        return NvMaskImageView._(
          tag: tag,
          mode: mode,
          angleDeg: 180.0,
          cx: cx,
          cy: cy,
          rx: rx,
          ry: ry,
          startAngleRad: 0.0,
          stopCount: count,
          stopsData: data,
          stopsByteOffset: nvMaskImageRadialHdrWords * 4,
          uri: null,
        );

      case nvMaskImageTagConic:
        if (words < nvMaskImageConicHdrWords) return null;
        final cx = data.getFloat32(4, Endian.little);
        final cy = data.getFloat32(8, Endian.little);
        final startRad = data.getFloat32(12, Endian.little);
        final count = data.getUint32(16, Endian.little);
        if (!cx.isFinite || !cy.isFinite || !startRad.isFinite) return null;
        if (!_validateStops(data, words, nvMaskImageConicHdrWords, count)) return null;
        return NvMaskImageView._(
          tag: tag,
          mode: mode,
          angleDeg: 180.0,
          cx: cx,
          cy: cy,
          rx: 1.0,
          ry: 1.0,
          startAngleRad: startRad,
          stopCount: count,
          stopsData: data,
          stopsByteOffset: nvMaskImageConicHdrWords * 4,
          uri: null,
        );

      case nvMaskImageTagImage:
        if (words < nvMaskImageImageHdrWords) return null;
        final byteLen = data.getUint32(4, Endian.little);
        if (byteLen <= 0 || byteLen > nvMaskImageMaxUriBytes) return null;
        final uriWords = (byteLen + 3) >>> 2;
        if (words != nvMaskImageImageHdrWords + uriWords) return null;
        final base = nvMaskImageImageHdrWords * 4;
        for (var pad = byteLen; pad < uriWords * 4; pad++) {
          if (bytes[base + pad] != 0) return null;
        }
        final raw = Uint8List.sublistView(bytes, base, base + byteLen);
        if (!_isValidMaskUri(raw)) return null;
        final uri = decodeUtf8PreserveBom(raw);
        return NvMaskImageView._(
          tag: tag,
          mode: mode,
          angleDeg: 180.0,
          cx: 0.5,
          cy: 0.5,
          rx: 1.0,
          ry: 1.0,
          startAngleRad: 0.0,
          stopCount: 0,
          stopsData: null,
          stopsByteOffset: 0,
          uri: uri,
        );

      default:
        return null;
    }
  }

  static bool _validateStops(ByteData data, int totalWords, int hdrW, int count) {
    if (count < nvMaskImageMinStops || count > nvMaskImageMaxStops) return false;
    if (totalWords != hdrW + count * 2) return false;
    var prev = 0.0;
    for (var i = 0; i < count; i++) {
      final off = data.getFloat32((hdrW + i * 2) * 4, Endian.little);
      if (!off.isFinite || off < 0.0 || off > 1.0 || off < prev) return false;
      prev = off;
    }
    return true;
  }

  static bool _startsWithAsciiCI(Uint8List raw, int start, String prefix) {
    if (raw.length - start < prefix.length) return false;
    for (var i = 0; i < prefix.length; i++) {
      var a = raw[start + i];
      if (a >= 0x41 && a <= 0x5A) a += 0x20;
      if (a != prefix.codeUnitAt(i)) return false;
    }
    return true;
  }

  static bool _startsWithUtf8BomOrWs(Uint8List raw, int off) {
    final rem = raw.length - off;
    if (rem >= 3 && raw[off] == 0xEF && raw[off + 1] == 0xBB && raw[off + 2] == 0xBF) return true;
    if (rem >= 2 && raw[off] == 0xC2 && (raw[off + 1] == 0x85 || raw[off + 1] == 0xA0)) return true;
    if (rem >= 3 && raw[off] == 0xE1 && raw[off + 1] == 0x9A && raw[off + 2] == 0x80) return true;
    if (rem >= 3 && raw[off] == 0xE2 && raw[off + 1] == 0x80) {
      final b2 = raw[off + 2];
      if ((b2 >= 0x80 && b2 <= 0x8A) || b2 == 0xA8 || b2 == 0xA9 || b2 == 0xAF) return true;
    }
    if (rem >= 3 && raw[off] == 0xE2 && raw[off + 1] == 0x81 && raw[off + 2] == 0x9F) return true;
    if (rem >= 3 && raw[off] == 0xE3 && raw[off + 1] == 0x80 && raw[off + 2] == 0x80) return true;
    return false;
  }

  static bool _isValidMaskUri(Uint8List raw) {
    if (raw.isEmpty || raw.length > nvMaskImageMaxUriBytes) return false;
    if (!isValidUtf8(raw)) return false;
    if (raw.length >= 3 && raw[0] == 0xEF && raw[1] == 0xBB && raw[2] == 0xBF) return false;
    for (var i = 0; i < raw.length; i++) {
      final ch = raw[i];
      if (ch < 0x20 || ch == 0x7F || ch == 0x29 || ch == 0x22 || ch == 0x27 || ch == 0x5C) {
        return false;
      }
      if (ch == 0x3C && i + 1 < raw.length && raw[i + 1] == 0x2F) return false;
    }
    var trim = 0;
    while (trim < raw.length && raw[trim] == 0x20) {
      trim++;
    }
    if (trim == raw.length || _startsWithUtf8BomOrWs(raw, trim)) return false;
    if (_startsWithAsciiCI(raw, trim, 'javascript:') || _startsWithAsciiCI(raw, trim, 'vbscript:')) {
      return false;
    }
    if (_startsWithAsciiCI(raw, trim, 'data:')) {
      var mime = trim + 5;
      while (mime < raw.length && raw[mime] == 0x20) {
        mime++;
      }
      if (_startsWithAsciiCI(raw, mime, 'text/html') || _startsWithAsciiCI(raw, mime, 'application/xhtml')) {
        return false;
      }
    }
    return true;
  }
}

/// Resource kind key of `nv.res.mask_image` (`MaskImageRes::KIND`).
const nvMaskImageKind = VisualTable.maskImageResourceKind;
