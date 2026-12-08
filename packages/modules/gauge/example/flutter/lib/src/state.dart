/// Immutable state, style presets, range presets, and tint presets for the web-safe Flutter
/// gauge showcase matching `packages/modules/gauge/example/src/state.rs`.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_gauge_flutter/nativeview_gauge_flutter.dart';

int _rgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Distinct warm gold inherited text color applied on the stage root so [GaugeTintPreset.inherited]
/// (`tint == null`) visibly inherits ancestor `Typography.color`.
final int gaugeInheritedTextColorRgba = _rgba(250, 204, 21);

/// All 4 [NvGaugeStyle] variants selectable in the showcase toolbar.
enum GaugeStyleOption {
  circular(
    NvGaugeStyle.circular,
    'Circular',
    'style-btn-circular',
    'Open circular progress ring with centered value text inheriting ancestor typography color.',
  ),
  circularCapacity(
    NvGaugeStyle.circularCapacity,
    'CircularCapacity',
    'style-btn-circular-capacity',
    'Closed circular capacity ring emphasizing filled proportion of total capacity.',
  ),
  linear(
    NvGaugeStyle.linear,
    'Linear',
    'style-btn-linear',
    'Horizontal rounded linear bar displaying current normalized position within bounds.',
  ),
  linearCapacity(
    NvGaugeStyle.linearCapacity,
    'LinearCapacity',
    'style-btn-linear-capacity',
    'Horizontal linear capacity meter emphasizing filled capacity across the full domain.',
  );

  const GaugeStyleOption(this.wireValue, this.label, this.keyName, this.subtitle);

  final int wireValue;
  final String label;
  final String keyName;
  final String subtitle;

  bool get isCircular => isCircularGaugeStyle(wireValue);
}

/// Discrete fill percentage steps (`0%`–`100%`).
enum GaugeStep {
  p0(0, '0%', 'step-btn-0'),
  p25(25, '25%', 'step-btn-25'),
  p50(50, '50%', 'step-btn-50'),
  p75(75, '75%', 'step-btn-75'),
  p100(100, '100%', 'step-btn-100');

  const GaugeStep(this.percent, this.label, this.keyName);

  final int percent;
  final String label;
  final String keyName;

  double get fraction => percent / 100.0;

  GaugeStep get next => switch (this) {
        GaugeStep.p0 => GaugeStep.p25,
        GaugeStep.p25 => GaugeStep.p50,
        GaugeStep.p50 => GaugeStep.p75,
        GaugeStep.p75 => GaugeStep.p100,
        GaugeStep.p100 => GaugeStep.p0,
      };
}

/// Numeric domain presets exercising standard `0..100` and signed thermal `-20..120` °C bounds.
enum GaugeRangePreset {
  percent(0.0, 100.0, '0..100 (%)', 'System Load', 'range-btn-percent'),
  thermal(-20.0, 120.0, '-20..120 (°C)', 'Core Temperature', 'range-btn-thermal');

  const GaugeRangePreset(this.min, this.max, this.label, this.metricLabel, this.keyName);

  final double min;
  final double max;
  final String label;
  final String metricLabel;
  final String keyName;

  double valueFor(GaugeStep step) => min + (max - min) * step.fraction;

  String formatValue(GaugeStep step) {
    final rounded = valueFor(step).round();
    return switch (this) {
      GaugeRangePreset.percent => '$rounded%',
      GaugeRangePreset.thermal => '$rounded°C',
    };
  }
}

/// Tint presets selectable in the showcase toolbar (`Inherited` omits `tint`).
enum GaugeTintPreset {
  ocean('Ocean', 'tint-btn-ocean', Color(0xFF38BDF8)),
  emerald('Emerald', 'tint-btn-emerald', Color(0xFF10B981)),
  amber('Amber', 'tint-btn-amber', Color(0xFFF97316)),
  inherited('Inherited', 'tint-btn-inherited', Color(0xFFFACC15));

  const GaugeTintPreset(this.label, this.keyName, this.swatchColor);

  final String label;
  final String keyName;
  final Color swatchColor;

  int? get packedRgba => switch (this) {
        GaugeTintPreset.ocean => _rgba(56, 189, 248),
        GaugeTintPreset.emerald => _rgba(16, 185, 129),
        GaugeTintPreset.amber => _rgba(249, 115, 22),
        GaugeTintPreset.inherited => null,
      };
}

/// Immutable configuration driving the Flutter gauge showcase stage.
final class GaugeShowcaseConfig {
  const GaugeShowcaseConfig({
    this.style = GaugeStyleOption.circular,
    this.step = GaugeStep.p50,
    this.range = GaugeRangePreset.percent,
    this.tint = GaugeTintPreset.ocean,
  });

  static const Size defaultStageSize = Size(640, 220);

  final GaugeStyleOption style;
  final GaugeStep step;
  final GaugeRangePreset range;
  final GaugeTintPreset tint;

  double get value => range.valueFor(step);
  double get min => range.min;
  double get max => range.max;
  String get valueText => range.formatValue(step);
  String get metricLabel => range.metricLabel;
  double get normalizedFraction => normalizeGaugeFraction(value, min, max);

  GaugeShowcaseConfig copyWith({
    GaugeStyleOption? style,
    GaugeStep? step,
    GaugeRangePreset? range,
    GaugeTintPreset? tint,
  }) =>
      GaugeShowcaseConfig(
        style: style ?? this.style,
        step: step ?? this.step,
        range: range ?? this.range,
        tint: tint ?? this.tint,
      );

  @override
  bool operator ==(Object other) =>
      other is GaugeShowcaseConfig &&
      other.style == style &&
      other.step == step &&
      other.range == range &&
      other.tint == tint;

  @override
  int get hashCode => Object.hash(style, step, range, tint);
}
