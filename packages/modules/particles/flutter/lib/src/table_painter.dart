/// Opt-in [NvTablePainter] for `nv.particles` ([ParticlesTable]) running a zero-alloc
/// typed-data [ParticlePool] driven by frame ticks **only while particles are active** (0 Hz at
/// rest).
library;

import 'dart:async' show Timer;
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show Listenable, visibleForTesting;
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart' show SchedulerBinding;
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_particles_dart/nativeview_particles_dart.dart';

import 'painter.dart';

final class _NodeEmitter {
  _NodeEmitter(int nodeId) : pool = ParticlePool(salt: nodeId);
  final ParticlePool pool;
  int? lastTickMicros;
  bool seenThisFrame = false;
  bool streaming = false;
}

/// Paints `nv.particles` onto Flutter's [Canvas] with 3D confetti tumble, stars, sparkles,
/// circles, rings, reduced-motion support, and 0 Hz CPU/GPU idle when inactive.
final class NvParticlesTablePainter extends NvTablePainter {
  NvParticlesTablePainter({
    int Function()? nowMicros,
    this.liveTickerEnabled = true,
  }) : _nowMicros = nowMicros ?? _defaultNowMicros;

  static const Key64 key = ParticlesTable.key;
  static const Duration _frameInterval = Duration(milliseconds: 16);
  static final Stopwatch _clock = Stopwatch()..start();
  static int _defaultNowMicros() => _clock.elapsedMicroseconds;

  final int Function() _nowMicros;
  final bool liveTickerEnabled;

  final NvRepaintNotifier _repaint = NvRepaintNotifier();
  final Map<int, _NodeEmitter> _emitters = <int, _NodeEmitter>{};
  final ParticleCanvasPainter _canvasPainter = ParticleCanvasPainter();

  Timer? _tickTimer;
  bool _frameScheduled = false;
  bool _disposed = false;

  @visibleForTesting
  bool get hasActiveEmitters => _emitters.values.any((e) => e.pool.isActive || e.streaming);

  @visibleForTesting
  int activeParticleCount(int nodeId) => _emitters[nodeId]?.pool.activeCount ?? 0;

  @override
  Key64 get tableKey => ParticlesTable.key;

  @override
  Listenable get repaint => _repaint;

  void _scheduleTick() {
    if (_disposed || !liveTickerEnabled || !hasActiveEmitters) {
      _tickTimer?.cancel();
      _tickTimer = null;
      return;
    }
    if (_frameScheduled || _tickTimer != null) return;
    // Prefer VSync SchedulerBinding when a Flutter binding is initialized; otherwise fall back
    // to a 60 Hz timer that automatically cancels the moment all emitters return idle.
    try {
      final binding = SchedulerBinding.instance;
      _frameScheduled = true;
      binding.scheduleFrameCallback((_) {
        _frameScheduled = false;
        if (!_disposed && hasActiveEmitters) {
          _repaint.notifyRepaint();
        }
      });
      binding.ensureVisualUpdate();
    } catch (_) {
      _tickTimer = Timer(_frameInterval, () {
        _tickTimer = null;
        if (!_disposed && hasActiveEmitters) {
          _repaint.notifyRepaint();
        }
      });
    }
  }

  @override
  void onFrame(NvSceneTree tree, NvSceneResources? resources) {
    for (final e in _emitters.values) {
      e.seenThisFrame = false;
    }
    final table = tree.s.findTable(ParticlesTable.key);
    if (table != null) {
      for (var r = 0; r < table.rowCount; r++) {
        final owner = table.owner(r);
        final entry = _emitters[owner];
        if (entry != null) {
          entry.seenThisFrame = true;
        }
      }
    }
    _emitters.removeWhere((_, e) => !e.seenThisFrame && !e.pool.isActive);
  }

  bool _systemReducedMotion() {
    try {
      return ui.PlatformDispatcher.instance.accessibilityFeatures.disableAnimations;
    } catch (_) {
      return false;
    }
  }

  @override
  void paint(
    NvPaintContext ctx,
    TableReader table,
    int row,
    int index,
    Rect rect,
    double radius,
  ) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final nodeId = table.owner(row);
    final props = ParticlesProps.decode(table, row);
    final forceReduced = _systemReducedMotion();
    final entry = _emitters.putIfAbsent(nodeId, () => _NodeEmitter(nodeId));
    entry.seenThisFrame = true;

    final now = _nowMicros();
    final bursted = entry.pool.syncConfig(
      props,
      rect.width,
      rect.height,
      forceReducedMotion: forceReduced,
    );
    final double dtS;
    if (bursted && entry.lastTickMicros == null) {
      dtS = 0.016;
    } else if (entry.lastTickMicros != null) {
      dtS = math.max(0.0, (now - entry.lastTickMicros!) * 1e-6);
    } else {
      dtS = 0.016;
    }
    entry.lastTickMicros = now;
    final active = entry.pool.step(
      props,
      dtS,
      rect.width,
      rect.height,
      forceReducedMotion: forceReduced,
    );
    entry.streaming = !props.paused && props.mode == NvEmissionMode.stream && props.birthRate > 0.0;
    if (!active && !entry.streaming) {
      entry.lastTickMicros = null;
    }

    final count = entry.pool.activeCount;
    if (count > 0) {
      final canvas = ctx.canvas;
      canvas.save();
      if (props.clipToBounds) {
        canvas.clipRect(rect);
      }
      canvas.translate(rect.left, rect.top);
      _canvasPainter.paintPool(canvas, entry.pool, count);
      canvas.restore();
    }

    if (active) {
      _scheduleTick();
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _tickTimer?.cancel();
    _tickTimer = null;
    _emitters.clear();
    _repaint.dispose();
  }
}
