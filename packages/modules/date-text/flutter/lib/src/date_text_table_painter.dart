/// Opt-in [NveTablePainter] for `nve.date_text` ([DateTextTable]) formatting live date/timer
/// strings and painting them via Flutter [TextPainter] honoring inherited `Typography`.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nve_date_text_dart/nve_date_text_dart.dart';
import 'package:nve_flutter/nve_flutter.dart';

/// `nve.date_text` (`packages/modules/date-text`): formats and paints live date, countdown, timer,
/// relative, and offset text using generated [DateTextTable] field specs.
final class NveDateTextTablePainter implements NveTablePainter {
  NveDateTextTablePainter({int Function()? nowEpochSeconds}) : _nowEpochSeconds = nowEpochSeconds;

  /// Creates a painter pinned to [epochSeconds] for deterministic rendering and tests.
  NveDateTextTablePainter.fixedNow(int epochSeconds) : _nowEpochSeconds = (() => epochSeconds);

  final int Function()? _nowEpochSeconds;

  @override
  Key64 get tableKey => DateTextTable.key;

  BigInt _currentEpochS() {
    final fn = _nowEpochSeconds;
    if (fn != null) {
      return BigInt.from(fn());
    }
    return BigInt.from(DateTime.now().millisecondsSinceEpoch ~/ 1000);
  }

  static NveTextStyle _resolveTypography(SceneReader s, int index, double fallbackFontSize) {
    final typo = s.findTable(TypographyTable.key);
    final colorRow = s.inheritedRowOf(typo, index, TypographyTable.color);
    final sizeRow = s.inheritedRowOf(typo, index, TypographyTable.fontSize);
    final weightRow = s.inheritedRowOf(typo, index, TypographyTable.fontWeight);
    final italicRow = s.inheritedRowOf(typo, index, TypographyTable.fontStyle);
    final alignRow = s.inheritedRowOf(typo, index, TypographyTable.textAlign);
    final familyRow = s.inheritedRowOf(typo, index, TypographyTable.fontFamily);

    final rawSize = sizeRow >= 0 ? typo!.f32(sizeRow, TypographyTable.fontSize) : 0.0;
    final fontSize = rawSize.isFinite && rawSize > 0.0 ? rawSize : fallbackFontSize;
    final family = familyRow >= 0 ? s.str(typo!, familyRow, TypographyTable.fontFamily) : '';

    return NveTextStyle(
      color: colorRow >= 0 ? typo!.color(colorRow, TypographyTable.color).packed : nveDefaultTextColor,
      fontSize: fontSize,
      fontWeight: weightRow >= 0 ? typo!.u32(weightRow, TypographyTable.fontWeight) : 400,
      italic: italicRow >= 0 && typo!.enumValue(italicRow, TypographyTable.fontStyle) != NveFontStyle.normal,
      textAlign: alignRow >= 0 ? typo!.enumValue(alignRow, TypographyTable.textAlign) : NveTextAlign.start,
      fontFamily: family.isEmpty ? null : family,
    );
  }

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final s = ctx.tree.s;
    final text = formatDateText(
      startEpochS: dateTextI64BigInt(table.i64Bits(row, DateTextTable.startEpochS)),
      targetEpochS: dateTextI64BigInt(table.i64Bits(row, DateTextTable.targetEpochS)),
      mode: table.enumValue(row, DateTextTable.mode),
      fallback: s.str(table, row, DateTextTable.fallback),
      nowEpochS: _currentEpochS(),
    );
    if (text.isEmpty) {
      return;
    }

    final style = _resolveTypography(s, index, (rect.height * 0.65).clamp(10.0, 28.0));
    if (style.fontSize <= 0.0 || (style.color >>> 24) == 0) {
      return;
    }

    final tp = TextPainter(
      text: TextSpan(text: text, style: style.toTextStyle()),
      textAlign: style.flutterAlign,
      textDirection: TextDirection.ltr,
      maxLines: 1,
      ellipsis: '…',
    );
    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }
      tp.layout(minWidth: rect.width, maxWidth: math.max(rect.width, 1.0));
      final dy = rect.top + math.max(0.0, (rect.height - tp.height) * 0.5);
      tp.paint(canvas, Offset(rect.left, dy));
    } finally {
      tp.dispose();
      canvas.restore();
    }
  }
}
