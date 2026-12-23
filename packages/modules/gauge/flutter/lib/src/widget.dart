/// Standalone Flutter [NvGauge] widget rendering circular ring and linear bar gauges
/// directly via [GaugeCanvasPainter] with zero NativeView scene or controller dependency.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_gauge_dart/nativeview_gauge_dart.dart';

import 'canvas_painter.dart';

/// Standalone circular or linear bounded gauge widget.
final class NvGauge extends StatelessWidget {
  const NvGauge({
    required this.value,
    this.min = 0.0,
    this.max = 1.0,
    this.style = NvGaugeStyle.circular,
    this.label = '',
    this.valueText = '',
    this.tint,
    this.textColor,
    this.borderRadius = 0.0,
    super.key,
  });

  /// Current reading within `[min, max]`.
  final double value;

  /// Lower bound (defaults to `0.0`).
  final double min;

  /// Upper bound (defaults to `1.0`).
  final double max;

  /// Presentation style (`NvGaugeStyle.circular`, `circularCapacity`, `linear`, `linearCapacity`).
  final int style;

  /// Accessibility label for the metric.
  final String label;

  /// Optional formatted reading centered inside circular gauges and exposed to semantics.
  final String valueText;

  /// Optional fill tint overriding the inherited text color.
  final Color? tint;

  /// Optional text & fallback foreground color (defaults to `DefaultTextStyle.of(context).style.color`).
  final Color? textColor;

  /// Optional clip corner radius.
  final double borderRadius;

  /// Normalized reading in `[0.0, 1.0]`.
  double get normalizedFraction => normalizeGaugeFraction(value, min, max);

  @override
  Widget build(BuildContext context) {
    final resolvedText = textColor ?? DefaultTextStyle.of(context).style.color ?? const Color(0xFF000000);
    final resolvedFg = tint ?? resolvedText;
    final circular = isCircularGaugeStyle(style);
    final fraction = normalizedFraction;

    Widget child = CustomPaint(
      painter: _NvGaugeCustomPainter(
        fraction: fraction,
        circular: circular,
        foregroundColor: resolvedFg,
        textColor: resolvedText,
        valueText: valueText,
        borderRadius: borderRadius,
      ),
      size: Size.infinite,
    );

    if (label.isNotEmpty || valueText.isNotEmpty) {
      child = Semantics(
        label: label.isNotEmpty ? label : null,
        value: valueText.isNotEmpty ? valueText : null,
        child: child,
      );
    }

    return child;
  }
}

final class _NvGaugeCustomPainter extends CustomPainter {
  _NvGaugeCustomPainter({
    required this.fraction,
    required this.circular,
    required this.foregroundColor,
    required this.textColor,
    required this.valueText,
    required this.borderRadius,
  });

  static final GaugeCanvasPainter _shared = GaugeCanvasPainter();

  final double fraction;
  final bool circular;
  final Color foregroundColor;
  final Color textColor;
  final String valueText;
  final double borderRadius;

  @override
  void paint(Canvas canvas, Size size) {
    _shared.paint(
      canvas: canvas,
      rect: Offset.zero & size,
      fraction: fraction,
      circular: circular,
      foregroundColor: foregroundColor,
      textColor: textColor,
      valueText: valueText,
      borderRadius: borderRadius,
    );
  }

  @override
  bool shouldRepaint(_NvGaugeCustomPainter oldDelegate) =>
      oldDelegate.fraction != fraction ||
      oldDelegate.circular != circular ||
      oldDelegate.foregroundColor != foregroundColor ||
      oldDelegate.textColor != textColor ||
      oldDelegate.valueText != valueText ||
      oldDelegate.borderRadius != borderRadius;
}
