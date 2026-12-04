/// Opt-in [NveTablePainter] for `nve.toggle` ([ToggleTable]) painting a capsule track + circular
/// thumb on Flutter's [Canvas] when the node has no visual fallback children.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_toggle_dart/nve_toggle_dart.dart';

/// `nve.toggle` (`packages/modules/toggle`): paints a rounded capsule switch with a circular
/// thumb matching `nve-toggle-skia`, deferring when the node owns visual fallback children.
final class NveToggleTablePainter extends NveTablePainter {
  NveToggleTablePainter();

  /// Default checked track tint (`rgb(0, 122, 255)` packed little-endian RGBA).
  static const int defaultCheckedTint = 0xFFFF7A00;

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotResolved = false;
  int _inputSlot = -1;

  @override
  Key64 get tableKey => ToggleTable.key;

  TableReader? _textInputTable(SceneReader s) {
    if (!_slotResolved || _resolvedEpoch != s.sceneEpoch || _resolvedLayoutHash != s.tableLayoutHash) {
      _resolvedEpoch = s.sceneEpoch;
      _resolvedLayoutHash = s.tableLayoutHash;
      _slotResolved = true;
      _inputSlot = s.findTable(TextInputTable.key)?.slot ?? -1;
    }
    return _inputSlot >= 0 ? s.tableAtSlot(_inputSlot) : null;
  }

  /// Walks `s.children(index)` directly (zero-copy `Uint32List`, sees inline children and
  /// paragraph roots) matching `ToggleSkiaSystem`.
  bool _hasVisualChildren(NveSceneTree tree, int index) {
    final s = tree.s;
    final rawKids = s.children(index);
    if (rawKids.isEmpty) {
      return false;
    }
    final textInput = _textInputTable(s);
    for (var i = 0; i < rawKids.length; i++) {
      final child = s.indexOf(rawKids[i]);
      if (child <= 0 || tree.isDisplayNone(child)) {
        continue;
      }
      final inputRow = s.rowOf(textInput, child);
      if (inputRow >= 0 && textInput!.enumValue(inputRow, TextInputTable.inputKind) == NveInputKind.hidden) {
        continue;
      }
      return true;
    }
    return false;
  }

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (_hasVisualChildren(ctx.tree, index)) {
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

    final checked = table.boolean(row, ToggleTable.checked);
    final disabled = table.boolean(row, ToggleTable.disabled);
    final Color trackColor;
    if (checked) {
      final base = table.optColor(row, ToggleTable.tint) ?? const Rgba(defaultCheckedTint);
      final alpha = disabled ? base.a ~/ 2 : base.a;
      trackColor = nveColor((base.packed & 0x00FFFFFF) | (alpha << 24));
    } else {
      trackColor = Color.fromARGB(disabled ? 48 : 96, 142, 142, 147);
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
      _fill.color = Color.fromARGB(disabled ? 180 : 255, 255, 255, 255);
      canvas.drawCircle(Offset(thumbCx, thumbCy), thumbR, _fill);
    } finally {
      canvas.restore();
    }
  }
}
