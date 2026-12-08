/// Showcase state, palettes, zoom presets, and draw-list summary metrics for
/// `nativeview_canvas_flutter`.
library;

import 'dart:ui' show Color, Size;

/// Packs RGBA channels into NativeView little-endian `r | g << 8 | b << 16 | a << 24`.
int packRgba(int r, int g, int b, [int a = 255]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Interactive vector scenes selectable in the showcase toolbar.
enum ShowcaseScene {
  primitives(
    'Primitives',
    'scene-primitives',
    'Shapes, stepped gradient bands, translucent alpha layers, rotated polyline, and spotlight clip.',
  ),
  telemetry(
    'Telemetry',
    'scene-telemetry',
    'Phase-animated 24-sample sparkline waveform with reference rails, peak highlight bar, and dots.',
  ),
  clipStack(
    'Clip Stack',
    'scene-clip-stack',
    'Nested concentric clipRect / restoreClip apertures verifying strict unwind and corner badges.',
  ),
  parity96(
    'Parity 96x96',
    'scene-parity',
    'Exact 12-op 96x96 cross-host parity fixture paired with a phase-driven companion bar chart.',
  );

  const ShowcaseScene(this.label, this.keyName, this.subtitle);

  final String label;
  final String keyName;
  final String subtitle;

  ShowcaseScene get next =>
      ShowcaseScene.values[(index + 1) % ShowcaseScene.values.length];
}

/// Resolved RGBA colors for one [ShowcasePalette].
final class PaletteColors {
  const PaletteColors({
    required this.backdrop,
    required this.surface,
    required this.grid,
    required this.primary,
    required this.secondary,
    required this.accent,
    required this.washBaseRgb,
    required this.gradientStart,
    required this.gradientEnd,
  });

  final int backdrop;
  final int surface;
  final int grid;
  final int primary;
  final int secondary;
  final int accent;
  final (int, int, int) washBaseRgb;
  final (int, int, int) gradientStart;
  final (int, int, int) gradientEnd;

  int wash(double opacity) {
    final clamped = opacity.isFinite ? opacity.clamp(0.05, 0.95).toDouble() : 0.35;
    final alpha = (clamped * 255.0).round();
    return packRgba(washBaseRgb.$1, washBaseRgb.$2, washBaseRgb.$3, alpha);
  }
}

/// Color palettes selectable in the showcase toolbar.
enum ShowcasePalette {
  ocean('Ocean', 'palette-ocean', Color(0xFF38BDF8)),
  sunset('Sunset', 'palette-sunset', Color(0xFFF97316)),
  forest('Forest', 'palette-forest', Color(0xFF10B981));

  const ShowcasePalette(this.label, this.keyName, this.swatchColor);

  final String label;
  final String keyName;
  final Color swatchColor;

  PaletteColors get colors {
    switch (this) {
      case ShowcasePalette.ocean:
        return PaletteColors(
          backdrop: packRgba(13, 21, 36),
          surface: packRgba(22, 34, 56),
          grid: packRgba(148, 163, 184, 56),
          primary: packRgba(56, 189, 248),
          secondary: packRgba(99, 102, 241),
          accent: packRgba(250, 204, 21),
          washBaseRgb: const (56, 189, 248),
          gradientStart: const (14, 165, 233),
          gradientEnd: const (99, 102, 241),
        );
      case ShowcasePalette.sunset:
        return PaletteColors(
          backdrop: packRgba(28, 15, 29),
          surface: packRgba(49, 23, 46),
          grid: packRgba(251, 146, 60, 56),
          primary: packRgba(249, 115, 22),
          secondary: packRgba(236, 72, 153),
          accent: packRgba(253, 224, 71),
          washBaseRgb: const (236, 72, 153),
          gradientStart: const (249, 115, 22),
          gradientEnd: const (219, 39, 119),
        );
      case ShowcasePalette.forest:
        return PaletteColors(
          backdrop: packRgba(11, 27, 23),
          surface: packRgba(19, 46, 38),
          grid: packRgba(110, 231, 183, 52),
          primary: packRgba(16, 185, 129),
          secondary: packRgba(45, 212, 191),
          accent: packRgba(163, 230, 53),
          washBaseRgb: const (16, 185, 129),
          gradientStart: const (16, 185, 129),
          gradientEnd: const (20, 184, 166),
        );
    }
  }
}

/// Supported zoom presets matching `packages/modules/canvas/example/src/state.rs`.
enum ShowcaseZoom {
  compact(75, '75%', 'zoom-75'),
  normal(100, '100%', 'zoom-100'),
  enlarged(125, '125%', 'zoom-125');

  const ShowcaseZoom(this.percent, this.label, this.keyName);

  final int percent;
  final String label;
  final String keyName;

  double get scale => percent / 100.0;

  ShowcaseZoom get next =>
      ShowcaseZoom.values[(index + 1) % ShowcaseZoom.values.length];
}

/// Summary metrics for an encoded flat-word `nv.res.draw_list` buffer.
final class DrawListMetrics {
  const DrawListMetrics({
    required this.opCount,
    required this.wordCount,
    required this.byteCount,
  });

  final int opCount;
  final int wordCount;
  final int byteCount;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is DrawListMetrics &&
          opCount == other.opCount &&
          wordCount == other.wordCount &&
          byteCount == other.byteCount;

  @override
  int get hashCode => Object.hash(opCount, wordCount, byteCount);
}

/// Immutable Canvas showcase configuration.
final class CanvasShowcaseConfig {
  const CanvasShowcaseConfig({
    this.scene = ShowcaseScene.primitives,
    this.palette = ShowcasePalette.ocean,
    this.clipEnabled = false,
    this.zoom = ShowcaseZoom.normal,
    this.washOpacity = 0.35,
    this.phaseStep = 0,
    this.animating = false,
  });

  static const Size defaultStageSize = Size(640.0, 280.0);

  final ShowcaseScene scene;
  final ShowcasePalette palette;
  final bool clipEnabled;
  final ShowcaseZoom zoom;
  final double washOpacity;
  final int phaseStep;
  final bool animating;

  double get clampedWashOpacity =>
      washOpacity.isFinite ? washOpacity.clamp(0.05, 0.95).toDouble() : 0.35;

  CanvasShowcaseConfig copyWith({
    ShowcaseScene? scene,
    ShowcasePalette? palette,
    bool? clipEnabled,
    ShowcaseZoom? zoom,
    double? washOpacity,
    int? phaseStep,
    bool? animating,
  }) =>
      CanvasShowcaseConfig(
        scene: scene ?? this.scene,
        palette: palette ?? this.palette,
        clipEnabled: clipEnabled ?? this.clipEnabled,
        zoom: zoom ?? this.zoom,
        washOpacity: washOpacity ?? this.washOpacity,
        phaseStep: phaseStep ?? this.phaseStep,
        animating: animating ?? this.animating,
      );

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is CanvasShowcaseConfig &&
          scene == other.scene &&
          palette == other.palette &&
          clipEnabled == other.clipEnabled &&
          zoom == other.zoom &&
          washOpacity == other.washOpacity &&
          phaseStep == other.phaseStep &&
          animating == other.animating;

  @override
  int get hashCode => Object.hash(
        scene,
        palette,
        clipEnabled,
        zoom,
        washOpacity,
        phaseStep,
        animating,
      );
}
