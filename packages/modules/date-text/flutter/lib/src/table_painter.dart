/// Opt-in [NvTablePainter] for `nv.date_text` ([DateTextTable]) formatting live date/timer
/// strings and painting them via Flutter [TextPainter] honoring full inherited `Typography`.
library;

import 'dart:async' show Timer;

import 'package:flutter/foundation.dart' show ChangeNotifier, Listenable, VoidCallback;
import 'package:flutter/rendering.dart';
import 'package:nativeview_date_text_dart/nativeview_date_text_dart.dart';
import 'package:nativeview_flutter/web.dart';

import 'canvas_painter.dart';

/// Self-cleaning adaptive one-shot repaint ticker: arms for the earliest requested boundary
/// delay across all live painted nodes (clamped to `>= _minInterval`), stops naturally once no
/// live node is painted, and cancels immediately when the last listener detaches.
final class _DateTextRepaintTicker extends ChangeNotifier {
  _DateTextRepaintTicker(this._minInterval);

  final Duration _minInterval;
  Timer? _timer;
  DateTime? _deadline;

  bool get isScheduled => _timer != null;

  void arm([Duration? delay]) {
    if (!hasListeners) {
      return;
    }
    final req = delay != null && delay > _minInterval ? delay : _minInterval;
    final clamped = req > const Duration(hours: 24) ? const Duration(hours: 24) : req;
    final target = DateTime.now().add(clamped);
    if (_timer != null && _deadline != null && !_deadline!.isAfter(target)) {
      return;
    }
    _timer?.cancel();
    _deadline = target;
    _timer = Timer(clamped, _onTick);
  }

  void _onTick() {
    _timer = null;
    _deadline = null;
    if (hasListeners) {
      notifyListeners();
    }
  }

  @override
  void removeListener(VoidCallback listener) {
    super.removeListener(listener);
    if (!hasListeners) {
      _timer?.cancel();
      _timer = null;
      _deadline = null;
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _timer = null;
    _deadline = null;
    super.dispose();
  }
}

/// `nv.date_text` (`packages/modules/date-text`): formats and paints live date, countdown, timer,
/// relative, and offset text using generated [DateTextTable] field specs.
final class NvDateTextTablePainter extends NvTablePainter {
  NvDateTextTablePainter({
    int Function()? nowEpochSeconds,
    Duration tickInterval = const Duration(seconds: 1),
  })  : _nowEpochSeconds = nowEpochSeconds,
        _ticker = _DateTextRepaintTicker(tickInterval);

  /// Creates a painter pinned to [epochSeconds] for deterministic rendering and tests (no live timer).
  NvDateTextTablePainter.fixedNow(int epochSeconds)
      : _nowEpochSeconds = (() => epochSeconds),
        _ticker = null;

  final int Function()? _nowEpochSeconds;
  final _DateTextRepaintTicker? _ticker;

  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotResolved = false;
  int _typoSlot = -1;

  @override
  Key64 get tableKey => DateTextTable.key;

  @override
  Listenable? get repaint => _ticker;

  /// Whether a live repaint timer is currently armed (for deterministic unit tests).
  bool get hasPendingTick => _ticker?.isScheduled ?? false;

  BigInt _currentEpochS() => nvCurrentEpochS(_nowEpochSeconds);

  TableReader? _typographyTable(SceneReader s) {
    if (!_slotResolved || _resolvedEpoch != s.sceneEpoch || _resolvedLayoutHash != s.tableLayoutHash) {
      _resolvedEpoch = s.sceneEpoch;
      _resolvedLayoutHash = s.tableLayoutHash;
      _slotResolved = true;
      _typoSlot = s.findTable(TypographyTable.key)?.slot ?? -1;
    }
    return _typoSlot >= 0 ? s.tableAtSlot(_typoSlot) : null;
  }

  /// Resolves all inherited `Typography` attributes in a single ancestor walk (plus [defaultFontFamily]).
  NvTextStyle _resolveTypography(
    SceneReader s,
    int index,
    double fallbackFontSize,
    String? defaultFontFamily,
    NvSceneResources? resources,
  ) {
    final typo = _typographyTable(s);
    int? color;
    double? fontSize;
    int? fontWeight;
    bool? italic;
    int? textAlign;
    String? fontFamily;
    var fontFamilySet = false;
    double? letterSpacing;
    var letterSpacingSet = false;
    LengthValue? lineHeightLen;
    var lineHeightSet = false;
    int? decoration;

    if (typo != null) {
      var cur = index;
      var remaining = 0x1FF;
      for (var depth = 0; cur > 0 && remaining != 0 && depth < s.nodeCapacity; depth++) {
        final r = s.rowOf(typo, cur);
        if (r >= 0) {
          final mask = typo.explicitMask(r);
          if (mask != 0) {
            if ((remaining & (1 << 0)) != 0 && TypographyTable.color.isExplicitIn(mask)) {
              color = typo.color(r, TypographyTable.color).packed;
              remaining &= ~(1 << 0);
            }
            if ((remaining & (1 << 1)) != 0 && TypographyTable.fontSize.isExplicitIn(mask)) {
              final raw = typo.f32(r, TypographyTable.fontSize);
              if (raw.isFinite && raw > 0.0) {
                fontSize = raw;
                remaining &= ~(1 << 1);
              }
            }
            if ((remaining & (1 << 2)) != 0 && TypographyTable.fontWeight.isExplicitIn(mask)) {
              fontWeight = typo.u32(r, TypographyTable.fontWeight);
              remaining &= ~(1 << 2);
            }
            if ((remaining & (1 << 3)) != 0 && TypographyTable.fontStyle.isExplicitIn(mask)) {
              italic = typo.enumValue(r, TypographyTable.fontStyle) != NvFontStyle.normal;
              remaining &= ~(1 << 3);
            }
            if ((remaining & (1 << 4)) != 0 && TypographyTable.textAlign.isExplicitIn(mask)) {
              textAlign = typo.enumValue(r, TypographyTable.textAlign);
              remaining &= ~(1 << 4);
            }
            if ((remaining & (1 << 5)) != 0 && TypographyTable.fontFamily.isExplicitIn(mask)) {
              fontFamily = nvResolveTextRes(typo.resource(r, TypographyTable.fontFamily), resources);
              fontFamilySet = true;
              remaining &= ~(1 << 5);
            }
            if ((remaining & (1 << 6)) != 0 && TypographyTable.letterSpacing.isExplicitIn(mask)) {
              final raw = typo.f32(r, TypographyTable.letterSpacing);
              if (raw.isFinite) {
                letterSpacing = raw;
                letterSpacingSet = true;
                remaining &= ~(1 << 6);
              }
            }
            if ((remaining & (1 << 7)) != 0 && TypographyTable.lineHeight.isExplicitIn(mask)) {
              final lh = typo.length(r, TypographyTable.lineHeight);
              if (lh.unit == LengthUnit.auto || (lh.value.isFinite && lh.value >= 0.0)) {
                lineHeightLen = lh;
                lineHeightSet = true;
                remaining &= ~(1 << 7);
              }
            }
            if ((remaining & (1 << 8)) != 0 && TypographyTable.textDecoration.isExplicitIn(mask)) {
              decoration = typo.u32(r, TypographyTable.textDecoration);
              remaining &= ~(1 << 8);
            }
          }
        }
        final next = s.indexOf(s.parentId(cur));
        if (next <= 0 || next == cur) {
          break;
        }
        cur = next;
      }
    }

    final resolvedSize = fontSize ?? fallbackFontSize;
    final double? resolvedLineHeight = !lineHeightSet
        ? null
        : switch (lineHeightLen!.unit) {
            LengthUnit.points => lineHeightLen.value > 0.0 ? lineHeightLen.value : null,
            LengthUnit.percent => lineHeightLen.value > 0.0 ? resolvedSize * lineHeightLen.value / 100.0 : null,
            _ => null,
          };

    return NvTextStyle(
      color: color ?? nvDefaultTextColor,
      fontSize: resolvedSize,
      fontWeight: fontWeight ?? 400,
      italic: italic ?? false,
      textAlign: textAlign ?? NvTextAlign.start,
      fontFamily: fontFamilySet ? fontFamily : defaultFontFamily,
      letterSpacing: letterSpacingSet ? letterSpacing : null,
      lineHeight: resolvedLineHeight,
      decoration: decoration ?? 0,
    );
  }

  /// Formats the row lazily using generated [DateTextRow.decode]: avoids reading the clock on
  /// static modes and avoids decoding `fallback` UTF-8 unless the anchor check selects it.
  String _formatRow(SceneReader s, TableReader table, int row) {
    final decoded = DateTextRow.decode(table, row);
    final mode = decoded.mode;
    final relStyle = decoded.relativeStyle;
    final startS = BigInt.from(decoded.startEpochS);
    final targetS = BigInt.from(decoded.targetEpochS);
    final tz = decoded.timeZone.$2 > 0 ? s.str(table, row, DateTextTable.timeZone) : '';
    final loc = decoded.locale.$2 > 0 ? s.str(table, row, DateTextTable.locale) : '';

    switch (mode) {
      case NvDateTextMode.timer:
        if (decoded.startEpochS == 0 && decoded.targetEpochS == 0) {
          final fb = decoded.fallback.$2 > 0 ? s.str(table, row, DateTextTable.fallback) : '';
          return fb.isNotEmpty ? fb : '0:00';
        }
        _ticker?.arm();
        return formatDateText(
          startEpochS: startS,
          targetEpochS: targetS,
          mode: mode,
          fallback: '',
          nowEpochS: _currentEpochS(),
        );

      case NvDateTextMode.boundedCountdown:
        if (decoded.startEpochS == 0 && decoded.targetEpochS == 0) {
          final fb = decoded.fallback.$2 > 0 ? s.str(table, row, DateTextTable.fallback) : '';
          return fb.isNotEmpty ? fb : '0:00';
        }
        final nowS = _currentEpochS();
        if (nowS < targetS) {
          _ticker?.arm();
        }
        return formatDateText(
          startEpochS: startS,
          targetEpochS: targetS,
          mode: mode,
          fallback: '',
          nowEpochS: nowS,
        );

      case NvDateTextMode.relative || NvDateTextMode.offset:
        if (decoded.targetEpochS == 0) {
          final fb = decoded.fallback.$2 > 0 ? s.str(table, row, DateTextTable.fallback) : '';
          if (fb.isNotEmpty) {
            return fb;
          }
          final nowS = _currentEpochS();
          final delayMs = nextDateTextChangeMs(
            startEpochS: BigInt.zero,
            targetEpochS: BigInt.zero,
            mode: mode,
            relativeStyle: relStyle,
            timeZone: tz,
            fallback: '',
            nowEpochS: nowS,
          );
          if (delayMs != null) {
            _ticker?.arm(Duration(milliseconds: delayMs));
          }
          return formatDateText(
            startEpochS: BigInt.zero,
            targetEpochS: BigInt.zero,
            mode: mode,
            relativeStyle: relStyle,
            timeZone: tz,
            locale: loc,
            fallback: '',
            nowEpochS: nowS,
          );
        }
        final nowS = _currentEpochS();
        final delayMs = nextDateTextChangeMs(
          startEpochS: BigInt.zero,
          targetEpochS: targetS,
          mode: mode,
          relativeStyle: relStyle,
          timeZone: tz,
          fallback: '',
          nowEpochS: nowS,
        );
        if (delayMs != null) {
          _ticker?.arm(Duration(milliseconds: delayMs));
        }
        return formatDateText(
          startEpochS: BigInt.zero,
          targetEpochS: targetS,
          mode: mode,
          relativeStyle: relStyle,
          timeZone: tz,
          locale: loc,
          fallback: '',
          nowEpochS: nowS,
        );

      case NvDateTextMode.time || NvDateTextMode.date:
        if (decoded.targetEpochS == 0) {
          final fb = decoded.fallback.$2 > 0 ? s.str(table, row, DateTextTable.fallback) : '';
          if (fb.isNotEmpty) {
            return fb;
          }
          return formatDateText(
            startEpochS: BigInt.zero,
            targetEpochS: BigInt.zero,
            mode: mode,
            timeZone: tz,
            locale: loc,
            fallback: '',
            nowEpochS: BigInt.zero,
          );
        }
        return formatDateText(
          startEpochS: BigInt.zero,
          targetEpochS: targetS,
          mode: mode,
          timeZone: tz,
          locale: loc,
          fallback: '',
          nowEpochS: BigInt.zero,
        );

      default:
        final fb = decoded.fallback.$2 > 0 ? s.str(table, row, DateTextTable.fallback) : '';
        return fb.isNotEmpty ? fb : '0:00';
    }
  }

  static const DateTextCanvasPainter _canvasPainter = DateTextCanvasPainter();

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final s = ctx.tree.s;
    final text = _formatRow(s, table, row);
    if (text.isEmpty) {
      return;
    }

    final style = _resolveTypography(
      s,
      index,
      (rect.height * 0.65).clamp(10.0, 28.0),
      ctx.defaultFontFamily,
      ctx.resources,
    );
    if (style.fontSize <= 0.0 || (style.color >>> 24) == 0) {
      return;
    }

    _canvasPainter.paint(
      canvas: ctx.canvas,
      rect: rect,
      text: text,
      textStyle: style.toTextStyle(),
      textAlign: style.flutterAlign,
      borderRadius: radius,
    );
  }
}
