/// Opt-in [NvTablePainter] for `nv.toggle` ([ToggleTable]) painting a capsule track + circular
/// thumb on Flutter's [Canvas] when no live [NvToggleFlutterOverlay] widget is mounted, deferring
/// when the node owns visual fallback children.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_toggle_dart/nativeview_toggle_dart.dart';

import 'resolve.dart';

/// `nv.toggle` (`packages/modules/toggle`): paints a rounded capsule switch with a circular
/// thumb matching `nativeview-toggle-skia`, deferring when the node owns visual fallback children.
final class NvToggleTablePainter extends NvTablePainter {
  NvToggleTablePainter();

  /// Default checked track tint (`rgb(0, 122, 255)` packed little-endian RGBA).
  static const int defaultCheckedTint = nvToggleDefaultCheckedTint;

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => ToggleTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !toggleHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, ToggleTable.label);
    return label.isEmpty ? null : label;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (toggleHasVisualChildren(ctx.tree, index)) {
      return;
    }

    final w = rect.width;
    final h = rect.height;
    final trackH = math.min(h, w / 1.5);
    final trackW = math.min(trackH * 1.8, w);
    if (trackH <= 0.0 || trackW <= 0.0) {
      return;
    }
    final ox = rect.left + (w - trackW) * 0.5;
    final oy = rect.top + (h - trackH) * 0.5;
    final pillRadius = trackH * 0.5;

    final decoded = decodeToggleNode(ctx.tree, table, row, index);
    final checked = decoded.checked;
    // `NvScenePainter._node` already wraps explicit `Visual.opacity < 1.0` in `pushOpacity`/`saveLayer`;
    // only dim here for implicit disabled state so opacity is never double-applied.
    final dimDisabled = !decoded.hasExplicitOpacity && decoded.effectiveDisabled;

    final Color trackColor;
    if (checked) {
      final base = Rgba(decoded.tintRgba ?? defaultCheckedTint);
      final alpha = dimDisabled ? base.a ~/ 2 : base.a;
      trackColor = nvColor((base.packed & 0x00FFFFFF) | (alpha << 24));
    } else if (((decoded.visBgRgba >>> 24) & 0xFF) > 0) {
      final base = Rgba(decoded.visBgRgba);
      final alpha = dimDisabled ? base.a ~/ 2 : base.a;
      trackColor = nvColor((base.packed & 0x00FFFFFF) | (alpha << 24));
    } else {
      trackColor = Color.fromARGB(dimDisabled ? 48 : 96, 142, 142, 147);
    }

    final inset = math.min((trackH * 0.1).clamp(1.5, 3.0), trackH * 0.4);
    final thumbR = math.max(1.0, trackH * 0.5 - inset);
    final thumbCx = checked ? ox + trackW - inset - thumbR : ox + inset + thumbR;
    final thumbCy = oy + trackH * 0.5;

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }
      _fill.color = trackColor;
      canvas.drawRRect(
        RRect.fromRectAndRadius(Rect.fromLTWH(ox, oy, trackW, trackH), Radius.circular(pillRadius)),
        _fill,
      );
      _fill.color = Color.fromARGB(dimDisabled ? 180 : 255, 255, 255, 255);
      canvas.drawCircle(Offset(thumbCx, thumbCy), thumbR, _fill);
    } finally {
      canvas.restore();
    }
  }
}
