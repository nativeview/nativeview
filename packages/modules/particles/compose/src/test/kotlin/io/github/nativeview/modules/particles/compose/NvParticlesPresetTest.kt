package io.github.nativeview.modules.particles.compose

import io.github.nativeview.modules.particles.generated.NvParticlesPolicy
import io.github.nativeview.modules.particles.generated.NvParticlesTables
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

final class NvParticlesPresetTest {
    @Test
    fun presetConversionAppliesFlagsAndBurstSeq() {
        val props = NvParticlesPreset.Confetti.toProps(
            burstSeq = 3,
            reducedMotion = true,
            clipToBounds = true,
        )
        assertEquals(NvParticlesTables.Values.ParticleShape.CONFETTI, props.shape)
        assertEquals(3, props.burstSeq)
        assertTrue(props.isReducedMotion())
        assertTrue(props.clipsToBounds())
        assertEquals(
            NvParticlesPolicy.PARTICLES_FLAG_REDUCED_MOTION or NvParticlesPolicy.PARTICLES_FLAG_CLIP_TO_BOUNDS,
            props.flags,
        )
    }

    @Test
    fun allPresetsProduceDistinctShapes() {
        assertEquals(NvParticlesTables.Values.ParticleShape.CONFETTI, NvParticlesPreset.Confetti.toProps().shape)
        assertEquals(NvParticlesTables.Values.ParticleShape.SPARKLE, NvParticlesPreset.Sparkles.toProps().shape)
        assertEquals(NvParticlesTables.Values.ParticleShape.STAR, NvParticlesPreset.CelebrationBurst.toProps().shape)
        assertEquals(NvParticlesTables.Values.ParticleShape.CIRCLE, NvParticlesPreset.CoinBurst.toProps().shape)
    }
}
