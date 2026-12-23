import 'package:nativeview_particles_dart/nativeview_particles_dart.dart';
import 'package:test/test.dart';

void main() {
  test('ParticlePool spawns deterministic bursts and returns idle after expiry', () {
    final props = ParticlesProps(
      shape: NvParticleShape.confetti,
      emitterShape: NvEmitterShape.line,
      mode: NvEmissionMode.burst,
      burstSeq: 1,
      count: 64,
      lifetimeMs: 500,
    );
    final a = ParticlePool(salt: 11);
    final b = ParticlePool(salt: 11);
    expect(a.isActive, isFalse);
    expect(a.syncConfig(props, 320, 240), isTrue);
    expect(b.syncConfig(props, 320, 240), isTrue);
    expect(a.activeCount, 64);
    expect(a.isActive, isTrue);

    for (var i = 0; i < 8; i++) {
      a.step(props, 1.0 / 60.0, 320, 240);
      b.step(props, 1.0 / 60.0, 320, 240);
    }
    expect(a.activeCount, b.activeCount);
    expect(a.x[0], b.x[0]);
    expect(a.y[0], b.y[0]);

    for (var i = 0; i < 80; i++) {
      a.step(props, 1.0 / 60.0, 320, 240);
    }
    expect(a.activeCount, 0);
    expect(a.isActive, isFalse);
  });

  test('Reduced motion caps particle count and spawns stationary sparkles', () {
    final props = ParticlesProps(
      flags: NvParticlesPolicy.particlesFlagReducedMotion,
      burstSeq: 1,
      count: 100,
    );
    final pool = ParticlePool();
    pool.syncConfig(props, 300, 200);
    expect(pool.activeCount, NvParticlesPolicy.particlesReducedMotionMaxCount);
    final x0 = pool.x[0];
    final y0 = pool.y[0];
    pool.step(props, 0.016, 300, 200);
    expect(pool.shape[0], NvParticleShape.sparkle);
    expect(pool.x[0], x0);
    expect(pool.y[0], y0);
  });

  test('Preset constructors use single-source policy palettes and copyWith preserves fields', () {
    final confetti = ParticlesProps.confetti(burstSeq: 2);
    expect(confetti.shape, NvParticleShape.confetti);
    expect(confetti.count, 72);
    expect(confetti.palette[0], NvParticlesPolicy.particlesConfettiPaletteRgba[0]);

    final sparkles = ParticlesProps.sparkles(burstSeq: 1);
    expect(sparkles.shape, NvParticleShape.sparkle);
    expect(sparkles.palette[0], NvParticlesPolicy.particlesSparklePaletteRgba[0]);

    final coins = ParticlesProps.coinBurst(burstSeq: 3);
    expect(coins.shape, NvParticleShape.circle);
    expect(coins.palette[0], NvParticlesPolicy.particlesCoinPaletteRgba[0]);

    final updated = coins.copyWith(burstSeq: 4, flags: NvParticlesPolicy.particlesFlagClipToBounds);
    expect(updated.burstSeq, 4);
    expect(updated.clipToBounds, isTrue);
  });
}
