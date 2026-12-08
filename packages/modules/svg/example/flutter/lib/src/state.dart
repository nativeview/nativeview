/// Showcase state, tint presets, zoom presets, container fit modes, and picture metrics for
/// `nativeview_svg_flutter`.
library;

import 'dart:math' as math;
import 'dart:ui' show Color, Rect, Size;

/// Packs RGBA channels into NativeView little-endian `r | g << 8 | b << 16 | a << 24`.
int packRgba(int r, int g, int b, [int a = 255]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Distinct inherited text color applied on the root node so [ShowcaseTint.inherited]
/// (`SvgTable.tint = null`) resolves `currentColor` visibly from `TypographyTable.color`.
final int inheritedTextColorRgba = packRgba(250, 204, 21);

/// Interactive vector SVG scenes selectable in the showcase toolbar.
enum ShowcaseScene {
  iconsTint(
    'Icons & Tint',
    'scene-icons',
    'Layered icons combining currentColor fills/strokes (full & translucent) with fixed accents.',
    false,
  ),
  bezierFillRules(
    'Bezier & FillRules',
    'scene-bezier',
    'EvenOdd hollow ring vs NonZero filled ring, CubicTo & QuadTo ribbons, and all stroke caps/joins.',
    false,
  ),
  transformsClip(
    'Transforms & Clip',
    'scene-transforms',
    '2D-rotated geometric compass diamonds, diagonal lattice, and an EvenOdd circular aperture mask.',
    false,
  ),
  rtlMirroring(
    'RTL Mirroring',
    'scene-rtl',
    'Left-weighted directional chevron verifying live mirror_directional horizontal flipping under RTL.',
    true,
  );

  const ShowcaseScene(this.label, this.keyName, this.subtitle, this.defaultMirrorDirectional);

  final String label;
  final String keyName;
  final String subtitle;
  final bool defaultMirrorDirectional;
}

/// Tint presets selectable in the showcase toolbar (`inherited` sets `SvgTable.tint = null`).
enum ShowcaseTint {
  ocean('Ocean', 'tint-ocean', (56, 189, 248), Color(0xFF38BDF8)),
  sunset('Sunset', 'tint-sunset', (249, 115, 22), Color(0xFFF97316)),
  forest('Forest', 'tint-forest', (16, 185, 129), Color(0xFF10B981)),
  inherited('Inherited', 'tint-inherited', null, Color(0xFFFACC15));

  const ShowcaseTint(this.label, this.keyName, this._rgb, this.swatchColor);

  final String label;
  final String keyName;
  final (int, int, int)? _rgb;
  final Color swatchColor;

  int? get packedRgba {
    final c = _rgb;
    return c == null ? null : packRgba(c.$1, c.$2, c.$3);
  }
}

/// Supported zoom presets adjusting the `viewBox` framing.
enum ShowcaseZoom {
  compact(75, '75%', 'zoom-75'),
  normal(100, '100%', 'zoom-100'),
  enlarged(125, '125%', 'zoom-125');

  const ShowcaseZoom(this.percent, this.label, this.keyName);

  final int percent;
  final String label;
  final String keyName;

  double get scale => percent / 100.0;
}

/// Container fit modes demonstrating `viewBox` `xMidYMid meet` across aspect ratios.
enum ShowcaseFitMode {
  wide('Wide (16:7)', 'fit-wide'),
  square('Square (1:1)', 'fit-square'),
  compact('Letterbox (3:1)', 'fit-compact');

  const ShowcaseFitMode(this.label, this.keyName);

  final String label;
  final String keyName;

  Rect svgRect(Size stageSize) {
    final pad = math.min(12.0, math.min(stageSize.width, stageSize.height) * 0.25);
    final availW = math.max(1.0, stageSize.width - pad * 2.0);
    final availH = math.max(1.0, stageSize.height - pad * 2.0);
    switch (this) {
      case ShowcaseFitMode.wide:
        return Rect.fromLTWH(pad, pad, availW, availH);
      case ShowcaseFitMode.square:
        final side = math.min(availW, availH);
        return Rect.fromLTWH(
          (stageSize.width - side) * 0.5,
          (stageSize.height - side) * 0.5,
          side,
          side,
        );
      case ShowcaseFitMode.compact:
        final targetH = math.min(availH, availW / 3.0);
        return Rect.fromLTWH(
          pad,
          (stageSize.height - targetH) * 0.5,
          availW,
          targetH,
        );
    }
  }
}

/// Summary metrics extracted from an encoded flat-word `nv.res.svg_picture`.
final class PictureMetrics {
  const PictureMetrics({
    required this.shapeCount,
    required this.opCount,
    required this.byteCount,
    required this.hasCurrentColor,
  });

  final int shapeCount;
  final int opCount;
  final int byteCount;
  final bool hasCurrentColor;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is PictureMetrics &&
          shapeCount == other.shapeCount &&
          opCount == other.opCount &&
          byteCount == other.byteCount &&
          hasCurrentColor == other.hasCurrentColor;

  @override
  int get hashCode => Object.hash(shapeCount, opCount, byteCount, hasCurrentColor);
}

/// Immutable SVG showcase configuration.
final class SvgShowcaseConfig {
  const SvgShowcaseConfig({
    this.scene = ShowcaseScene.iconsTint,
    this.tint = ShowcaseTint.ocean,
    this.isRtl = false,
    this.mirrorDirectional = false,
    this.zoom = ShowcaseZoom.normal,
    this.fitMode = ShowcaseFitMode.wide,
  });

  static const Size defaultStageSize = Size(640.0, 280.0);

  final ShowcaseScene scene;
  final ShowcaseTint tint;
  final bool isRtl;
  final bool mirrorDirectional;
  final ShowcaseZoom zoom;
  final ShowcaseFitMode fitMode;

  SvgShowcaseConfig copyWith({
    ShowcaseScene? scene,
    ShowcaseTint? tint,
    bool? isRtl,
    bool? mirrorDirectional,
    ShowcaseZoom? zoom,
    ShowcaseFitMode? fitMode,
  }) =>
      SvgShowcaseConfig(
        scene: scene ?? this.scene,
        tint: tint ?? this.tint,
        isRtl: isRtl ?? this.isRtl,
        mirrorDirectional: mirrorDirectional ?? this.mirrorDirectional,
        zoom: zoom ?? this.zoom,
        fitMode: fitMode ?? this.fitMode,
      );

  SvgShowcaseConfig selectScene(ShowcaseScene next) => copyWith(
        scene: next,
        mirrorDirectional: next.defaultMirrorDirectional,
      );

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is SvgShowcaseConfig &&
          scene == other.scene &&
          tint == other.tint &&
          isRtl == other.isRtl &&
          mirrorDirectional == other.mirrorDirectional &&
          zoom == other.zoom &&
          fitMode == other.fitMode;

  @override
  int get hashCode =>
      Object.hash(scene, tint, isRtl, mirrorDirectional, zoom, fitMode);
}
