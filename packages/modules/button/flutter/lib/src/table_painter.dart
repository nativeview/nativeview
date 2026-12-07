/// Opt-in [NvTablePainter] canvas fallback for `nv.button` ([ButtonTable]): paints a native-style
/// rounded button (variant fill, border, disabled/loading opacity modulation, centered label or
/// three loading dots) when no live [NvButtonFlutterOverlay] widget is mounted, deferring when
/// the node owns visual fallback children.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_button_dart/nativeview_button_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'resolve.dart';

/// Paints `nv.button` rows onto Flutter's [Canvas] and provides fallback label semantics.
final class NvButtonTablePainter extends NvTablePainter {
  NvButtonTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;

  final Map<(String, int, double, int, String?, double, TextDirection), TextPainter> _cache =
      <(String, int, double, int, String?, double, TextDirection), TextPainter>{};
  final Set<(String, int, double, int, String?, double, TextDirection)> _used =
      <(String, int, double, int, String?, double, TextDirection)>{};

  @override
  Key64 get tableKey => ButtonTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !buttonHasVisualChildren(tree, index);

  @override
  void onFrame(NvSceneTree tree, NvSceneResources? resources) {
    if (_cache.isNotEmpty) {
      _cache.removeWhere((k, p) {
        final stale = !_used.contains(k);
        if (stale) p.dispose();
        return stale;
      });
    }
    _used.clear();
  }

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, ButtonTable.label);
    return label.isEmpty ? null : label;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (buttonHasVisualChildren(ctx.tree, index)) {
      return;
    }

    final decoded = decodeButtonNode(ctx.tree, table, row, index);
    final st = decoded.style;
    final w = rect.width;
    final h = rect.height;
    final effRadius = math.min(st.radius, math.min(w * 0.5, h * 0.5));
    final canvas = ctx.canvas;

    // `NvScenePainter._node` already wraps explicit `Visual.opacity < 1.0` in `pushOpacity`/`saveLayer`;
    // only modulate alpha here for implicit disabled/loading dimming so opacity is never double-applied.
    final alphaFactor = (!decoded.hasExplicitOpacity && st.effectiveDisabled)
        ? nvButtonDisabledOpacity
        : 1.0;

    final fillEff = buttonScaleAlpha(st.fillRgba, alphaFactor);
    if (((fillEff >>> 24) & 0xFF) > 0) {
      _fill.color = nvColor(fillEff);
      canvas.drawRRect(RRect.fromRectAndRadius(rect, Radius.circular(effRadius)), _fill);
    }

    final borderEff = buttonScaleAlpha(st.borderRgba, alphaFactor);
    if (st.borderWidth > 0.0 && ((borderEff >>> 24) & 0xFF) > 0) {
      final half = st.borderWidth * 0.5;
      final bw = math.max(0.0, w - st.borderWidth);
      final bh = math.max(0.0, h - st.borderWidth);
      final br = math.max(0.0, effRadius - half);
      _stroke
        ..strokeWidth = st.borderWidth
        ..color = nvColor(borderEff);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(rect.left + half, rect.top + half, bw, bh),
          Radius.circular(br),
        ),
        _stroke,
      );
    }

    final fgEff = buttonScaleAlpha(st.fgRgba, alphaFactor);
    if (decoded.loading) {
      if (((fgEff >>> 24) & 0xFF) > 0) {
        final dotR = (h * 0.08).clamp(2.0, 4.0);
        final spacing = dotR * 3.2;
        final cx = rect.left + w * 0.5;
        final cy = rect.top + h * 0.5;
        _fill.color = nvColor(fgEff);
        canvas.drawCircle(Offset(cx - spacing, cy), dotR, _fill);
        canvas.drawCircle(Offset(cx, cy), dotR, _fill);
        canvas.drawCircle(Offset(cx + spacing, cy), dotR, _fill);
      }
      return;
    }

    final label = decoded.label;
    if (label.isEmpty || ((fgEff >>> 24) & 0xFF) == 0) {
      return;
    }

    final hPad = math.min(st.padX, math.max(0.0, w * 0.25));
    final availW = math.max(0.0, w - 2.0 * hPad);
    final family = ctx.textStyle.fontFamily;
    final dir = ctx.tree.s.facts.layoutDirectionAt(index) == nvLayoutDirRtl
        ? TextDirection.rtl
        : TextDirection.ltr;
    final key = (label, fgEff, st.fontSize, st.fontWeight, family, availW, dir);
    _used.add(key);
    final weight = FontWeight.values[((st.fontWeight.clamp(100, 900) + 50) ~/ 100) - 1];
    final tp = _cache[key] ??= TextPainter(
      text: TextSpan(
        text: label,
        style: TextStyle(
          color: nvColor(fgEff),
          fontSize: st.fontSize,
          fontWeight: weight,
          fontFamily: family,
        ),
      ),
      textAlign: TextAlign.center,
      textDirection: dir,
      maxLines: 1,
      ellipsis: '…',
    )..layout(maxWidth: availW + 0.5);

    final tx = rect.left + math.max(0.0, (w - tp.width) * 0.5);
    final ty = rect.top + math.max(0.0, (h - tp.height) * 0.5);
    canvas
      ..save()
      ..clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(effRadius)));
    tp.paint(canvas, Offset(tx, ty));
    canvas.restore();
  }

  @override
  void dispose() {
    for (final p in _cache.values) {
      p.dispose();
    }
    _cache.clear();
    _used.clear();
  }
}
