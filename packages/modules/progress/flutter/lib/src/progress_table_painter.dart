/// Opt-in [NveTablePainter] for `nve.progress` ([ProgressTable]) painting rounded determinate,
/// indeterminate, and timer-interval progress bars matching `nve-progress-skia`.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_progress_dart/nve_progress_dart.dart';

/// `nve.progress` (`packages/modules/progress`): paints a rounded track + filled bar (or centered
/// indeterminate capsule) using generated [ProgressTable] field specs.
final class NveProgressTablePainter implements NveTablePainter {
  NveProgressTablePainter({int Function()? nowEpochSeconds}) : _nowEpochSeconds = nowEpochSeconds;

  /// Creates a painter pinned to [epochSeconds] for deterministic tests and snapshots.
  NveProgressTablePainter.fixedNow(int epochSeconds) : _nowEpochSeconds = (() => epochSeconds);

  final int Function()? _nowEpochSeconds;
  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => ProgressTable.key;

  BigInt _currentEpochS() {
    final fn = _nowEpochSeconds;
    if (fn != null) {
      return BigInt.from(fn());
    }
    return BigInt.from(DateTime.now().millisecondsSinceEpoch ~/ 1000);
  }

  static int _inheritedTextColor(SceneReader s, int index) {
    final typo = s.findTable(TypographyTable.key);
    final row = s.inheritedRowOf(typo, index, TypographyTable.color);
    return row >= 0 ? typo!.color(row, TypographyTable.color).packed : nveDefaultTextColor;
  }

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final fg = table.optColor(row, ProgressTable.tint) ?? Rgba(_inheritedTextColor(ctx.tree.s, index));
    final fgColor = nveColor(fg.packed);
    final bgAlpha = math.max(24, (fg.a * 51 + 127) ~/ 255);
    final bgColor = Color.fromARGB(bgAlpha, fg.r, fg.g, fg.b);

    final barH = rect.height <= 12.0 ? rect.height : 8.0;
    final top = rect.top + (rect.height - barH) * 0.5;
    final capR = barH * 0.5;
    final track = RRect.fromRectAndRadius(
      Rect.fromLTWH(rect.left, top, rect.width, barH),
      Radius.circular(capR),
    );

    final frac = computeProgressFraction(
      value: table.f32(row, ProgressTable.value),
      total: table.f32(row, ProgressTable.total),
      indeterminate: table.boolean(row, ProgressTable.indeterminate),
      countsDown: table.boolean(row, ProgressTable.countsDown),
      timerStartS: signedI64BigInt(table.i64Bits(row, ProgressTable.timerStartS)),
      timerEndS: signedI64BigInt(table.i64Bits(row, ProgressTable.timerEndS)),
      nowEpochS: _currentEpochS(),
    );

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }

      _fill.color = bgColor;
      canvas.drawRRect(track, _fill);

      final (double segX, double segW)? segment = switch (frac) {
        final f? when f > 0.0 => (rect.left, rect.width * f),
        _? => null,
        null => (rect.left + rect.width * 0.325, rect.width * 0.35),
      };
      if (segment != null) {
        canvas.save();
        try {
          canvas.clipRRect(track);
          _fill.color = fgColor;
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(segment.$1, top, segment.$2, barH),
              Radius.circular(capR),
            ),
            _fill,
          );
        } finally {
          canvas.restore();
        }
      }
    } finally {
      canvas.restore();
    }
  }
}
