/// Standalone Flutter [NvChart] widget backed by [NvChartPainter] (shared with
/// [NvChartTablePainter]) with tap selection via [hitTestChart] and [Semantics].
library;

import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_charts_dart/nativeview_charts_dart.dart';

import 'painter.dart';

/// Standalone Flutter chart widget requiring zero `NvSceneTree` or `NvScenePainter`.
///
/// Renders all 10 [NvChartKind] visualizations using the shared [NvChartPainter], and dispatches
/// [onSelect] when the user taps any chart mark (bar, point, slice, tile, or cell).
class NvChart extends StatefulWidget {
  const NvChart({
    super.key,
    required this.spec,
    this.palette,
    this.selected,
    this.borderRadius = 0.0,
    this.title = '',
    this.ariaLabel = '',
    this.onSelect,
  });

  /// Creates an [NvChart] from flat binary `ChartSpec` (and optional `ChartPalette`) bytes.
  ///
  /// Malformed spec bytes decode to `null` and render empty cleanly without throwing.
  factory NvChart.fromBytes({
    Key? key,
    required Uint8List specBytes,
    Uint8List? paletteBytes,
    NvChartPalette? palette,
    NvChartSelection? selected,
    double borderRadius = 0.0,
    String title = '',
    String ariaLabel = '',
    ValueChanged<NvChartSelection>? onSelect,
  }) {
    final decodedSpec = specBytes.isEmpty ? null : NvChartSpecData.decode(specBytes);
    final decodedPalette = palette ??
        (paletteBytes != null && paletteBytes.isNotEmpty
            ? NvChartPalette.decode(paletteBytes)
            : null) ??
        NvChartPalette.defaultDark;
    return NvChart(
      key: key,
      spec: decodedSpec,
      palette: decodedPalette,
      selected: selected,
      borderRadius: borderRadius,
      title: title,
      ariaLabel: ariaLabel,
      onSelect: onSelect,
    );
  }

  final NvChartSpecData? spec;
  final NvChartPalette? palette;
  final NvChartSelection? selected;
  final double borderRadius;
  final String title;
  final String ariaLabel;
  final ValueChanged<NvChartSelection>? onSelect;

  String get resolvedAccessibilityLabel {
    if (ariaLabel.isNotEmpty) return ariaLabel;
    if (title.isNotEmpty) return title;
    final s = spec;
    return s == null ? 'chart' : '${s.kind.name} chart';
  }

  @override
  State<NvChart> createState() => _NvChartState();
}

class _NvChartState extends State<NvChart> {
  final NvChartPainter _painter = NvChartPainter();

  bool get _isInteractive => widget.onSelect != null && widget.spec != null;

  void _handleTapUp(TapUpDetails details, Size size) {
    final onSelect = widget.onSelect;
    final spec = widget.spec;
    if (onSelect == null || spec == null || !size.width.isFinite || !size.height.isFinite || size.width <= 0 || size.height <= 0) {
      return;
    }
    final hit = hitTestChart(
      spec,
      size.width,
      size.height,
      details.localPosition.dx,
      details.localPosition.dy,
    );
    if (hit != null) {
      onSelect(hit);
    }
  }

  @override
  Widget build(BuildContext context) {
    Widget child = LayoutBuilder(
      builder: (context, constraints) {
        final paint = CustomPaint(
          painter: _NvChartCustomPainter(
            painter: _painter,
            spec: widget.spec,
            palette: widget.palette ?? NvChartPalette.defaultDark,
            selected: widget.selected,
            borderRadius: widget.borderRadius,
          ),
          size: Size.infinite,
        );
        if (!_isInteractive) {
          return paint;
        }
        return GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTapUp: (details) {
            final ro = context.findRenderObject();
            final size = ro is RenderBox && ro.hasSize ? ro.size : constraints.biggest;
            _handleTapUp(details, size);
          },
          child: paint,
        );
      },
    );

    return Semantics(
      label: widget.resolvedAccessibilityLabel,
      child: child,
    );
  }
}

final class _NvChartCustomPainter extends CustomPainter {
  const _NvChartCustomPainter({
    required this.painter,
    required this.spec,
    required this.palette,
    required this.selected,
    required this.borderRadius,
  });

  final NvChartPainter painter;
  final NvChartSpecData? spec;
  final NvChartPalette palette;
  final NvChartSelection? selected;
  final double borderRadius;

  @override
  void paint(Canvas canvas, Size size) {
    final s = spec;
    if (s == null || size.width <= 0 || size.height <= 0) {
      return;
    }
    painter.paint(
      canvas,
      Offset.zero & size,
      s,
      palette,
      borderRadius: borderRadius,
      selected: selected,
    );
  }

  @override
  bool shouldRepaint(covariant _NvChartCustomPainter oldDelegate) {
    return !identical(oldDelegate.spec, spec) ||
        oldDelegate.palette != palette ||
        oldDelegate.selected != selected ||
        oldDelegate.borderRadius != borderRadius;
  }
}
