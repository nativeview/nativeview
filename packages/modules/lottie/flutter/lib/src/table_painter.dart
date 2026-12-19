/// Opt-in [NvTablePainter] for `nv.lottie` ([LottieTable]) evaluating flat `nv.res.lottie`
/// assets via typed-data [LottieEvaluator] and scheduling VSync frames **only while playing**
/// (0 Hz at rest when paused, scrubbed, completed, or under reduced motion).
library;

import 'dart:async' show Timer;
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show Listenable, visibleForTesting;
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart' show SchedulerBinding;
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_lottie_dart/nativeview_lottie_dart.dart';

final class _NodePlayer {
  final LottiePlayback playback = LottiePlayback();
  final LottieHeader header = LottieHeader();
  final LottieEvaluator evaluator = LottieEvaluator();
  Uint32List? words;
  int lastResId = 0;
  int lastVersion = -1;
  bool valid = false;
  int? lastTickMicros;
  bool seenThisFrame = false;
  bool active = false;
}

/// Paints `nv.lottie` directly onto Flutter's [Canvas] with on-demand VSync ticks (0 Hz at rest).
final class NvLottieTablePainter extends NvTablePainter {
  NvLottieTablePainter({
    int Function()? nowMicros,
    this.liveTickerEnabled = true,
  }) : _nowMicros = nowMicros ?? _defaultNowMicros;

  static const Key64 key = LottieTable.key;
  static const Duration _frameInterval = Duration(milliseconds: 16);
  static final Stopwatch _clock = Stopwatch()..start();
  static int _defaultNowMicros() => _clock.elapsedMicroseconds;

  final int Function() _nowMicros;
  final bool liveTickerEnabled;

  final NvRepaintNotifier _repaint = NvRepaintNotifier();
  final Map<int, _NodePlayer> _players = <int, _NodePlayer>{};
  final Paint _fillPaint = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _strokePaint = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;
  final Path _path = Path();
  final Float32List _fit6 = Float32List(6);
  final Float64List _mat16 = Float64List(16);

  Timer? _tickTimer;
  bool _frameScheduled = false;
  bool _disposed = false;

  @visibleForTesting
  bool get hasActivePlayers => _players.values.any((p) => p.active);

  @visibleForTesting
  double? currentFrameOf(int nodeId) => _players[nodeId]?.playback.frame;

  @override
  Key64 get tableKey => LottieTable.key;

  @override
  Listenable get repaint => _repaint;

  void _scheduleTick() {
    if (_disposed || !liveTickerEnabled || !hasActivePlayers) {
      _tickTimer?.cancel();
      _tickTimer = null;
      return;
    }
    if (_frameScheduled || _tickTimer != null) return;
    try {
      final binding = SchedulerBinding.instance;
      _frameScheduled = true;
      binding.scheduleFrameCallback((_) {
        _frameScheduled = false;
        if (!_disposed && hasActivePlayers) {
          _repaint.notifyRepaint();
        }
      });
      binding.ensureVisualUpdate();
    } catch (_) {
      _tickTimer = Timer(_frameInterval, () {
        _tickTimer = null;
        if (!_disposed && hasActivePlayers) {
          _repaint.notifyRepaint();
        }
      });
    }
  }

  @override
  void onFrame(NvSceneTree tree, NvSceneResources? resources) {
    resources?.versions.observeScene(tree.s);
    for (final p in _players.values) {
      p.seenThisFrame = false;
    }
    final table = tree.s.findTable(LottieTable.key);
    if (table != null) {
      for (var r = 0; r < table.rowCount; r++) {
        final owner = table.owner(r);
        final entry = _players[owner];
        if (entry != null) entry.seenThisFrame = true;
      }
    }
    _players.removeWhere((_, p) => !p.seenThisFrame);
  }

  bool _systemReducedMotion() {
    try {
      return ui.PlatformDispatcher.instance.accessibilityFeatures.disableAnimations;
    } catch (_) {
      return false;
    }
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final resources = ctx.resources;
    if (resources == null || !rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final nodeId = table.owner(row);
    final props = LottieProps.decode(table, row);
    if (props.assetId == 0) return;

    final versions = resources.versions..observeScene(ctx.tree.s);
    final ver = versions.versionOf(props.assetId);
    final entry = _players.putIfAbsent(nodeId, _NodePlayer.new);
    entry.seenThisFrame = true;

    if (!entry.valid || entry.lastResId != props.assetId || entry.lastVersion != ver) {
      entry.lastResId = props.assetId;
      entry.lastVersion = ver;
      entry.valid = false;
      final bytes = resources.payload(props.assetId, expectedKind: LottieTable.assetResourceKind);
      if (bytes != null) {
        final words = LottieHeader.decodeWords(bytes);
        if (words != null && entry.header.parse(words)) {
          entry.words = words;
          entry.valid = true;
        }
      }
    }
    if (!entry.valid || entry.words == null) return;

    final forceRM = _systemReducedMotion();
    final now = _nowMicros();
    final dtS = entry.lastTickMicros != null
        ? math.max(0.0, (now - entry.lastTickMicros!) * 1e-6)
        : 0.0;
    entry.playback.step(props, entry.header, dtS, forceReducedMotion: forceRM);
    entry.active = entry.playback.active;
    entry.lastTickMicros = entry.active ? now : null;
    entry.evaluator.evaluateFrame(entry.words!, entry.header, entry.playback.frame);

    if (entry.evaluator.cmdCount > 0) {
      final canvas = ctx.canvas;
      canvas.save();
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }
      canvas.translate(rect.left, rect.top);
      lottieComputeFit(entry.header.width, entry.header.height, rect.width, rect.height, props.fit, _fit6);
      _mat16[0] = _fit6[0]; _mat16[1] = _fit6[1]; _mat16[2] = 0.0; _mat16[3] = 0.0;
      _mat16[4] = _fit6[2]; _mat16[5] = _fit6[3]; _mat16[6] = 0.0; _mat16[7] = 0.0;
      _mat16[8] = 0.0;      _mat16[9] = 0.0;      _mat16[10] = 1.0; _mat16[11] = 0.0;
      _mat16[12] = _fit6[4]; _mat16[13] = _fit6[5]; _mat16[14] = 0.0; _mat16[15] = 1.0;
      canvas.transform(_mat16);
      _paintCommands(canvas, entry.evaluator);
      canvas.restore();
    }

    if (entry.active) {
      _scheduleTick();
    }
  }

  void _paintCommands(Canvas canvas, LottieEvaluator eval) {
    final pb = eval.pathCmds;
    for (var i = 0; i < eval.cmdCount; i++) {
      _path.reset();
      _path.fillType = eval.cmdEvenOdd[i] != 0 ? PathFillType.evenOdd : PathFillType.nonZero;
      final s = eval.cmdStart[i];
      final e = eval.cmdEnd[i];
      for (var k = s; k < e; k++) {
        final o = k * 6;
        switch (pb.kinds[k]) {
          case lottieCmdMove:
            _path.moveTo(pb.coords[o], pb.coords[o + 1]);
          case lottieCmdLine:
            _path.lineTo(pb.coords[o], pb.coords[o + 1]);
          case lottieCmdCubic:
            _path.cubicTo(pb.coords[o], pb.coords[o + 1], pb.coords[o + 2], pb.coords[o + 3], pb.coords[o + 4], pb.coords[o + 5]);
          case lottieCmdClose:
            _path.close();
        }
      }
      final color = Color(eval.cmdArgb[i]);
      if (eval.cmdIsStroke[i] == 0) {
        _fillPaint.color = color;
        canvas.drawPath(_path, _fillPaint);
      } else {
        _strokePaint
          ..color = color
          ..strokeWidth = eval.cmdStrokeWidth[i]
          ..strokeCap = eval.cmdCap[i] == 0
              ? StrokeCap.butt
              : (eval.cmdCap[i] == 2 ? StrokeCap.square : StrokeCap.round)
          ..strokeJoin = eval.cmdJoin[i] == 0
              ? StrokeJoin.miter
              : (eval.cmdJoin[i] == 2 ? StrokeJoin.bevel : StrokeJoin.round)
          ..strokeMiterLimit = eval.cmdMiter[i];
        canvas.drawPath(_path, _strokePaint);
      }
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _tickTimer?.cancel();
    _tickTimer = null;
    _players.clear();
    _repaint.dispose();
  }
}
