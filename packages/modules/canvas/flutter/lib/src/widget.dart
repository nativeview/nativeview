/// Standalone Flutter [NvCanvas] widget rendering flat `nv.res.draw_list` bytes directly via
/// [NvDrawListPainter] with zero NativeView scene or controller dependency.
library;

import 'dart:typed_data';

import 'package:flutter/widgets.dart';

import 'draw_list_painter.dart';

/// Standalone 2D vector canvas widget rendering flat `nv.res.draw_list` bytes.
final class NvCanvas extends StatelessWidget {
  const NvCanvas({
    required this.drawList,
    this.borderRadius = 0.0,
    super.key,
  });

  /// Flat `nv.res.draw_list` little-endian `u32`-word bytes.
  final Uint8List? drawList;

  /// Optional clip corner radius.
  final double borderRadius;

  @override
  Widget build(BuildContext context) => CustomPaint(
        painter: _NvCanvasCustomPainter(
          drawList: drawList,
          borderRadius: borderRadius,
        ),
        size: Size.infinite,
      );
}

final class _NvCanvasCustomPainter extends CustomPainter {
  _NvCanvasCustomPainter({
    required this.drawList,
    required this.borderRadius,
  });

  static final NvDrawListPainter _shared = NvDrawListPainter();

  final Uint8List? drawList;
  final double borderRadius;

  @override
  void paint(Canvas canvas, Size size) {
    final bytes = drawList;
    if (bytes == null || bytes.isEmpty) return;
    _shared.paint(canvas, Offset.zero & size, bytes, borderRadius: borderRadius);
  }

  @override
  bool shouldRepaint(_NvCanvasCustomPainter oldDelegate) =>
      !identical(oldDelegate.drawList, drawList) || oldDelegate.borderRadius != borderRadius;
}
