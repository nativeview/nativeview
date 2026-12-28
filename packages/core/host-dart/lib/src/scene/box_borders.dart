/// Zero-copy validator/decoder and resolver for `nv.res.box_borders` (`Visual.boxBorders`),
/// shared by Flutter and Dart host runtimes.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_tables.generated.dart';
import 'box_shape.dart' show NvBoxShapeResolver;
import 'resources.dart' show nvEmitContinuousRRect;

/// Default Tailwind v4 focus ring color (`rgba(59, 130, 246, 128)`).
const int nvDefaultRingColorRgba = 0x80F6823B;
const List<double> _gl5Nodes = <double>[0.04691008, 0.23076534, 0.5, 0.76923466, 0.95308992];
const List<double> _gl5Weights = <double>[0.11846344, 0.23931434, 0.28444444, 0.23931434, 0.11846344];

/// Custom visual dash geometry carried optionally in the trailing 3 words of `nv.res.box_borders`.
final class NvDashPattern {
  const NvDashPattern({
    required this.on,
    required this.off,
    this.cap = nvStrokeCapButt,
    this.align = nvDashAlignRaw,
  });

  final double on;
  final double off;
  final int cap;
  final int align;

  @override
  bool operator ==(Object other) =>
      other is NvDashPattern && on == other.on && off == other.off && cap == other.cap && align == other.align;

  @override
  int get hashCode => Object.hash(on, off, cap, align);
}

/// Path-level dash intervals and endcap resolved for a stroke thickness and contour perimeter.
final class NvResolvedDash {
  const NvResolvedDash({required this.on, required this.off, required this.cap});

  final double on;
  final double off;
  final int cap;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedDash && on == other.on && off == other.off && cap == other.cap;

  @override
  int get hashCode => Object.hash(on, off, cap);
}

/// Resolved border properties of one physical edge (`Top=0, Right=1, Bottom=2, Left=3`).
final class NvResolvedSideBorder {
  const NvResolvedSideBorder({required this.width, required this.color, required this.style});

  final double width;
  final int color;
  final int style;

  bool get isVisible => width > 0.0 && style != NvBorderStyle.none && ((color >>> 24) & 0xFF) > 0;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedSideBorder && width == other.width && color == other.color && style == other.style;

  @override
  int get hashCode => Object.hash(width, color, style);
}

/// Resolved layout-neutral focus/accent ring parameters (`width > 0`).
final class NvResolvedRing {
  const NvResolvedRing({
    required this.width,
    required this.color,
    required this.offsetWidth,
    required this.offsetColor,
    required this.inset,
  });

  final double width;
  final int color;
  final double offsetWidth;
  final int offsetColor;
  final bool inset;

  bool get isVisible => width > 0.0 && ((color >>> 24) & 0xFF) > 0;

  double get outsetExtent {
    if (inset || !width.isFinite || width <= 0.0) return 0.0;
    final off = (offsetWidth.isFinite && offsetWidth > 0.0) ? offsetWidth : 0.0;
    final total = off + width;
    return (total.isFinite && total > 0.0) ? total : 0.0;
  }

  @override
  bool operator ==(Object other) =>
      other is NvResolvedRing &&
      width == other.width &&
      color == other.color &&
      offsetWidth == other.offsetWidth &&
      offsetColor == other.offsetColor &&
      inset == other.inset;

  @override
  int get hashCode => Object.hash(width, color, offsetWidth, offsetColor, inset);
}

/// Fully resolved physical per-side borders (`Top, Right, Bottom, Left`), optional focus ring,
/// and optional custom dash pattern.
final class NvResolvedBoxBorders {
  const NvResolvedBoxBorders({
    required this.top,
    required this.right,
    required this.bottom,
    required this.left,
    required this.ring,
    this.dash,
  });

  final NvResolvedSideBorder top;
  final NvResolvedSideBorder right;
  final NvResolvedSideBorder bottom;
  final NvResolvedSideBorder left;
  final NvResolvedRing? ring;
  final NvDashPattern? dash;

  bool get isUniformBorder => right == top && bottom == top && left == top;
  bool get hasVisibleBorder => top.isVisible || right.isVisible || bottom.isVisible || left.isVisible;
  bool get hasVisibleRing => ring?.isVisible ?? false;

  /// Effective uniform border width (logical px), treating `none` as `0.0`; minimum side width when non-uniform.
  double get uniformWidth {
    double eff(NvResolvedSideBorder s) =>
        s.style == NvBorderStyle.none ? 0.0 : (s.width.isFinite && s.width > 0.0 ? s.width : 0.0);
    return math.min(math.min(eff(top), eff(right)), math.min(eff(bottom), eff(left)));
  }

  /// Minimum border/outline width (`1.5px`) required to render twin lines for `double`.
  static const double doubleBorderMinWidth = nvBorderDoubleMinWidthTenths * 0.1;

  /// Returns `[onPx, offPx]` dash intervals for `dashed`/`dotted`, else `null`.
  /// `dotted` uses `[0.01, 2*w]` with round caps so dots keep a full `w` gap.
  static List<double>? dashPattern(int borderStyle, double strokeWidth) {
    final w = strokeWidth > 1.0 ? strokeWidth : 1.0;
    if (borderStyle == NvBorderStyle.dashed) return <double>[3.0 * w, 2.0 * w];
    if (borderStyle == NvBorderStyle.dotted) return <double>[0.01, 2.0 * w];
    return null;
  }

  /// Resolves a border style and optional custom [NvDashPattern] into path-level intervals with
  /// even closed-perimeter scaling and round/square endcap compensation preserving
  /// `pathOn + pathOff == vOn + vOff`. Matches Rust `nativeview_engine::resolve_dash_pattern`.
  static NvResolvedDash? resolveDashPattern(
    int borderStyle,
    double strokeWidth,
    double perimeterPx, [
    NvDashPattern? pattern,
  ]) {
    if (!strokeWidth.isFinite || strokeWidth <= 0.0) return null;
    if (borderStyle != NvBorderStyle.dashed && borderStyle != NvBorderStyle.dotted) return null;
    double clean(double v) => v.isFinite && v > 0.0 ? v : 0.0;
    double vOn, vOff;
    final int cap, align;
    if (pattern != null) {
      vOn = clean(pattern.on);
      vOff = clean(pattern.off);
      cap = (pattern.cap >= 0 && pattern.cap <= nvStrokeCapMax) ? pattern.cap : nvStrokeCapButt;
      align = (pattern.align >= 0 && pattern.align <= nvDashAlignMax) ? pattern.align : nvDashAlignRaw;
    } else if (borderStyle == NvBorderStyle.dashed) {
      vOn = math.max(strokeWidth * 3.0, 3.0);
      vOff = math.max(strokeWidth * 2.0, 2.0);
      cap = nvStrokeCapButt;
      align = nvDashAlignRaw;
    } else {
      final step = math.max(strokeWidth * 2.0, 2.0);
      vOn = strokeWidth;
      vOff = math.max(step - strokeWidth, strokeWidth);
      cap = nvStrokeCapRound;
      align = nvDashAlignRaw;
    }
    if (vOff <= 0.0) return null;
    final rawPeriod = vOn + vOff;
    if (!rawPeriod.isFinite || rawPeriod <= 0.0) return null;

    if (align == nvDashAlignEven && perimeterPx.isFinite && perimeterPx > 0.0) {
      final count = math.max(1.0, (perimeterPx / rawPeriod).roundToDouble());
      if (count.isFinite && count > 0.0) {
        final targetPeriod = perimeterPx / count;
        if (targetPeriod.isFinite && targetPeriod > 0.0) {
          final scale = targetPeriod / rawPeriod;
          vOn *= scale;
          vOff *= scale;
        }
      }
    }
    final period = vOn + vOff;
    if (!period.isFinite || period <= 0.0) return null;
    final double on, off;
    if (cap == nvStrokeCapButt) {
      on = vOn;
      off = vOff;
    } else {
      on = math.max(vOn - strokeWidth, 0.0);
      off = math.max(period - on, 0.0);
    }
    if (!on.isFinite || !off.isFinite || off <= 0.0) return null;
    return NvResolvedDash(on: on, off: off, cap: cap);
  }

  /// Exact perimeter of a rounded rectangle `(w × h)` with uniform radius `r` and circular or G2
  /// continuous corners (single-sourced via [nvEmitContinuousRRect]).
  static double rrectPerimeter(
    double w,
    double h,
    double r, {
    bool continuous = false,
    NvBoxShapeResolver? resolver,
  }) {
    if (!w.isFinite || !h.isFinite || w <= 0.0 || h <= 0.0) return 0.0;
    final maxP = math.min(0.5 * w, 0.5 * h);
    final cr = (r.isFinite && r > 0.0) ? math.min(r, maxP) : 0.0;
    if (cr <= 0.0) return 2.0 * (w + h);
    final circ = 2.0 * (w + h) - (8.0 - 2.0 * math.pi) * cr;
    if (!continuous) return circ;
    var sx = 0.0, sy = 0.0, cx = 0.0, cy = 0.0, total = 0.0;
    var open = false;
    nvEmitContinuousRRect(
      0.0, 0.0, w, h, cr,
      resolver: resolver,
      moveTo: (x, y) { sx = cx = x; sy = cy = y; open = true; },
      lineTo: (x, y) {
        final dx = x - cx, dy = y - cy;
        total += math.sqrt(dx * dx + dy * dy);
        cx = x; cy = y;
      },
      cubicTo: (c1x, c1y, c2x, c2y, x, y) {
        total += _cubicArcLength(cx, cy, c1x, c1y, c2x, c2y, x, y);
        cx = x; cy = y;
      },
      close: () {
        if (open) {
          final dx = sx - cx, dy = sy - cy;
          total += math.sqrt(dx * dx + dy * dy);
          cx = sx; cy = sy; open = false;
        }
      },
    );
    return total > 0.0 ? total : circ;
  }

  static double _cubicArcLength(
    double p0x, double p0y, double p1x, double p1y, double p2x, double p2y, double p3x, double p3y,
  ) {
    final ax = p1x - p0x, ay = p1y - p0y;
    final bx = p2x - p1x, by = p2y - p1y;
    final cx = p3x - p2x, cy = p3y - p2y;
    var sum = 0.0;
    for (var i = 0; i < 5; i++) {
      final t = _gl5Nodes[i], mt = 1.0 - t;
      final dx = 3.0 * mt * mt * ax + 6.0 * mt * t * bx + 3.0 * t * t * cx;
      final dy = 3.0 * mt * mt * ay + 6.0 * mt * t * by + 3.0 * t * t * cy;
      sum += _gl5Weights[i] * math.sqrt(dx * dx + dy * dy);
    }
    return sum;
  }
}

/// Zero-copy view over a validated `nv.res.box_borders` payload.
final class NvBoxBordersView {
  NvBoxBordersView._(this._data, this.flags, this._sidesWord, this._ringWord, this._dashWord);

  final ByteData _data;
  final int flags;
  final int _sidesWord;
  final int _ringWord;
  final int _dashWord;

  bool get hasSides => _sidesWord >= 0;
  bool get hasRing => _ringWord >= 0;
  bool get hasDash => _dashWord >= 0;
  bool get logicalInline => (flags & nvBoxBordersFlagLogicalInline) != 0;
  int get sideWidthMask => (flags >>> nvBoxBordersSideWidthShift) & 0x0F;
  int get sideColorMask => (flags >>> nvBoxBordersSideColorShift) & 0x0F;
  int get sideStyleMask => (flags >>> nvBoxBordersSideStyleShift) & 0x0F;
  int get ringFlags => flags & nvBoxBordersRingAnyMask;
  bool get ringInset => (flags & nvBoxBordersFlagRingInset) != 0;

  double sideWidth(int slot) => hasSides ? _data.getFloat32((_sidesWord + slot) * 4, Endian.little) : 0.0;
  int sideColor(int slot) => hasSides ? _data.getUint32((_sidesWord + 4 + slot) * 4, Endian.little) : 0;
  int sideStyle(int slot) =>
      (flags >>> (nvBoxBordersStyleBitsShift + slot * nvBoxBordersStyleBitsPerSide)) & nvBoxBordersStyleMask;

  double get ringWidth => hasRing ? _data.getFloat32(_ringWord * 4, Endian.little) : 0.0;
  int get ringColor => hasRing ? _data.getUint32((_ringWord + 1) * 4, Endian.little) : 0;
  double get ringOffsetWidth => hasRing ? _data.getFloat32((_ringWord + 2) * 4, Endian.little) : 0.0;
  int get ringOffsetColor => hasRing ? _data.getUint32((_ringWord + 3) * 4, Endian.little) : 0;

  NvDashPattern? get dash {
    if (!hasDash) return null;
    final meta = _data.getUint32((_dashWord + 2) * 4, Endian.little);
    return NvDashPattern(
      on: _data.getFloat32(_dashWord * 4, Endian.little),
      off: _data.getFloat32((_dashWord + 1) * 4, Endian.little),
      cap: meta & nvBoxBordersDashCapMask,
      align: (meta >>> nvBoxBordersDashAlignShift) & nvBoxBordersDashAlignMask,
    );
  }

  /// Validates and wraps [bytes] in a zero-copy view; `null` when malformed.
  static NvBoxBordersView? tryDecode(Uint8List bytes) {
    if ((bytes.length & 3) != 0 || bytes.length < nvBoxBordersHeaderWords * 4) return null;
    final data = ByteData.sublistView(bytes);
    final words = bytes.length ~/ 4;
    final flags = data.getUint32(0, Endian.little);
    final hasSides = (flags & nvBoxBordersAnySideMask) != 0;
    final hasRing = (flags & nvBoxBordersRingAnyMask) != 0;
    final hasSem = (flags & nvBoxBordersFlagHasSemanticSlots) != 0;
    if ((flags & nvBoxBordersFlagRingInset) != 0 && (flags & nvBoxBordersFlagRingInsetSet) == 0) {
      return null;
    }
    if ((flags & nvBoxBordersFlagLogicalInline) != 0 && !hasSides) return null;

    final ss = (flags >>> nvBoxBordersSideStyleShift) & 0x0F;
    for (var i = 0; i < 4; i++) {
      final st = (flags >>> (nvBoxBordersStyleBitsShift + i * nvBoxBordersStyleBitsPerSide)) &
          nvBoxBordersStyleMask;
      if ((ss & (1 << i)) != 0) {
        if (st > nvBoxBordersBorderStyleMax) return null;
      } else if (st != 0) {
        return null;
      }
    }

    final baseWords = nvBoxBordersHeaderWords +
        (hasSides ? nvBoxBordersSidesWords : 0) +
        (hasRing ? nvBoxBordersRingWords : 0) +
        (hasSem ? nvBoxBordersSemanticWords : 0);
    final hasDash = words == baseWords + nvBoxBordersDashWords;
    if ((words != baseWords && !hasDash) || words > nvBoxBordersMaxWords) return null;
    if (!hasSides && !hasRing && !hasDash) return null;

    const negZero = 0x80000000;
    final sw = (flags >>> nvBoxBordersSideWidthShift) & 0x0F;
    final sc = (flags >>> nvBoxBordersSideColorShift) & 0x0F;
    var cursor = nvBoxBordersHeaderWords;
    var sidesWord = -1;
    var ringWord = -1;
    var dashWord = -1;

    if (hasSides) {
      sidesWord = cursor;
      for (var i = 0; i < 4; i++) {
        final rawW = data.getUint32((cursor + i) * 4, Endian.little);
        if ((sw & (1 << i)) != 0) {
          if (rawW == negZero) return null;
          final w = data.getFloat32((cursor + i) * 4, Endian.little);
          if (!w.isFinite || w < 0.0) return null;
        } else if (rawW != 0) {
          return null;
        }
        final rawC = data.getUint32((cursor + 4 + i) * 4, Endian.little);
        if ((sc & (1 << i)) == 0 && rawC != 0) return null;
      }
      cursor += nvBoxBordersSidesWords;
    }

    if (hasRing) {
      ringWord = cursor;
      final rawRw = data.getUint32(cursor * 4, Endian.little);
      if ((flags & nvBoxBordersFlagRingWidth) != 0) {
        if (rawRw == negZero) return null;
        final rw = data.getFloat32(cursor * 4, Endian.little);
        if (!rw.isFinite || rw < 0.0) return null;
      } else if (rawRw != 0) {
        return null;
      }
      if ((flags & nvBoxBordersFlagRingColor) == 0 &&
          data.getUint32((cursor + 1) * 4, Endian.little) != 0) {
        return null;
      }
      final rawOw = data.getUint32((cursor + 2) * 4, Endian.little);
      if ((flags & nvBoxBordersFlagRingOffsetWidth) != 0) {
        if (rawOw == negZero) return null;
        final ow = data.getFloat32((cursor + 2) * 4, Endian.little);
        if (!ow.isFinite || ow < 0.0) return null;
      } else if (rawOw != 0) {
        return null;
      }
      if ((flags & nvBoxBordersFlagRingOffsetColor) == 0 &&
          data.getUint32((cursor + 3) * 4, Endian.little) != 0) {
        return null;
      }
      cursor += nvBoxBordersRingWords;
    }

    if (hasSem) {
      final s0 = data.getUint32(cursor * 4, Endian.little);
      final s1 = data.getUint32((cursor + 1) * 4, Endian.little);
      final s2 = data.getUint32((cursor + 2) * 4, Endian.little);
      final slots = <int>[
        s0 & 0xFFFF, (s0 >>> 16) & 0xFFFF,
        s1 & 0xFFFF, (s1 >>> 16) & 0xFFFF,
        s2 & 0xFFFF, (s2 >>> 16) & 0xFFFF,
      ];
      final present = <bool>[
        (sc & 1) != 0, (sc & 2) != 0, (sc & 4) != 0, (sc & 8) != 0,
        (flags & nvBoxBordersFlagRingColor) != 0,
        (flags & nvBoxBordersFlagRingOffsetColor) != 0,
      ];
      var anyBound = false;
      for (var i = 0; i < 6; i++) {
        final raw = slots[i];
        if (raw == nvSemanticSlotNoneRaw) continue;
        if (!present[i]) return null;
        if ((raw & nvSemanticSlotRoleMask) >= nvSemanticColorCount) return null;
        if ((raw & nvSemanticSlotAlphaFlag) == 0 && (raw >>> 8) != 0) return null;
        anyBound = true;
      }
      if (!anyBound) return null;
      cursor += nvBoxBordersSemanticWords;
    }

    if (hasDash) {
      dashWord = cursor;
      final rawOn = data.getUint32(cursor * 4, Endian.little);
      final rawOff = data.getUint32((cursor + 1) * 4, Endian.little);
      final meta = data.getUint32((cursor + 2) * 4, Endian.little);
      if (rawOn == negZero || rawOff == negZero) return null;
      final on = data.getFloat32(cursor * 4, Endian.little);
      final off = data.getFloat32((cursor + 1) * 4, Endian.little);
      if (!on.isFinite || on < 0.0 || !off.isFinite || off < 0.0) return null;
      final period = on + off;
      if (!period.isFinite || period <= 0.0) return null;
      const usedMask = nvBoxBordersDashCapMask | (nvBoxBordersDashAlignMask << nvBoxBordersDashAlignShift);
      if ((meta & ~usedMask) != 0) return null;
      final cap = meta & nvBoxBordersDashCapMask;
      final align = (meta >>> nvBoxBordersDashAlignShift) & nvBoxBordersDashAlignMask;
      if (cap > nvStrokeCapMax || align > nvDashAlignMax) return null;
    }

    return NvBoxBordersView._(data, flags, sidesWord, ringWord, dashWord);
  }

  static double _cleanNonNeg(double v) => (v.isFinite && v > 0.0) ? v : 0.0;

  /// Resolves physical per-side borders and optional focus ring against scalar `Visual` defaults.
  static NvResolvedBoxBorders resolve({
    required double baseWidth,
    required int baseColor,
    required int baseStyle,
    NvBoxBordersView? borders,
    bool isRtl = false,
  }) {
    final effBaseStyle = (baseStyle >= 0 && baseStyle <= nvBoxBordersBorderStyleMax)
        ? baseStyle
        : NvBorderStyle.solid;
    final rawBase = _cleanNonNeg(baseWidth);
    final effBaseW = effBaseStyle == NvBorderStyle.none ? 0.0 : rawBase;
    final def = NvResolvedSideBorder(width: effBaseW, color: baseColor, style: effBaseStyle);
    if (borders == null) {
      return NvResolvedBoxBorders(top: def, right: def, bottom: def, left: def, ring: null);
    }

    NvResolvedSideBorder resolveSide(int phys) {
      if (!borders.hasSides) return def;
      final slot = (borders.logicalInline && isRtl)
          ? (phys == 1 ? 3 : (phys == 3 ? 1 : phys))
          : phys;
      final bit = 1 << slot;
      final st = (borders.sideStyleMask & bit) != 0 ? borders.sideStyle(slot) : effBaseStyle;
      final w = st == NvBorderStyle.none
          ? 0.0
          : ((borders.sideWidthMask & bit) != 0 ? _cleanNonNeg(borders.sideWidth(slot)) : rawBase);
      final c = (borders.sideColorMask & bit) != 0 ? borders.sideColor(slot) : baseColor;
      return NvResolvedSideBorder(width: w, color: c, style: st);
    }

    NvResolvedRing? ring;
    if ((borders.ringFlags & nvBoxBordersFlagRingWidth) != 0 &&
        borders.ringWidth.isFinite &&
        borders.ringWidth > 0.0) {
      ring = NvResolvedRing(
        width: borders.ringWidth,
        color: (borders.ringFlags & nvBoxBordersFlagRingColor) != 0
            ? borders.ringColor
            : nvDefaultRingColorRgba,
        offsetWidth: (borders.ringFlags & nvBoxBordersFlagRingOffsetWidth) != 0
            ? _cleanNonNeg(borders.ringOffsetWidth)
            : 0.0,
        offsetColor: (borders.ringFlags & nvBoxBordersFlagRingOffsetColor) != 0
            ? borders.ringOffsetColor
            : 0,
        inset: (borders.ringFlags & nvBoxBordersFlagRingInsetSet) != 0 && borders.ringInset,
      );
    }

    return NvResolvedBoxBorders(
      top: resolveSide(0),
      right: resolveSide(1),
      bottom: resolveSide(2),
      left: resolveSide(3),
      ring: ring,
      dash: borders.dash,
    );
  }
}
