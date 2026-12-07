/// Opt-in [NvTablePainter] for `nv.text_input` ([TextInputTable]): paints text-input value,
/// placeholder, and masked password bullets on headless / non-overlay Flutter [Canvas] passes and
/// supplies fallback `isTextField` semantics.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_text_input_dart/nativeview_text_input_dart.dart';

import 'hints.dart';

/// Paints `nv.text_input` rows onto Flutter's [Canvas] and provides text-field semantics when no
/// live [NvTextInputFlutterOverlay] widget is mounted for the node.
final class NvTextInputTablePainter extends NvTablePainter {
  NvTextInputTablePainter();

  static const int _placeholderColor = 0xB4B8A394; // rgba(148, 163, 184, 180)

  final Map<(String, NvTextStyle, double, int?, int?), TextPainter> _cache =
      <(String, NvTextStyle, double, int?, int?), TextPainter>{};
  final Set<(String, NvTextStyle, double, int?, int?)> _used =
      <(String, NvTextStyle, double, int?, int?)>{};

  @override
  Key64 get tableKey => TextInputTable.key;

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
    final placeholder = scene.str(table, row, TextInputTable.placeholder);
    return placeholder.isEmpty ? null : placeholder;
  }

  @override
  String? semanticValue(SceneReader scene, TableReader table, int row, int index) {
    final value = scene.str(table, row, TextInputTable.value);
    final secure = isSecureInput(
      table.boolean(row, TextInputTable.secure),
      table.enumValue(row, TextInputTable.inputKind),
    );
    return secure ? '•' * value.runes.length : value;
  }

  @override
  bool isSemanticTextField(SceneReader scene, TableReader table, int row, int index) => true;

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final s = ctx.tree.s;
    final value = s.str(table, row, TextInputTable.value);
    final secure = isSecureInput(
      table.boolean(row, TextInputTable.secure),
      table.enumValue(row, TextInputTable.inputKind),
    );
    final multiline = table.boolean(row, TextInputTable.multiline) && !secure;
    final shown = value.isEmpty
        ? s.str(table, row, TextInputTable.placeholder)
        : (secure ? '•' * value.runes.length : value);
    if (shown.isEmpty) {
      return;
    }
    final style = ctx.textStyle;
    final inner = NvTextInputFlutterHints.innerRect(ctx.tree, index, rect, style.fontSize);
    final maxLines = multiline ? null : 1;
    final colorOverride = value.isEmpty ? _placeholderColor : null;
    if (secure && value.isNotEmpty) {
      // Never retain password/secure input strings (even masked length) in shared caches.
      final transient = TextPainter(
        text: TextSpan(text: shown, style: style.toTextStyle(colorOverride: colorOverride)),
        textAlign: style.flutterAlign,
        textDirection: TextDirection.ltr,
        maxLines: maxLines,
        ellipsis: maxLines == null ? null : '…',
      )..layout(maxWidth: math.max(0.0, inner.width + 0.5));
      try {
        ctx.canvas
          ..save()
          ..clipRect(rect)
          ..translate(inner.left, inner.top);
        transient.paint(ctx.canvas, Offset.zero);
        ctx.canvas.restore();
      } finally {
        transient.dispose();
      }
      return;
    }
    final key = (shown, style, inner.width, maxLines, colorOverride);
    _used.add(key);
    final painter = _cache[key] ??= TextPainter(
      text: TextSpan(text: shown, style: style.toTextStyle(colorOverride: colorOverride)),
      textAlign: style.flutterAlign,
      textDirection: TextDirection.ltr,
      maxLines: maxLines,
      ellipsis: maxLines == null ? null : '…',
    )..layout(maxWidth: math.max(0.0, inner.width + 0.5));
    ctx.canvas
      ..save()
      ..clipRect(rect)
      ..translate(inner.left, inner.top);
    painter.paint(ctx.canvas, Offset.zero);
    ctx.canvas.restore();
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
