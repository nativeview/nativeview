import 'dart:math' as math;
import 'dart:typed_data';

import 'nv_particles_policy.generated.dart';
import 'nv_particles_tables.generated.dart';
import 'props.dart';

/// Fixed-capacity (`512`) Structure-of-Arrays zero-allocation particle simulation pool for Dart &
/// Flutter. All particle state lives in preallocated typed-data buffers.
final class ParticlePool {
  ParticlePool({int salt = 0})
      : _salt = salt & 0xFFFFFFFF,
        _rng = ((salt ^ 0x9E3779B9) & 0xFFFFFFFF) | 1;

  static const int capacity = NvParticlesPolicy.particlesMaxPoolCapacity;
  static const double _maxDtS = NvParticlesPolicy.particlesMaxDtMs * 0.001;
  static const double _baseSize = NvParticlesPolicy.particlesBaseSizePx * 1.0;

  final Float32List x = Float32List(capacity);
  final Float32List y = Float32List(capacity);
  final Float32List vx = Float32List(capacity);
  final Float32List vy = Float32List(capacity);
  final Float32List age = Float32List(capacity);
  final Float32List maxAge = Float32List(capacity);
  final Float32List rotation = Float32List(capacity);
  final Float32List angularVel = Float32List(capacity);
  final Float32List tumblePhase = Float32List(capacity);
  final Float32List tumbleVel = Float32List(capacity);
  final Float32List size = Float32List(capacity);
  final Uint8List shape = Uint8List(capacity);
  final Uint8List reduced = Uint8List(capacity);
  final Uint32List color = Uint32List(capacity);

  final int _salt;
  int _rng;
  int _active = 0;
  int _lastBurstSeq = 0;
  double _streamAcc = 0.0;
  bool _streaming = false;
  bool _paused = false;

  int get activeCount => _active;
  int get lastBurstSeq => _lastBurstSeq;

  /// `false` when zero particles are live and streaming is inactive/paused (0 Hz at rest).
  bool get isActive => !_paused && (_active > 0 || _streaming);

  void reset() {
    _active = 0;
    _lastBurstSeq = 0;
    _streamAcc = 0.0;
    _streaming = false;
    _paused = false;
  }

  double progressAt(int i) {
    final m = maxAge[i];
    if (m <= 0.0) return 1.0;
    final t = age[i] / m;
    return t < 0.0 ? 0.0 : (t > 1.0 ? 1.0 : t);
  }

  double alphaAt(int i) {
    final t = progressAt(i);
    if (reduced[i] != 0) {
      final s = math.sin(t * math.pi);
      return (s < 0.0 ? 0.0 : (s > 1.0 ? 1.0 : s)) * 0.92;
    }
    final fadeIn = t < 0.08 ? t / 0.08 : 1.0;
    var fadeOut = 1.0;
    if (t > 0.65) {
      final u = ((t - 0.65) / 0.35).clamp(0.0, 1.0);
      final inv = 1.0 - u;
      fadeOut = inv * inv;
    }
    return (fadeIn * fadeOut).clamp(0.0, 1.0);
  }

  double lifeScaleAt(int i) {
    final t = progressAt(i);
    if (reduced[i] != 0) {
      final s = math.sin(t * math.pi);
      return 0.55 + 0.50 * (s > 0.0 ? s : 0.0);
    }
    final pop = t < 0.10 ? t / 0.10 : 1.0;
    final v = (0.5 + 0.5 * pop) * (1.0 - 0.25 * t * t);
    return v < 0.1 ? 0.1 : v;
  }

  double tumbleScaleXAt(int i) {
    if (reduced[i] != 0 || shape[i] != NvParticleShape.confetti) return 1.0;
    final c = math.cos(tumblePhase[i]).abs();
    return c < 0.15 ? 0.15 : c;
  }

  bool syncConfig(
    ParticlesProps props,
    double width,
    double height, {
    bool forceReducedMotion = false,
  }) {
    _paused = props.paused;
    _streaming = props.mode == NvEmissionMode.stream && props.birthRate > 0.0;
    var bursted = false;
    if (props.burstSeq != _lastBurstSeq) {
      if (props.burstSeq > _lastBurstSeq && props.burstSeq > 0) {
        spawnBurst(props, width, height, forceReducedMotion: forceReducedMotion);
        bursted = true;
      }
      _lastBurstSeq = props.burstSeq;
    }
    return bursted;
  }

  void spawnBurst(
    ParticlesProps props,
    double width,
    double height, {
    bool forceReducedMotion = false,
  }) {
    if (!width.isFinite || !height.isFinite || width <= 0.0 || height <= 0.0) return;
    _rng = (((props.burstSeq * 0x45D9F3B) ^ _salt ^ 0x9E3779B9) & 0xFFFFFFFF) | 1;
    final isReduced = props.reducedMotion || forceReducedMotion;
    var target = props.count;
    if (isReduced && target > NvParticlesPolicy.particlesReducedMotionMaxCount) {
      target = NvParticlesPolicy.particlesReducedMotionMaxCount;
    }
    if (target > capacity) target = capacity;
    for (var i = 0; i < target; i++) {
      _spawnOne(props, width, height, i, isReduced);
    }
  }

  bool step(
    ParticlesProps props,
    double dtS,
    double width,
    double height, {
    bool forceReducedMotion = false,
  }) {
    _paused = props.paused;
    _streaming = props.mode == NvEmissionMode.stream && props.birthRate > 0.0;
    if (_paused) return false;
    final dt = (dtS.isFinite && dtS > 0.0) ? (dtS > _maxDtS ? _maxDtS : dtS) : 0.0;
    final isReduced = props.reducedMotion || forceReducedMotion;

    if (dt > 0.0) {
      if (_streaming && width > 0.0 && height > 0.0) {
        final rate = isReduced ? math.min(props.birthRate, 8.0) : props.birthRate;
        _streamAcc += rate * dt;
        final n = math.min(_streamAcc.floor(), 32);
        if (n > 0) {
          _streamAcc -= n;
          for (var i = 0; i < n; i++) {
            _spawnOne(props, width, height, i, isReduced);
          }
        }
      } else {
        _streamAcc = 0.0;
      }

      final damp = props.drag > 0.0 ? math.exp(-props.drag * dt) : 1.0;
      final gravDt = props.gravity * dt;
      var i = 0;
      while (i < _active) {
        final nextAge = age[i] + dt;
        age[i] = nextAge;
        if (nextAge >= maxAge[i]) {
          _active -= 1;
          if (i < _active) _copySlot(_active, i);
          continue;
        }
        if (reduced[i] == 0) {
          final nvx = vx[i] * damp;
          final nvy = vy[i] * damp + gravDt;
          vx[i] = nvx;
          vy[i] = nvy;
          x[i] += nvx * dt;
          y[i] += nvy * dt;
          rotation[i] += angularVel[i] * dt;
          tumblePhase[i] += tumbleVel[i] * dt;
        } else {
          rotation[i] += angularVel[i] * dt * 0.15;
        }
        i += 1;
      }
    }
    return isActive;
  }

  int _nextU32() {
    var s = _rng;
    s ^= (s << 13) & 0xFFFFFFFF;
    s ^= (s >> 17) & 0xFFFFFFFF;
    s ^= (s << 5) & 0xFFFFFFFF;
    _rng = s == 0 ? 1 : s;
    return _rng;
  }

  double _nextUnit() => (_nextU32() & 0xFFFFFF) / 16777216.0;
  double _nextSigned() => _nextUnit() * 2.0 - 1.0;

  void _copySlot(int from, int to) {
    x[to] = x[from];
    y[to] = y[from];
    vx[to] = vx[from];
    vy[to] = vy[from];
    age[to] = age[from];
    maxAge[to] = maxAge[from];
    rotation[to] = rotation[from];
    angularVel[to] = angularVel[from];
    tumblePhase[to] = tumblePhase[from];
    tumbleVel[to] = tumbleVel[from];
    size[to] = size[from];
    shape[to] = shape[from];
    reduced[to] = reduced[from];
    color[to] = color[from];
  }

  void _spawnOne(ParticlesProps props, double w, double h, int idx, bool isReduced) {
    int slot;
    if (_active < capacity) {
      slot = _active++;
    } else {
      slot = 0;
      var maxP = -1.0;
      for (var k = 0; k < _active; k++) {
        final p = progressAt(k);
        if (p > maxP) {
          maxP = p;
          slot = k;
        }
      }
    }

    double px = props.originX * w;
    double py = props.originY * h;
    if (isReduced) {
      px = (0.12 + _nextUnit() * 0.76) * w;
      py = (0.14 + _nextUnit() * 0.72) * h;
    } else {
      switch (props.emitterShape) {
        case NvEmitterShape.line:
          px += _nextSigned() * (w * 0.40);
        case NvEmitterShape.rect:
          px = _nextUnit() * w;
          py = _nextUnit() * h;
        case NvEmitterShape.circle:
          final r = math.min(w, h) * 0.35 * math.sqrt(_nextUnit());
          final th = _nextUnit() * (math.pi * 2.0);
          px += math.cos(th) * r;
          py += math.sin(th) * r;
        default:
          break;
      }
    }

    var pvx = 0.0;
    var pvy = 0.0;
    if (!isReduced) {
      final angle = props.directionRad + _nextSigned() * (props.spreadRad * 0.5);
      final speed = props.velocity * (0.55 + _nextUnit() * 0.75);
      pvx = math.cos(angle) * speed;
      pvy = math.sin(angle) * speed;
    }

    final life = math.max(0.12, props.lifetimeS * (0.72 + _nextUnit() * 0.56));
    final sz = _baseSize * props.scale * (0.70 + _nextUnit() * 0.65);
    final c = props.palette[(idx + _nextU32()) % props.paletteLen];

    x[slot] = px;
    y[slot] = py;
    vx[slot] = pvx;
    vy[slot] = pvy;
    age[slot] = 0.0;
    maxAge[slot] = life;
    rotation[slot] = _nextUnit() * (math.pi * 2.0);
    angularVel[slot] = _nextSigned() * props.spinSpeedRad * 1.4;
    tumblePhase[slot] = _nextUnit() * (math.pi * 2.0);
    tumbleVel[slot] = (0.6 + _nextUnit() * 1.2) * math.max(props.spinSpeedRad, 3.5);
    size[slot] = sz;
    shape[slot] = isReduced ? NvParticleShape.sparkle : props.shape;
    reduced[slot] = isReduced ? 1 : 0;
    color[slot] = c;
  }
}
