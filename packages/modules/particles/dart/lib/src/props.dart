import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_particles_policy.generated.dart';
import 'nv_particles_tables.generated.dart';

double _clampFinite(double v, double lo, double hi, double fallback) {
  if (!v.isFinite) return fallback;
  if (v < lo) return lo;
  if (v > hi) return hi;
  return v;
}

/// Built-in particle emitter presets matching Rust `ParticleSpec`.
enum NvParticlesPreset {
  confetti,
  sparkles,
  celebrationBurst,
  coinBurst,
}

/// Decoded `nv.particles` row backed by single-source [NvParticlesPolicy] bounds and defaults.
final class ParticlesProps {
  ParticlesProps({
    this.shape = NvParticleShape.confetti,
    this.emitterShape = NvEmitterShape.point,
    this.mode = NvEmissionMode.burst,
    this.flags = 0,
    this.burstSeq = 0,
    int count = NvParticlesPolicy.particlesDefaultCount,
    double? birthRate,
    int lifetimeMs = NvParticlesPolicy.particlesDefaultLifetimeMs,
    double? velocity,
    double? spreadDeg,
    double directionDeg = -90.0,
    double? gravity,
    double? drag,
    double? spinSpeedDeg,
    double? scale,
    double originX = 0.5,
    double originY = 0.5,
    int paletteLen = NvParticlesPolicy.particlesMaxPaletteColors,
    Uint32List? palette,
  })  : count = count.clamp(1, NvParticlesPolicy.particlesMaxPoolCapacity),
        birthRate = _clampFinite(
          birthRate ?? NvParticlesPolicy.particlesDefaultBirthRate.toDouble(),
          0.0,
          512.0,
          NvParticlesPolicy.particlesDefaultBirthRate.toDouble(),
        ),
        lifetimeS = lifetimeMs.clamp(100, 15000) * 0.001,
        velocity = _clampFinite(
          velocity ?? NvParticlesPolicy.particlesDefaultVelocityPx.toDouble(),
          0.0,
          2400.0,
          NvParticlesPolicy.particlesDefaultVelocityPx.toDouble(),
        ),
        spreadRad = _clampFinite(
              spreadDeg ?? NvParticlesPolicy.particlesDefaultSpreadDeg.toDouble(),
              0.0,
              360.0,
              NvParticlesPolicy.particlesDefaultSpreadDeg.toDouble(),
            ) *
            (math.pi / 180.0),
        directionRad = (directionDeg.isFinite ? directionDeg : -90.0) * (math.pi / 180.0),
        gravity = _clampFinite(
          gravity ?? NvParticlesPolicy.particlesDefaultGravityPx.toDouble(),
          -2000.0,
          4000.0,
          NvParticlesPolicy.particlesDefaultGravityPx.toDouble(),
        ),
        drag = _clampFinite(
          drag ?? (NvParticlesPolicy.particlesDefaultDragPct / 100.0),
          0.0,
          12.0,
          NvParticlesPolicy.particlesDefaultDragPct / 100.0,
        ),
        spinSpeedRad = _clampFinite(
              spinSpeedDeg ?? NvParticlesPolicy.particlesDefaultSpinDeg.toDouble(),
              0.0,
              2160.0,
              NvParticlesPolicy.particlesDefaultSpinDeg.toDouble(),
            ) *
            (math.pi / 180.0),
        scale = _clampFinite(
          scale ?? (NvParticlesPolicy.particlesDefaultScalePct / 100.0),
          0.2,
          6.0,
          NvParticlesPolicy.particlesDefaultScalePct / 100.0,
        ),
        originX = _clampFinite(originX, 0.0, 1.0, 0.5),
        originY = _clampFinite(originY, 0.0, 1.0, 0.5),
        paletteLen = paletteLen.clamp(1, NvParticlesPolicy.particlesMaxPaletteColors),
        palette = palette ?? defaultPalette();

  final int shape;
  final int emitterShape;
  final int mode;
  final int flags;
  final int burstSeq;
  final int count;
  final double birthRate;
  final double lifetimeS;
  final double velocity;
  final double spreadRad;
  final double directionRad;
  final double gravity;
  final double drag;
  final double spinSpeedRad;
  final double scale;
  final double originX;
  final double originY;
  final int paletteLen;
  final Uint32List palette;

  bool get reducedMotion => (flags & NvParticlesPolicy.particlesFlagReducedMotion) != 0;
  bool get paused => (flags & NvParticlesPolicy.particlesFlagPaused) != 0;
  bool get clipToBounds => (flags & NvParticlesPolicy.particlesFlagClipToBounds) != 0;

  static Uint32List _fromPolicyPalette(List<int> raw) {
    final out = Uint32List(NvParticlesPolicy.particlesMaxPaletteColors);
    final n = raw.length < out.length ? raw.length : out.length;
    for (var i = 0; i < n; i++) {
      out[i] = raw[i] & 0xFFFFFFFF;
    }
    return out;
  }

  static Uint32List confettiPalette() =>
      _fromPolicyPalette(NvParticlesPolicy.particlesConfettiPaletteRgba);

  static Uint32List sparklePalette() =>
      _fromPolicyPalette(NvParticlesPolicy.particlesSparklePaletteRgba);

  static Uint32List coinPalette() =>
      _fromPolicyPalette(NvParticlesPolicy.particlesCoinPaletteRgba);

  static Uint32List defaultPalette() => confettiPalette();

  factory ParticlesProps.confetti({
    int burstSeq = 0,
    int count = 72,
    int mode = NvEmissionMode.burst,
    int flags = 0,
  }) =>
      ParticlesProps(
        shape: NvParticleShape.confetti,
        emitterShape: NvEmitterShape.line,
        mode: mode,
        flags: flags,
        burstSeq: burstSeq,
        count: count,
        birthRate: 28.0,
        lifetimeMs: 1700,
        velocity: 380.0,
        spreadDeg: 72.0,
        directionDeg: -90.0,
        gravity: 460.0,
        drag: 1.35,
        spinSpeedDeg: 300.0,
        scale: 1.05,
        originX: 0.5,
        originY: 0.72,
        paletteLen: NvParticlesPolicy.particlesMaxPaletteColors,
        palette: confettiPalette(),
      );

  factory ParticlesProps.sparkles({
    int burstSeq = 0,
    int count = 48,
    int mode = NvEmissionMode.burst,
    int flags = 0,
  }) =>
      ParticlesProps(
        shape: NvParticleShape.sparkle,
        emitterShape: NvEmitterShape.circle,
        mode: mode,
        flags: flags,
        burstSeq: burstSeq,
        count: count,
        birthRate: 20.0,
        lifetimeMs: 1250,
        velocity: 110.0,
        spreadDeg: 360.0,
        directionDeg: -90.0,
        gravity: -25.0,
        drag: 1.8,
        spinSpeedDeg: 140.0,
        scale: 1.15,
        originX: 0.5,
        originY: 0.5,
        paletteLen: NvParticlesPolicy.particlesMaxPaletteColors,
        palette: sparklePalette(),
      );

  factory ParticlesProps.celebrationBurst({
    int burstSeq = 0,
    int count = 96,
    int mode = NvEmissionMode.burst,
    int flags = 0,
  }) =>
      ParticlesProps(
        shape: NvParticleShape.star,
        emitterShape: NvEmitterShape.point,
        mode: mode,
        flags: flags,
        burstSeq: burstSeq,
        count: count,
        birthRate: 36.0,
        lifetimeMs: 1600,
        velocity: 340.0,
        spreadDeg: 360.0,
        directionDeg: -90.0,
        gravity: 300.0,
        drag: 1.1,
        spinSpeedDeg: 260.0,
        scale: 1.1,
        originX: 0.5,
        originY: 0.48,
        paletteLen: NvParticlesPolicy.particlesMaxPaletteColors,
        palette: confettiPalette(),
      );

  factory ParticlesProps.coinBurst({
    int burstSeq = 0,
    int count = 40,
    int mode = NvEmissionMode.burst,
    int flags = 0,
  }) =>
      ParticlesProps(
        shape: NvParticleShape.circle,
        emitterShape: NvEmitterShape.point,
        mode: mode,
        flags: flags,
        burstSeq: burstSeq,
        count: count,
        birthRate: 18.0,
        lifetimeMs: 1450,
        velocity: 420.0,
        spreadDeg: 56.0,
        directionDeg: -90.0,
        gravity: 680.0,
        drag: 0.65,
        spinSpeedDeg: 220.0,
        scale: 1.15,
        originX: 0.5,
        originY: 0.75,
        paletteLen: NvParticlesPolicy.particlesMaxPaletteColors,
        palette: coinPalette(),
      );

  factory ParticlesProps.preset(
    NvParticlesPreset preset, {
    int burstSeq = 0,
    int mode = NvEmissionMode.burst,
    int flags = 0,
  }) {
    switch (preset) {
      case NvParticlesPreset.confetti:
        return ParticlesProps.confetti(burstSeq: burstSeq, mode: mode, flags: flags);
      case NvParticlesPreset.sparkles:
        return ParticlesProps.sparkles(burstSeq: burstSeq, mode: mode, flags: flags);
      case NvParticlesPreset.celebrationBurst:
        return ParticlesProps.celebrationBurst(burstSeq: burstSeq, mode: mode, flags: flags);
      case NvParticlesPreset.coinBurst:
        return ParticlesProps.coinBurst(burstSeq: burstSeq, mode: mode, flags: flags);
    }
  }

  ParticlesProps copyWith({
    int? mode,
    int? flags,
    int? burstSeq,
    int? count,
    int? lifetimeMs,
  }) {
    const radToDeg = 180.0 / math.pi;
    return ParticlesProps(
      shape: shape,
      emitterShape: emitterShape,
      mode: mode ?? this.mode,
      flags: flags ?? this.flags,
      burstSeq: burstSeq ?? this.burstSeq,
      count: count ?? this.count,
      birthRate: birthRate,
      lifetimeMs: lifetimeMs ?? (lifetimeS * 1000.0).round(),
      velocity: velocity,
      spreadDeg: spreadRad * radToDeg,
      directionDeg: directionRad * radToDeg,
      gravity: gravity,
      drag: drag,
      spinSpeedDeg: spinSpeedRad * radToDeg,
      scale: scale,
      originX: originX,
      originY: originY,
      paletteLen: paletteLen,
      palette: palette,
    );
  }

  static ParticlesProps decode(TableReader table, int row) {
    final pal = Uint32List(NvParticlesPolicy.particlesMaxPaletteColors);
    pal[0] = table.color(row, ParticlesTable.color0)?.packed ?? 0xFF5E3FF4;
    pal[1] = table.color(row, ParticlesTable.color1)?.packed ?? 0xFF24BFFB;
    pal[2] = table.color(row, ParticlesTable.color2)?.packed ?? 0xFF81B910;
    pal[3] = table.color(row, ParticlesTable.color3)?.packed ?? 0xFFF8BD38;
    pal[4] = table.color(row, ParticlesTable.color4)?.packed ?? 0xFFF755A8;
    pal[5] = table.color(row, ParticlesTable.color5)?.packed ?? 0xFF1673F9;
    return ParticlesProps(
      shape: table.enumValue(row, ParticlesTable.shape),
      emitterShape: table.enumValue(row, ParticlesTable.emitterShape),
      mode: table.enumValue(row, ParticlesTable.mode),
      flags: table.u32(row, ParticlesTable.particleFlags),
      burstSeq: table.u32(row, ParticlesTable.burstSeq),
      count: table.u32(row, ParticlesTable.count),
      birthRate: table.f32(row, ParticlesTable.birthRate),
      lifetimeMs: table.u32(row, ParticlesTable.lifetimeMs),
      velocity: table.f32(row, ParticlesTable.velocity),
      spreadDeg: table.f32(row, ParticlesTable.spreadDeg),
      directionDeg: table.f32(row, ParticlesTable.directionDeg),
      gravity: table.f32(row, ParticlesTable.gravity),
      drag: table.f32(row, ParticlesTable.drag),
      spinSpeedDeg: table.f32(row, ParticlesTable.spinSpeed),
      scale: table.f32(row, ParticlesTable.scale),
      originX: table.f32(row, ParticlesTable.originX),
      originY: table.f32(row, ParticlesTable.originY),
      paletteLen: table.u32(row, ParticlesTable.paletteLen),
      palette: pal,
    );
  }
}
