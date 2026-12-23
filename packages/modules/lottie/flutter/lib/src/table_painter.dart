/// Opt-in [NvTablePainter] Scene Adapter for `nv.lottie` ([LottieTable]) evaluating flat
/// `nv.res.lottie` assets via typed-data [LottieEvaluator], painting through the shared
/// [LottieCanvasPainter], and scheduling VSync frames **only while playing** (0 Hz at rest).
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

import 'canvas_painter.dart';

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

/// Thin Scene Adapter painting `nv.lottie` table rows onto Flutter's [Canvas] via
/// [LottieCanvasPainter] with on-demand VSync ticks (0 Hz at rest).
final class NvLottieTablePainter extends NvTablePainter {
  NvLottieTablePainter({
    int Function()? nowMicros,
    this.liveTickerEnabled = true,
    LottieCanvasPainter? canvasPainter,
  })  : _nowMicros = nowMicros ?? _defaultNowMicros,
        _canvasPainter = canvasPainter ?? LottieCanvasPainter();

  static const Key64 key = LottieTable.key;
  static const Duration _frameInterval = Duration(milliseconds: 16);
  static final Stopwatch _clock = Stopwatch()..start();
  static int _defaultNowMicros() => _clock.elapsedMicroseconds;

  final int Function() _nowMicros;
  final bool liveTickerEnabled;
  final LottieCanvasPainter _canvasPainter;

  final NvRepaintNotifier _repaint = NvRepaintNotifier();
  final Map<int, _NodePlayer> _players = <int, _NodePlayer>{};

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
    if (resources == null ||
        !rect.width.isFinite ||
        !rect.height.isFinite ||
        rect.width <= 0.0 ||
        rect.height <= 0.0) {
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

    _canvasPainter.paintFitted(
      ctx.canvas,
      rect,
      entry.header,
      entry.evaluator,
      fit: props.fit,
      radius: radius,
    );

    if (entry.active) {
      _scheduleTick();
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
