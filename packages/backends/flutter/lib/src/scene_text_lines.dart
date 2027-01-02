/// Lines of text with a thickness or an offset of their own.
library;

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/painting.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_style.dart';
import 'scene_text_keys.dart';

/// Draws the [NvRunKey.ownLines] of [runs] for [painter], which is laid out and painted at
/// [origin]: those [behind] its glyphs before it paints, a strike-through after. A line over the
/// background of its run lies over the glyphs too, because [painter] paints both. Like
/// [nvParagraphPainter], only the runs of [layer] (`null` = the unshifted ones).
void nvPaintRunLines(Canvas canvas, TextPainter painter, List<NvRunKey> runs, Offset origin,
    {required double devicePixelRatio, required bool behind, int? layer}) {
  List<ui.LineMetrics>? metrics;
  var start = 0;
  for (var i = 0; i < runs.length; i++) {
    final run = runs[i];
    final end = start + run.text.length;
    final shown = layer == null ? run.baselineShift == 0 : i == layer;
    if (shown && !run.hidden && run.ownLines) {
      metrics ??= painter.computeLineMetrics();
      for (final box in painter.getBoxesForSelection(TextSelection(baseOffset: start, extentOffset: end))) {
        if (box.right <= box.left) continue;
        final middle = (box.top + box.bottom) / 2;
        final line = metrics.firstWhere((m) => middle <= m.baseline + m.descent, orElse: () => metrics!.last);
        for (final kind in const [NvTextDecoration.underline, NvTextDecoration.overline, NvTextDecoration.lineThrough]) {
          if (run.decoration & kind == 0) continue;
          final under = kind != NvTextDecoration.lineThrough && (run.background >>> 24) == 0;
          if (under != behind) continue;
          _paintLine(canvas, run, kind, origin.dx + box.left, origin.dx + box.right, origin.dy + line.baseline,
              line.ascent, devicePixelRatio > 0 ? 1 / devicePixelRatio : 1);
        }
      }
    }
    start = end;
  }
}

void _paintLine(Canvas canvas, NvRunKey run, int kind, double left, double right, double baseline, double ascent,
    double pixel) {
  final rgba = run.decorationColor ?? run.color;
  if ((rgba >>> 24) == 0) return;
  // The proportions Skia takes for a font without metrics of its own.
  final automatic = math.max(pixel, run.size / 18);
  final own = run.decorationThickness;
  final thick = own == null ? automatic : math.max(pixel, own);
  final style = run.decorationStyle;
  final pitch = own == null ? math.max(1.5, thick * 1.4) : thick + 1;
  final wave = math.max(1.5, thick * 1.25);
  final half = thick / 2 +
      switch (style) {
        NvTextDecorationStyle.double => pitch / 2,
        NvTextDecorationStyle.wavy => wave / 2,
        _ => 0.0,
      };
  final y = baseline +
      switch (kind) {
        NvTextDecoration.underline => (run.underlineOffset ?? run.size / 9) + half,
        // A thicker overline grows away from the text, a thicker line-through both ways.
        NvTextDecoration.overline => automatic - ascent - half,
        _ => run.size * -6 / 21 + automatic / 2,
      };
  final paint = Paint()..color = nvColor(rgba);
  void rule(double center) {
    final top = ((center - thick / 2) / pixel).roundToDouble() * pixel;
    final height = math.max(1, (thick / pixel).round()) * pixel;
    canvas.drawRect(Rect.fromLTRB(left, top, right, top + height), paint);
  }

  void dashes(double on, double off) {
    for (var x = left; x < right; x += on + off) {
      canvas.drawRect(Rect.fromLTRB(x, y - thick / 2, math.min(x + on, right), y + thick / 2), paint);
    }
  }

  switch (style) {
    case NvTextDecorationStyle.double:
      rule(y - pitch / 2);
      rule(y + pitch / 2);
    case NvTextDecorationStyle.dotted:
      dashes(thick, thick * 1.6);
    case NvTextDecorationStyle.dashed:
      dashes(thick * 4, thick * 2);
    case NvTextDecorationStyle.wavy:
      final path = Path()..moveTo(left, y);
      final step = math.max(3.0, thick * 2.5);
      var sign = 1.0;
      for (var x = left; x < right; sign = -sign) {
        final next = math.min(x + step, right);
        path.quadraticBezierTo((x + next) / 2, y + sign * wave, next, y);
        x = next;
      }
      canvas.drawPath(
          path,
          paint
            ..style = PaintingStyle.stroke
            ..strokeWidth = thick);
    default:
      rule(y);
  }
}
