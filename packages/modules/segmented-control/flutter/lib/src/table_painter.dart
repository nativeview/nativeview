/// Opt-in [NvTablePainter] for `nv.segmented_control` ([SegmentedControlTable]) painting
/// a rounded track, subtle dividers between unselected segments, elevated active pill,
/// and centered labels with `saveLayer` alpha-safe disabled dimming.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_segmented_control_dart/nativeview_segmented_control_dart.dart';

import 'resolve.dart';

/// `nv.segmented_control` (`packages/modules/segmented-control`): paints track, active
/// pill, dividers, and labels matching `nativeview-segmented-control-skia`.
final class NvSegmentedControlTablePainter extends NvTablePainter {
  NvSegmentedControlTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => SegmentedControlTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !segmentedControlHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, SegmentedControlTable.label);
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
    if (segmentedControlHasVisualChildren(ctx.tree, index)) {
      return;
    }

    final decoded = decodeSegmentedControlNode(ctx.tree, table, row, index, resources: ctx.resources);
    final st = decoded.style;
    final w = rect.width;
    final h = rect.height;
    final outerR = math.min(st.outerRadius, math.min(w * 0.5, h * 0.5));
    final dimDisabled = !st.hasExplicitOpacity && st.effectiveDisabled;
    final isDark = decoded.colorScheme == NvColorSchemeHint.dark;

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (dimDisabled) {
        canvas.saveLayer(
          rect,
          Paint()..color = Color.fromRGBO(0, 0, 0, nvSegmentedControlDisabledOpacity),
        );
      }
      try {
        // 1. Track fill.
        if (((st.trackRgba >>> 24) & 0xFF) > 0) {
          _fill.color = nvColor(st.trackRgba);
          canvas.drawRRect(RRect.fromRectAndRadius(rect, Radius.circular(outerR)), _fill);
        }

        // 2. Outer border.
        final bw = math.min(st.borderWidth, math.min(w * 0.25, h * 0.25));
        if (bw > 0.0 && ((st.borderRgba >>> 24) & 0xFF) > 0) {
          final half = bw * 0.5;
          final innerR = math.max(0.0, outerR - half);
          _stroke
            ..strokeWidth = bw
            ..color = nvColor(st.borderRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(
                rect.left + half,
                rect.top + half,
                math.max(0.0, w - bw),
                math.max(0.0, h - bw),
              ),
              Radius.circular(innerR),
            ),
            _stroke,
          );
        }

        final count = math.min(decoded.options.length, nvMaxSegments);
        if (count > 0) {
          final inset = math.min(st.innerInset + (st.hasExplicitBorder ? bw : 0.0), math.min(w * 0.25, h * 0.25));
          final innerW = math.max(0.0, w - inset * 2.0);
          final innerH = math.max(0.0, h - inset * 2.0);
          final segW = innerW / count;
          final pillR = math.min(st.pillRadius, math.min(innerH * 0.5, segW * 0.5));

          final selectedIdx = decoded.hasValidSelection ? decoded.selectedIndex : null;
          int visualSlot(int i) => decoded.isRtl ? (count - 1 - i) : i;
          final selectedVis = selectedIdx == null ? null : visualSlot(selectedIdx);

          // 3. Subtle vertical dividers between adjacent unselected segments.
          if (count > 1 && innerH > 8.0) {
            final divY0 = rect.top + inset + innerH * 0.22;
            final divY1 = rect.top + inset + innerH * 0.78;
            _stroke
              ..strokeWidth = 1.0
              ..color = nvColor(st.borderRgba);
            for (var boundary = 1; boundary < count; boundary++) {
              final touchesActive =
                  selectedVis != null && (selectedVis == boundary || selectedVis + 1 == boundary);
              if (!touchesActive) {
                final dx = rect.left + inset + segW * boundary;
                canvas.drawLine(Offset(dx, divY0), Offset(dx, divY1), _stroke);
              }
            }
          }

          // 4. Elevated active selection pill.
          if (selectedVis != null && segW > 0.0 && innerH > 0.0) {
            final px = rect.left + inset + segW * selectedVis;
            final py = rect.top + inset;
            _fill.color = Color.fromARGB(isDark ? 56 : 28, 0, 0, 0);
            canvas.drawRRect(
              RRect.fromRectAndRadius(Rect.fromLTWH(px, py + 1.0, segW, innerH), Radius.circular(pillR)),
              _fill,
            );
            _fill.color = nvColor(st.pillRgba);
            canvas.drawRRect(
              RRect.fromRectAndRadius(Rect.fromLTWH(px, py, segW, innerH), Radius.circular(pillR)),
              _fill,
            );
          }

          // 5. Segment labels.
          for (var i = 0; i < count; i++) {
            final opt = decoded.options[i];
            if (opt.label.isEmpty || segW <= 2.0) continue;
            final visI = visualSlot(i);
            final sx = rect.left + inset + segW * visI;
            final isSelected = selectedIdx == i;
            var fg = nvColor(isSelected ? st.selectedTextRgba : st.textRgba);
            if (opt.disabled && !st.effectiveDisabled) {
              fg = fg.withValues(alpha: fg.a * 0.45);
            }
            if (fg.a <= 0.0) continue;
            final wgt = isSelected ? math.max(decoded.fontWeight, 600) : decoded.fontWeight;
            final tp = TextPainter(
              text: TextSpan(
                text: opt.label,
                style: TextStyle(
                  color: fg,
                  fontSize: decoded.fontSize,
                  fontWeight: _fontWeight(wgt),
                  fontFamily: ctx.defaultFontFamily,
                ),
              ),
              maxLines: 1,
              ellipsis: '\u2026',
              textDirection: decoded.isRtl ? TextDirection.rtl : TextDirection.ltr,
            )..layout(maxWidth: math.max(0.0, segW - 4.0));
            final tx = sx + math.max(2.0, (segW - tp.width) * 0.5);
            final ty = rect.top + math.max(0.0, (h - tp.height) * 0.5);
            canvas.save();
            canvas.clipRect(Rect.fromLTWH(sx + 2.0, rect.top, math.max(0.0, segW - 4.0), h));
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
