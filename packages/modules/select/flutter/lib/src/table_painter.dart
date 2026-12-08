/// Opt-in [NvTablePainter] for `nv.select` ([SelectTable]) painting a rounded trigger box,
/// selected option label (or muted placeholder), and trailing downward chevron (mirrored to left
/// in RTL) on Flutter's [Canvas] when no live [NvSelectFlutterOverlay] is mounted, deferring
/// cleanly when visual children exist.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_select_dart/nativeview_select_dart.dart';

import 'resolve.dart';

/// `nv.select` (`packages/modules/select`): paints a rounded trigger box + text/placeholder +
/// RTL-aware chevron matching `nativeview-select-skia`, honoring `explicit_zero_radius` and
/// single-`saveLayer` disabled dimming.
final class NvSelectTablePainter extends NvTablePainter {
  NvSelectTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => SelectTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !selectHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, SelectTable.label);
    return label.isEmpty ? null : label;
  }

  static FontWeight _fontWeight(int w) {
    if (w >= 800) return FontWeight.w800;
    if (w >= 700) return FontWeight.w700;
    if (w >= 600) return FontWeight.w600;
    if (w >= 500) return FontWeight.w500;
    if (w <= 300) return FontWeight.w300;
    return FontWeight.w400;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (selectHasVisualChildren(ctx.tree, index)) {
      return;
    }

    final decoded = decodeSelectNode(ctx.tree, table, row, index, resources: ctx.resources);
    final st = decoded.style;
    final w = rect.width;
    final h = rect.height;
    final r = math.min(st.radius, math.min(w * 0.5, h * 0.5));
    final dimDisabled = !st.hasExplicitOpacity && st.effectiveDisabled;

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (dimDisabled) {
        canvas.saveLayer(
          rect,
          Paint()..color = Color.fromRGBO(0, 0, 0, nvSelectDisabledOpacity),
        );
      }
      try {
        // Trigger background.
        if (((st.bgRgba >>> 24) & 0xFF) > 0) {
          _fill.color = nvColor(st.bgRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(rect, Radius.circular(r)),
            _fill,
          );
        }

        // Trigger border.
        final bw = math.min(st.borderWidth, math.min(w * 0.25, h * 0.25));
        if (bw > 0.0 && ((st.borderRgba >>> 24) & 0xFF) > 0) {
          final half = bw * 0.5;
          final innerR = math.max(0.0, r - half);
          _stroke
            ..strokeWidth = bw
            ..color = nvColor(st.borderRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(rect.left + half, rect.top + half, math.max(0.0, w - bw), math.max(0.0, h - bw)),
              Radius.circular(innerR),
            ),
            _stroke,
          );
        }

        final inset = math.min(nvSelectPaddingX + bw, w * 0.5);
        final chevSz = math.min(nvSelectChevronSize, math.min(h * 0.5, math.max(0.0, w - inset * 2.0)));
        final chevGap = math.min(6.0, w * 0.1);
        final chevCy = rect.top + h * 0.5;

        final double chevCx;
        final double textLeft;
        final double textRight;
        if (decoded.isRtl) {
          chevCx = rect.left + inset + chevSz * 0.5;
          textLeft = math.min(rect.left + inset + chevSz + chevGap, rect.right - inset);
          textRight = math.max(rect.right - inset, textLeft);
        } else {
          chevCx = rect.right - inset - chevSz * 0.5;
          textLeft = rect.left + inset;
          textRight = math.max(rect.right - inset - chevSz - chevGap, textLeft);
        }

        if (chevSz >= 4.0) {
          final halfW = chevSz * 0.32;
          final halfH = chevSz * 0.18;
          _stroke
            ..strokeWidth = (chevSz * 0.14).clamp(1.25, 2.25)
            ..color = nvColor(st.chevronRgba);
          final p0 = Offset(chevCx - halfW, chevCy - halfH);
          final p1 = Offset(chevCx, chevCy + halfH);
          final p2 = Offset(chevCx + halfW, chevCy - halfH);
          canvas.drawLine(p0, p1, _stroke);
          canvas.drawLine(p1, p2, _stroke);
        }

        final displayText = decoded.displayText;
        final textW = math.max(0.0, textRight - textLeft);
        if (displayText.isNotEmpty && textW > 0.0) {
          final fgRgba = decoded.hasValidSelection ? st.textRgba : st.placeholderRgba;
          if (((fgRgba >>> 24) & 0xFF) > 0) {
            final tp = TextPainter(
              text: TextSpan(
                text: displayText,
                style: TextStyle(
                  color: nvColor(fgRgba),
                  fontSize: decoded.fontSize,
                  fontWeight: _fontWeight(decoded.fontWeight),
                  fontFamily: ctx.defaultFontFamily,
                ),
              ),
              maxLines: 1,
              ellipsis: '\u2026',
              textDirection: decoded.isRtl ? TextDirection.rtl : TextDirection.ltr,
            )..layout(maxWidth: textW);
            final tx = decoded.isRtl ? math.max(textLeft, textRight - tp.width) : textLeft;
            final ty = rect.top + math.max(0.0, (h - tp.height) * 0.5);
            canvas.save();
            canvas.clipRect(Rect.fromLTRB(textLeft, rect.top, textRight, rect.bottom));
            tp.paint(canvas, Offset(tx, ty));
            canvas.restore();
            tp.dispose();
          }
        }
      } finally {
        if (dimDisabled) {
          canvas.restore();
        }
      }
    } finally {
      canvas.restore();
    }
  }
}
