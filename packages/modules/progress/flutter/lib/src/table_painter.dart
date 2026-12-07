/// Opt-in [NvTablePainter] for `nv.progress` ([ProgressTable]) painting rounded determinate,
/// indeterminate, and timer-interval progress bars matching `nativeview-progress-skia`.
library;

import 'dart:async' show Timer;
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ChangeNotifier, Listenable, VoidCallback;
import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_progress_dart/nativeview_progress_dart.dart';

import 'resolve.dart';

/// Self-cleaning 1 Hz one-shot repaint ticker: arms only when a live timer node is painted while
/// a render object is listening, stops naturally once no live timer is painted, and cancels
/// immediately when the last listener detaches.
final class _ProgressRepaintTicker extends ChangeNotifier {
  _ProgressRepaintTicker(this._interval);

  final Duration _interval;
  Timer? _timer;

  bool get isScheduled => _timer != null;

  void arm() {
    if (_timer != null || !hasListeners) {
      return;
    }
    _timer = Timer(_interval, _onTick);
  }

  void _onTick() {
    _timer = null;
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
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _timer = null;
    super.dispose();
  }
}

/// `nv.progress` (`packages/modules/progress`): paints a rounded track + filled bar (or centered
/// indeterminate capsule) using generated [ProgressTable] field specs.
final class NvProgressTablePainter extends NvTablePainter {
  NvProgressTablePainter({
    int Function()? nowEpochSeconds,
    Duration tickInterval = const Duration(seconds: 1),
  })  : _nowEpochSeconds = nowEpochSeconds,
        _ticker = _ProgressRepaintTicker(tickInterval);

  /// Creates a painter pinned to [epochSeconds] for deterministic tests and snapshots (no live timer).
  NvProgressTablePainter.fixedNow(int epochSeconds)
      : _nowEpochSeconds = (() => epochSeconds),
        _ticker = null;

  final int Function()? _nowEpochSeconds;
  final _ProgressRepaintTicker? _ticker;
  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotResolved = false;
  int _typoSlot = -1;

  @override
  Key64 get tableKey => ProgressTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !progressHasVisualChildren(tree, index);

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

  int _inheritedTextColor(SceneReader s, int index) => nvInheritedTextColor(s, _typographyTable(s), index);

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (progressHasVisualChildren(ctx.tree, index)) {
      return;
    }
    // `NvScenePainter._node` already wraps explicit `Visual.opacity < 1.0` in `pushOpacity`/`saveLayer`;
    // paint colors at full local alpha here so opacity is never double-applied.
    final fg = table.optColor(row, ProgressTable.tint) ?? Rgba(_inheritedTextColor(ctx.tree.s, index));
    final fgColor = nvColor(fg.packed);
    final bgAlpha = math.max(24, (fg.a * 51 + 127) ~/ 255);
    final bgColor = Color.fromARGB(bgAlpha, fg.r, fg.g, fg.b);

    final barH = rect.height <= 12.0 ? rect.height : 8.0;
    final top = rect.top + (rect.height - barH) * 0.5;
    final capR = barH * 0.5;
    final track = RRect.fromRectAndRadius(
      Rect.fromLTWH(rect.left, top, rect.width, barH),
      Radius.circular(capR),
    );

    final indeterminate = table.boolean(row, ProgressTable.indeterminate);
    final double? frac;
    if (indeterminate) {
      frac = null;
    } else {
      final startBits = table.i64Bits(row, ProgressTable.timerStartS);
      final endBits = table.i64Bits(row, ProgressTable.timerEndS);
      final countsDown = table.boolean(row, ProgressTable.countsDown);
      if (startBits == Key64.zero && endBits == Key64.zero) {
        frac = computeProgressFraction(
          value: table.f32(row, ProgressTable.value),
          total: table.f32(row, ProgressTable.total),
          indeterminate: false,
          countsDown: countsDown,
          timerStartS: BigInt.zero,
          timerEndS: BigInt.zero,
          nowEpochS: BigInt.zero,
        );
      } else {
        final startS = startBits.toSignedBigInt();
        final endS = endBits.toSignedBigInt();
        final nowS = _currentEpochS();
        if (endS > startS && nowS < endS) {
          _ticker?.arm();
        }
        frac = computeProgressFraction(
          value: table.f32(row, ProgressTable.value),
          total: table.f32(row, ProgressTable.total),
          indeterminate: false,
          countsDown: countsDown,
          timerStartS: startS,
          timerEndS: endS,
          nowEpochS: nowS,
        );
      }
    }

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }

      _fill.color = bgColor;
      canvas.drawRRect(track, _fill);

      final (double segX, double segW)? segment = switch (frac) {
        final f? when f > 0.0 => (rect.left, rect.width * f),
        _? => null,
        null => (rect.left + rect.width * 0.325, rect.width * 0.35),
      };
      if (segment != null) {
        canvas.save();
        try {
          canvas.clipRRect(track);
          _fill.color = fgColor;
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(segment.$1, top, segment.$2, barH),
              Radius.circular(capR),
            ),
            _fill,
          );
        } finally {
          canvas.restore();
        }
      }
    } finally {
      canvas.restore();
    }
  }
}
