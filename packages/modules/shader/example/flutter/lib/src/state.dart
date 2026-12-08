/// Pure showcase state, preset metadata, curated palettes, and canonical uniform encoding
/// matching `packages/modules/shader/example/src/state.rs`.
library;

import 'dart:typed_data';
import 'dart:ui' show Color;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';

/// All 5 built-in `NvShaderPreset` modes exercised by the Flutter showcase.
enum ShowcasePreset {
  meshGradient(NvShaderPreset.meshGradient, 'Mesh', 'Mesh Gradient', 'preset-mesh'),
  auroraGlow(NvShaderPreset.auroraGlow, 'Aurora', 'Aurora Glow', 'preset-aurora'),
  rippleWave(NvShaderPreset.rippleWave, 'Ripple', 'Ripple Wave', 'preset-ripple'),
  noiseGrain(NvShaderPreset.noiseGrain, 'Grain', 'Noise Grain', 'preset-grain'),
  chromaticGlass(NvShaderPreset.chromaticGlass, 'Glass', 'Chromatic Glass', 'preset-glass');

  const ShowcasePreset(this.wireValue, this.label, this.fullName, this.keyName);

  final int wireValue;
  final String label;
  final String fullName;
  final String keyName;

  ShowcasePreset get next =>
      ShowcasePreset.values[(index + 1) % ShowcasePreset.values.length];
}

/// Curated 4-color palettes bound to shader uniforms matching the Rust showcase.
enum ShowcasePalette {
  oceanic(
    'Oceanic',
    'palette-oceanic',
    (14, 165, 233),
    (99, 102, 241),
    (236, 72, 153),
    (15, 23, 42),
    (11, 17, 32),
  ),
  sunset(
    'Sunset',
    'palette-sunset',
    (249, 115, 22),
    (239, 68, 68),
    (168, 85, 247),
    (30, 27, 75),
    (24, 15, 34),
  ),
  emerald(
    'Emerald',
    'palette-emerald',
    (16, 185, 129),
    (6, 182, 212),
    (132, 204, 22),
    (6, 78, 59),
    (5, 26, 22),
  );

  const ShowcasePalette(
    this.label,
    this.keyName,
    this.colorA,
    this.colorB,
    this.colorC,
    this.colorD,
    this.background,
  );

  final String label;
  final String keyName;
  final (int, int, int) colorA;
  final (int, int, int) colorB;
  final (int, int, int) colorC;
  final (int, int, int) colorD;
  final (int, int, int) background;

  ShowcasePalette get next =>
      ShowcasePalette.values[(index + 1) % ShowcasePalette.values.length];

  List<Color> get swatches => <Color>[
        Color.fromARGB(255, colorA.$1, colorA.$2, colorA.$3),
        Color.fromARGB(255, colorB.$1, colorB.$2, colorB.$3),
        Color.fromARGB(255, colorC.$1, colorC.$2, colorC.$3),
      ];
}

/// Corner curve options matching `VisualTable.cornerCurve` (`NvCornerCurve`).
enum ShowcaseCornerCurve {
  circular('Circular', 'curve-circular', NvCornerCurve.circular),
  continuous('Continuous', 'curve-continuous', NvCornerCurve.continuous);

  const ShowcaseCornerCurve(this.label, this.keyName, this.wireValue);

  final String label;
  final String keyName;
  final int wireValue;

  bool get isContinuous => this == ShowcaseCornerCurve.continuous;
}

/// Formatted uniform entry for the live readout panel.
final class UniformReadoutItem {
  const UniformReadoutItem({required this.name, required this.value});

  final String name;
  final String value;
}

/// Immutable shader showcase configuration.
final class ShaderShowcaseConfig {
  const ShaderShowcaseConfig({
    this.preset = ShowcasePreset.meshGradient,
    this.palette = ShowcasePalette.oceanic,
    this.timeS = 0.75,
    this.animate = false,
    this.paused = false,
    this.clipToBounds = true,
    this.cornerCurve = ShowcaseCornerCurve.continuous,
    this.cornerRadius = 24.0,
    this.intensity = 1.0,
  });

  static const double referenceWidth = 560.0;
  static const double referenceHeight = 280.0;

  final ShowcasePreset preset;
  final ShowcasePalette palette;
  final double timeS;
  final bool animate;
  final bool paused;
  final bool clipToBounds;
  final ShowcaseCornerCurve cornerCurve;
  final double cornerRadius;
  final double intensity;

  double get sanitizedTimeS => sanitizeShaderF32(timeS);

  double get sanitizedIntensity {
    if (!intensity.isFinite) {
      return 1.0;
    }
    return intensity.clamp(0.0, 2.0).toDouble();
  }

  int get shaderFlags {
    var flags = 0;
    if (animate) flags |= NvShaderFlags.animate;
    if (paused) flags |= NvShaderFlags.paused;
    if (clipToBounds) flags |= NvShaderFlags.clipToBounds;
    return flags;
  }

  bool get isRunning => NvShaderFlags.isRunning(shaderFlags);

  ShaderShowcaseConfig stepTime([double delta = 0.25]) {
    final next = sanitizedTimeS + sanitizeShaderF32(delta);
    return copyWith(timeS: (next * 100.0).round() / 100.0);
  }

  ShaderShowcaseConfig resetTime() => copyWith(timeS: 0.0);

  ShaderShowcaseConfig toggleAnimate() {
    final nextAnimate = !animate;
    return copyWith(
      animate: nextAnimate,
      paused: nextAnimate ? paused : false,
    );
  }

  ShaderShowcaseConfig togglePause() => copyWith(paused: !paused);

  /// Typed uniform map matching the Rust showcase uniform names and palettes.
  Map<String, NvShaderUniformValue> buildUniformMap() {
    final a = palette.colorA;
    final b = palette.colorB;
    final c = palette.colorC;
    final d = palette.colorD;
    final bg = palette.background;
    final inten = sanitizedIntensity;

    return switch (preset) {
      ShowcasePreset.meshGradient => <String, NvShaderUniformValue>{
          'uColorA': NvShaderColor.rgba(a.$1, a.$2, a.$3),
          'uColorB': NvShaderColor.rgba(b.$1, b.$2, b.$3),
          'uColorC': NvShaderColor.rgba(c.$1, c.$2, c.$3),
          'uColorD': NvShaderColor.rgba(d.$1, d.$2, d.$3),
          'uSpeed': const NvShaderFloat(1.0),
        },
      ShowcasePreset.auroraGlow => <String, NvShaderUniformValue>{
          'uPrimary': NvShaderColor.rgba(a.$1, a.$2, a.$3),
          'uSecondary': NvShaderColor.rgba(c.$1, c.$2, c.$3),
          'uBackground': NvShaderColor.rgba(bg.$1, bg.$2, bg.$3),
          'uIntensity': NvShaderFloat(inten),
          'uSpeed': const NvShaderFloat(1.1),
        },
      ShowcasePreset.rippleWave => <String, NvShaderUniformValue>{
          'uColorA': NvShaderColor.rgba(a.$1, a.$2, a.$3),
          'uColorB': NvShaderColor.rgba(d.$1, d.$2, d.$3),
          'uAmplitude': NvShaderFloat(0.65 * inten),
          'uFrequency': const NvShaderFloat(18.0),
          'uSpeed': const NvShaderFloat(2.4),
        },
      ShowcasePreset.noiseGrain => <String, NvShaderUniformValue>{
          'uTint': NvShaderColor.rgba(b.$1, b.$2, b.$3),
          'uBackground': NvShaderColor.rgba(bg.$1, bg.$2, bg.$3),
          'uAmount': NvShaderFloat((0.45 * inten).clamp(0.0, 1.0)),
          'uScale': const NvShaderFloat(32.0),
        },
      ShowcasePreset.chromaticGlass => <String, NvShaderUniformValue>{
          'uTint': NvShaderColor.rgba(a.$1, a.$2, a.$3),
          'uDispersion': NvShaderFloat(0.25 * inten),
          'uIntensity': NvShaderFloat(inten.clamp(0.0, 1.0)),
          'uSpeed': const NvShaderFloat(1.0),
        },
    };
  }

  /// Encodes [buildUniformMap] into canonical `nv.res.shader_uniforms` wire bytes.
  Uint8List encodeUniformBytes() {
    final bytes = encodeShaderUniforms(buildUniformMap());
    if (bytes == null) {
      throw StateError('Failed to encode showcase shader uniforms');
    }
    return bytes;
  }

  /// Human-readable list of active uniform names and values.
  List<UniformReadoutItem> get uniformReadout {
    final map = buildUniformMap();
    return <UniformReadoutItem>[
      for (final entry in map.entries)
        UniformReadoutItem(
          name: entry.key,
          value: _formatUniform(entry.value),
        ),
    ];
  }

  static String _formatUniform(NvShaderUniformValue value) => switch (value) {
        NvShaderFloat(:final value) => value.toStringAsFixed(2),
        NvShaderVec2(:final x, :final y) =>
          '(${x.toStringAsFixed(2)}, ${y.toStringAsFixed(2)})',
        NvShaderVec3(:final x, :final y, :final z) =>
          '(${x.toStringAsFixed(2)}, ${y.toStringAsFixed(2)}, ${z.toStringAsFixed(2)})',
        NvShaderVec4(:final x, :final y, :final z, :final w) =>
          '(${x.toStringAsFixed(2)}, ${y.toStringAsFixed(2)}, ${z.toStringAsFixed(2)}, ${w.toStringAsFixed(2)})',
        NvShaderColor(:final r, :final g, :final b) =>
          '#${r.toRadixString(16).padLeft(2, '0').toUpperCase()}'
              '${g.toRadixString(16).padLeft(2, '0').toUpperCase()}'
              '${b.toRadixString(16).padLeft(2, '0').toUpperCase()}',
        NvShaderInt(:final value) => '$value',
      };

  ShaderShowcaseConfig copyWith({
    ShowcasePreset? preset,
    ShowcasePalette? palette,
    double? timeS,
    bool? animate,
    bool? paused,
    bool? clipToBounds,
    ShowcaseCornerCurve? cornerCurve,
    double? cornerRadius,
    double? intensity,
  }) =>
      ShaderShowcaseConfig(
        preset: preset ?? this.preset,
        palette: palette ?? this.palette,
        timeS: timeS ?? this.timeS,
        animate: animate ?? this.animate,
        paused: paused ?? this.paused,
        clipToBounds: clipToBounds ?? this.clipToBounds,
        cornerCurve: cornerCurve ?? this.cornerCurve,
        cornerRadius: cornerRadius ?? this.cornerRadius,
        intensity: intensity ?? this.intensity,
      );

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is ShaderShowcaseConfig &&
          preset == other.preset &&
          palette == other.palette &&
          timeS == other.timeS &&
          animate == other.animate &&
          paused == other.paused &&
          clipToBounds == other.clipToBounds &&
          cornerCurve == other.cornerCurve &&
          cornerRadius == other.cornerRadius &&
          intensity == other.intensity;

  @override
  int get hashCode => Object.hash(
        preset,
        palette,
        timeS,
        animate,
        paused,
        clipToBounds,
        cornerCurve,
        cornerRadius,
        intensity,
      );
}
