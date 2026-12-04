/// Opt-in [NvTablePainter] for `nv.gauge` ([GaugeTable]) painting circular ring and linear bar
/// gauges on Flutter's [Canvas] matching `nativeview-gauge-skia`.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_gauge_dart/nativeview_gauge_dart.dart';

/// `nv.gauge` (`packages/modules/gauge`): paints circular (`drawCircle` + `drawArc` + optional
/// centered `valueText`) and linear rounded bar gauges using generated [GaugeTable] specs.
final class NvGaugeTablePainter extends NvTablePainter {
  NvGaugeTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..isAntiAlias = true;

  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotResolved = false;
  int _typoSlot = -1;

  @override
  Key64 get tableKey => GaugeTable.key;

  TableReader? _typographyTable(SceneReader s) {
    if (!_slotResolved || _resolvedEpoch != s.sceneEpoch || _resolvedLayoutHash != s.tableLayoutHash) {
      _resolvedEpoch = s.sceneEpoch;
      _resolvedLayoutHash = s.tableLayoutHash;
      _slotResolved = true;
      _typoSlot = s.findTable(TypographyTable.key)?.slot ?? -1;
    }
    return _typoSlot >= 0 ? s.tableAtSlot(_typoSlot) : null;
  }

  int _inheritedTextColor(SceneReader s, int index) {
    final typo = _typographyTable(s);
    final row = s.inheritedRowOf(typo, index, TypographyTable.color);
    return row >= 0 ? typo!.color(row, TypographyTable.color).packed : nvDefaultTextColor;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final s = ctx.tree.s;
    final frac = normalizeGaugeFraction(
      table.f32(row, GaugeTable.value),
      table.f32(row, GaugeTable.min),
      table.f32(row, GaugeTable.max),
    );
    int? cachedInherited;
    int inheritedColor() => cachedInherited ??= _inheritedTextColor(s, index);

    final fg = table.optColor(row, GaugeTable.tint) ?? Rgba(inheritedColor());
    final fgColor = nvColor(fg.packed);
    final trackAlpha = math.max(24, (fg.a * 51 + 127) ~/ 255);
    final trackColor = Color.fromARGB(trackAlpha, fg.r, fg.g, fg.b);
    final style = table.enumValue(row, GaugeTable.style);

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }

      if (isCircularGaugeStyle(style)) {
        final diameter = math.min(rect.width, rect.height);
        final strokeW = math.min((diameter * 0.14).clamp(2.0, 12.0), diameter * 0.45);
        final ringR = (diameter - strokeW) * 0.5;
        if (ringR <= 0.0) {
          return;
        }
        final center = rect.center;
        _stroke
          ..strokeWidth = strokeW
          ..color = trackColor;
        canvas.drawCircle(center, ringR, _stroke);
        if (frac > 0.0) {
          _stroke.color = fgColor;
          canvas.drawArc(
            Rect.fromCircle(center: center, radius: ringR),
            -math.pi * 0.5,
            frac * math.pi * 2.0,
            false,
            _stroke,
          );
        }
        final vt = s.str(table, row, GaugeTable.valueText);
        if (vt.isNotEmpty) {
          final tp = TextPainter(
            text: TextSpan(
              text: vt,
              style: TextStyle(
                color: nvColor(inheritedColor()),
                fontSize: (diameter * 0.25).clamp(8.0, 28.0),
                fontWeight: FontWeight.w600,
              ),
            ),
            textDirection: TextDirection.ltr,
            maxLines: 1,
          );
          try {
            tp.layout(maxWidth: math.max(0.0, rect.width));
            tp.paint(
              canvas,
              Offset(center.dx - tp.width * 0.5, center.dy - tp.height * 0.5),
            );
          } finally {
            tp.dispose();
          }
        }
      } else {
        final barH = rect.height <= 12.0 ? rect.height : 8.0;
        final top = rect.top + (rect.height - barH) * 0.5;
        final capR = barH * 0.5;
        final trackRRect = RRect.fromRectAndRadius(
          Rect.fromLTWH(rect.left, top, rect.width, barH),
          Radius.circular(capR),
        );
        _fill.color = trackColor;
        canvas.drawRRect(trackRRect, _fill);

        if (frac > 0.0) {
          canvas.save();
          try {
            canvas.clipRRect(trackRRect);
            _fill.color = fgColor;
            canvas.drawRRect(
              RRect.fromRectAndRadius(
                Rect.fromLTWH(rect.left, top, rect.width * frac, barH),
                Radius.circular(capR),
              ),
              _fill,
            );
          } finally {
            canvas.restore();
          }
        }
      }
    } finally {
      canvas.restore();
    }
  }
}
