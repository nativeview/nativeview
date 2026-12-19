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

  static Uint32List defaultPalette() {
    final out = Uint32List(NvParticlesPolicy.particlesMaxPaletteColors);
    out[0] = 0xFF5E3FF4;
    out[1] = 0xFF24BFFB;
    out[2] = 0xFF81B910;
    out[3] = 0xFFF8BD38;
    out[4] = 0xFFF755A8;
    out[5] = 0xFF1673F9;
    return out;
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
