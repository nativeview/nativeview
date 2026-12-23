package io.github.nativeview.modules.particles;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.nativeview.modules.particles.generated.NvParticlesPolicy;
import io.github.nativeview.modules.particles.generated.NvParticlesTables;
import org.junit.jupiter.api.Test;

final class ParticlePoolTest {
    @Test
    void burstIsDeterministicAndReturnsIdleAfterExpiry() {
        final ParticlesProps props = new ParticlesProps(
                NvParticlesTables.Values.ParticleShape.CONFETTI,
                NvParticlesTables.Values.EmitterShape.LINE,
                NvParticlesTables.Values.EmissionMode.BURST,
                0,
                1,
                64,
                24.0f,
                500,
                340.0f,
                70.0f,
                -90.0f,
                420.0f,
                1.2f,
                240.0f,
                1.0f,
                0.5f,
                0.5f,
                6,
                ParticlesProps.defaultPalette());

        final ParticlePool a = new ParticlePool(7);
        final ParticlePool b = new ParticlePool(7);
        assertFalse(a.isActive());
        assertTrue(a.syncConfig(props, 320.0f, 240.0f, false));
        assertTrue(b.syncConfig(props, 320.0f, 240.0f, false));
        assertEquals(64, a.activeCount());
        assertTrue(a.isActive());

        for (int i = 0; i < 8; i++) {
            a.step(props, 1.0f / 60.0f, 320.0f, 240.0f, false);
            b.step(props, 1.0f / 60.0f, 320.0f, 240.0f, false);
        }
        assertEquals(a.activeCount(), b.activeCount());
        assertEquals(a.x[0], b.x[0], 1e-6f);
        assertEquals(a.y[0], b.y[0], 1e-6f);

        for (int i = 0; i < 80; i++) {
            a.step(props, 1.0f / 60.0f, 320.0f, 240.0f, false);
        }
        assertEquals(0, a.activeCount());
        assertFalse(a.isActive());
    }

    @Test
    void reducedMotionCapsCountAndDisablesVelocity() {
        final ParticlesProps props = new ParticlesProps(
                NvParticlesTables.Values.ParticleShape.CONFETTI,
                NvParticlesTables.Values.EmitterShape.POINT,
                NvParticlesTables.Values.EmissionMode.BURST,
                NvParticlesPolicy.PARTICLES_FLAG_REDUCED_MOTION,
                1,
                100,
                24.0f,
                800,
                340.0f,
                70.0f,
                -90.0f,
                420.0f,
                1.2f,
                240.0f,
                1.0f,
                0.5f,
                0.5f,
                6,
                ParticlesProps.defaultPalette());
        final ParticlePool pool = new ParticlePool(1);
        pool.syncConfig(props, 300.0f, 200.0f, false);
        assertEquals(NvParticlesPolicy.PARTICLES_REDUCED_MOTION_MAX_COUNT, pool.activeCount());
        assertEquals(NvParticlesTables.Values.ParticleShape.SPARKLE, pool.shape[0]);
        final float x0 = pool.x[0];
        final float y0 = pool.y[0];
        pool.step(props, 0.016f, 300.0f, 200.0f, false);
        assertEquals(x0, pool.x[0], 1e-6f);
        assertEquals(y0, pool.y[0], 1e-6f);
    }

    @Test
    void presetFactoriesUsePolicyPalettesAndCopyHelpersWork() {
        final ParticlesProps confetti = ParticlesProps.confetti(2);
        assertEquals(NvParticlesTables.Values.ParticleShape.CONFETTI, confetti.shape);
        assertEquals(72, confetti.count);
        assertEquals(2, confetti.burstSeq);
        assertEquals((int) NvParticlesPolicy.particlesConfettiPaletteRgba(0), confetti.palette[0]);

        final ParticlesProps sparkles = ParticlesProps.sparkles(1);
        assertEquals(NvParticlesTables.Values.ParticleShape.SPARKLE, sparkles.shape);
        assertEquals((int) NvParticlesPolicy.particlesSparklePaletteRgba(0), sparkles.palette[0]);

        final ParticlesProps coins = ParticlesProps.coinBurst(3);
        assertEquals(NvParticlesTables.Values.ParticleShape.CIRCLE, coins.shape);
        assertEquals(680.0f, coins.gravity, 1e-4f);
        assertEquals((int) NvParticlesPolicy.particlesCoinPaletteRgba(0), coins.palette[0]);

        final ParticlesProps next = coins.withBurstSeq(4).withFlags(NvParticlesPolicy.PARTICLES_FLAG_CLIP_TO_BOUNDS);
        assertEquals(4, next.burstSeq);
        assertTrue(next.clipsToBounds());
    }
}
