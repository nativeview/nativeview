/// Standalone Flutter [NvParticles] widget requiring no `NvCanvasController` or `NvSceneTree`.
library;

import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ChangeNotifier, visibleForTesting;
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/widgets.dart';
import 'package:nativeview_particles_dart/nativeview_particles_dart.dart';

import 'painter.dart';

/// Standalone Flutter particle emitter rendering the zero-allocation typed-data [ParticlePool]
/// onto a pass-through [CustomPaint] overlay (`IgnorePointer`), driving a [Ticker] **only while
/// active** (0 Hz idle at rest).
class NvParticles extends StatefulWidget {
  /// Creates a standalone particle emitter from explicit [ParticlesProps].
  NvParticles({
    super.key,
    ParticlesProps? props,
    int? burstSeq,
    this.salt = 0,
    this.onBurstComplete,
    this.liveTickerEnabled = true,
    this.child,
  }) : props = _resolveProps(props ?? ParticlesProps.confetti(), burstSeq);

  /// Creates a standalone particle emitter from a built-in [NvParticlesPreset].
  NvParticles.preset(
    NvParticlesPreset preset, {
    super.key,
    int burstSeq = 0,
    int mode = NvEmissionMode.burst,
    bool reducedMotion = false,
    bool paused = false,
    bool clipToBounds = false,
    this.salt = 0,
    this.onBurstComplete,
    this.liveTickerEnabled = true,
    this.child,
  }) : props = ParticlesProps.preset(
          preset,
          burstSeq: burstSeq,
          mode: mode,
          flags: _buildFlags(
            reducedMotion: reducedMotion,
            paused: paused,
            clipToBounds: clipToBounds,
          ),
        );

  final ParticlesProps props;
  final int salt;
  final VoidCallback? onBurstComplete;
  final bool liveTickerEnabled;
  final Widget? child;

  static ParticlesProps _resolveProps(ParticlesProps base, int? burstSeq) {
    if (burstSeq == null || burstSeq == base.burstSeq) return base;
    return base.copyWith(burstSeq: burstSeq);
  }

  static int _buildFlags({
    required bool reducedMotion,
    required bool paused,
    required bool clipToBounds,
  }) {
    var flags = 0;
    if (reducedMotion) flags |= NvParticlesPolicy.particlesFlagReducedMotion;
    if (paused) flags |= NvParticlesPolicy.particlesFlagPaused;
    if (clipToBounds) flags |= NvParticlesPolicy.particlesFlagClipToBounds;
    return flags;
  }

  @override
  State<NvParticles> createState() => NvParticlesState();
}

class NvParticlesState extends State<NvParticles> with SingleTickerProviderStateMixin {
  late ParticlePool _pool;
  final ParticleCanvasPainter _canvasPainter = ParticleCanvasPainter();
  final _RepaintSignal _repaint = _RepaintSignal();
  Ticker? _ticker;
  Duration? _lastElapsed;
  Size _lastSize = const Size(320, 200);
  bool _hadActiveBurst = false;

  @visibleForTesting
  int get activeParticleCount => _pool.activeCount;

  @visibleForTesting
  bool get isTickerActive => _ticker?.isActive ?? false;

  bool _systemReducedMotion() {
    try {
      return ui.PlatformDispatcher.instance.accessibilityFeatures.disableAnimations;
    } catch (_) {
      return false;
    }
  }

  @override
  void initState() {
    super.initState();
    _pool = ParticlePool(salt: widget.salt);
    _ticker = createTicker(_onTick);
    _syncProps();
  }

  @override
  void didUpdateWidget(covariant NvParticles oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.salt != widget.salt) {
      _pool = ParticlePool(salt: widget.salt);
    }
    _syncProps();
  }

  void _syncProps() {
    final p = widget.props;
    final bursted = _pool.syncConfig(
      p,
      _lastSize.width,
      _lastSize.height,
      forceReducedMotion: _systemReducedMotion(),
    );
    if (bursted) {
      _lastElapsed = null;
      if (p.mode == NvEmissionMode.burst) {
        _hadActiveBurst = true;
      }
      _repaint.trigger();
    }
    _updateTicker();
  }

  void _updateTicker() {
    final ticker = _ticker;
    if (ticker == null) return;
    final p = widget.props;
    final shouldRun = widget.liveTickerEnabled &&
        !p.paused &&
        (_pool.isActive || (p.mode == NvEmissionMode.stream && p.birthRate > 0.0));
    if (shouldRun) {
      if (!ticker.isActive) {
        _lastElapsed = null;
        ticker.start();
      }
    } else if (ticker.isActive) {
      ticker.stop();
      _lastElapsed = null;
    }
  }

  void _onTick(Duration elapsed) {
    final dtS = _lastElapsed == null
        ? 0.016
        : ((elapsed - _lastElapsed!).inMicroseconds * 1e-6).clamp(0.0, 1.0);
    _lastElapsed = elapsed;
    final p = widget.props;
    final active = _pool.step(
      p,
      dtS,
      _lastSize.width,
      _lastSize.height,
      forceReducedMotion: _systemReducedMotion(),
    );
    _repaint.trigger();
    if (!active) {
      _ticker?.stop();
      _lastElapsed = null;
      if (_hadActiveBurst && !p.paused && p.mode == NvEmissionMode.burst && _pool.activeCount == 0) {
        _hadActiveBurst = false;
        widget.onBurstComplete?.call();
      }
    }
  }

  @override
  void dispose() {
    _ticker?.dispose();
    _ticker = null;
    _repaint.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final overlay = IgnorePointer(
      child: LayoutBuilder(
        builder: (context, constraints) {
          final w = constraints.hasBoundedWidth && constraints.maxWidth > 0
              ? constraints.maxWidth
              : _lastSize.width;
          final h = constraints.hasBoundedHeight && constraints.maxHeight > 0
              ? constraints.maxHeight
              : _lastSize.height;
          if (w != _lastSize.width || h != _lastSize.height) {
            _lastSize = Size(w, h);
          }
          return CustomPaint(
            painter: _StandaloneParticlesPainter(
              pool: _pool,
              canvasPainter: _canvasPainter,
              clipToBounds: widget.props.clipToBounds,
              repaint: _repaint,
            ),
            size: Size.infinite,
          );
        },
      ),
    );
    final child = widget.child;
    if (child == null) return overlay;
    return Stack(
      fit: StackFit.passthrough,
      children: <Widget>[
        child,
        Positioned.fill(child: overlay),
      ],
    );
  }
}

final class _RepaintSignal extends ChangeNotifier {
  void trigger() => notifyListeners();
}

final class _StandaloneParticlesPainter extends CustomPainter {
  _StandaloneParticlesPainter({
    required this.pool,
    required this.canvasPainter,
    required this.clipToBounds,
    required Listenable repaint,
  }) : super(repaint: repaint);

  final ParticlePool pool;
  final ParticleCanvasPainter canvasPainter;
  final bool clipToBounds;

  @override
  void paint(Canvas canvas, Size size) {
    final count = pool.activeCount;
    if (count == 0) return;
    canvas.save();
    if (clipToBounds) {
      canvas.clipRect(Offset.zero & size);
    }
    canvasPainter.paintPool(canvas, pool, count);
    canvas.restore();
  }

  @override
  bool shouldRepaint(covariant _StandaloneParticlesPainter oldDelegate) =>
      oldDelegate.pool != pool || oldDelegate.clipToBounds != clipToBounds;
}
