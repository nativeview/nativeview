package io.github.nativeview.android

import android.graphics.Shader
import io.github.nativeview.host.generated.NvFilterListView
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.nio.ByteOrder

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvFilterEffectsTest {
    @Before
    fun resetCache() {
        NvFilterEffects.clearCache()
    }

    private data class Stage(val kind: Int, val f: FloatArray, val color: Int = 0)

    private fun encodeStages(vararg stages: Stage): NvFilterListView {
        val wordCount = 4 + stages.size * 22
        val buf = ByteBuffer.allocate(wordCount * 4).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(0) // function_count
        buf.putInt(stages.size)
        buf.putInt(4) // stage_offset
        buf.putInt(0) // material_hint
        for (s in stages) {
            buf.putInt(s.kind)
            for (k in 0 until 20) {
                val v = if (k < s.f.size) s.f[k] else 0f
                buf.putInt(java.lang.Float.floatToRawIntBits(v))
            }
            buf.putInt(s.color)
        }
        buf.flip()
        return requireNotNull(NvFilterListView.decode(buf))
    }

    @Test
    fun stageCacheKeyIsDeterministicCanonicalizesNegZeroAndDistinguishesParams() {
        val a = encodeStages(Stage(NvRuntimeAbi.FILTER_STAGE_BLUR, floatArrayOf(4f)))
        val b = encodeStages(Stage(NvRuntimeAbi.FILTER_STAGE_BLUR, floatArrayOf(4f)))
        assertEquals(
            NvFilterEffects.stageCacheKey(a, 2f, Shader.TileMode.DECAL),
            NvFilterEffects.stageCacheKey(b, 2f, Shader.TileMode.DECAL),
        )

        // -0.0f vs +0.0f in shadow offsets and spread must map to the identical hash.
        val posZero = encodeStages(
            Stage(NvRuntimeAbi.FILTER_STAGE_DROP_SHADOW, floatArrayOf(0f, 0f, 3f, 0f), 0xFF000000.toInt()),
        )
        val negZero = encodeStages(
            Stage(NvRuntimeAbi.FILTER_STAGE_DROP_SHADOW, floatArrayOf(-0f, -0f, 3f, -0f), 0xFF000000.toInt()),
        )
        assertEquals(
            NvFilterEffects.stageCacheKey(posZero, 1f, Shader.TileMode.DECAL),
            NvFilterEffects.stageCacheKey(negZero, 1f, Shader.TileMode.DECAL),
        )

        // Distinct NaN bit payloads must canonicalize to the same cache key.
        val nanA = java.lang.Float.intBitsToFloat(0x7FC00001)
        val nanB = java.lang.Float.intBitsToFloat(0x7FC0BEEF)
        assertEquals(
            NvFilterEffects.stageCacheKey(a, nanA, Shader.TileMode.DECAL),
            NvFilterEffects.stageCacheKey(a, nanB, Shader.TileMode.DECAL),
        )

        // Density, TileMode, and stage params must produce distinct cache keys.
        assertNotEquals(
            NvFilterEffects.stageCacheKey(a, 2f, Shader.TileMode.DECAL),
            NvFilterEffects.stageCacheKey(a, 3f, Shader.TileMode.DECAL),
        )
        assertNotEquals(
            NvFilterEffects.stageCacheKey(a, 2f, Shader.TileMode.DECAL),
            NvFilterEffects.stageCacheKey(a, 2f, Shader.TileMode.CLAMP),
        )
        val otherSigma = encodeStages(Stage(NvRuntimeAbi.FILTER_STAGE_BLUR, floatArrayOf(5f)))
        assertNotEquals(
            NvFilterEffects.stageCacheKey(a, 2f, Shader.TileMode.DECAL),
            NvFilterEffects.stageCacheKey(otherSigma, 2f, Shader.TileMode.DECAL),
        )
    }

    @Test
    fun renderEffectCachesByStageHashDensityAndTileAndEvictsLru() {
        val empty = encodeStages()
        assertNull(NvFilterEffects.renderEffect(empty, 2f))
        assertEquals(0, NvFilterEffects.cacheSize())

        val invert = floatArrayOf(
            -1f, 0f, 0f, 0f, 1f,
            0f, -1f, 0f, 0f, 1f,
            0f, 0f, -1f, 0f, 1f,
            0f, 0f, 0f, 1f, 0f,
        )
        val chain1 = encodeStages(
            Stage(NvRuntimeAbi.FILTER_STAGE_BLUR, floatArrayOf(4f)),
            Stage(NvRuntimeAbi.FILTER_STAGE_MATRIX, invert),
            Stage(NvRuntimeAbi.FILTER_STAGE_DROP_SHADOW, floatArrayOf(2f, 4f, 3f, 0f), 0x80000000.toInt()),
        )
        val chain2 = encodeStages(
            Stage(NvRuntimeAbi.FILTER_STAGE_BLUR, floatArrayOf(4f)),
            Stage(NvRuntimeAbi.FILTER_STAGE_MATRIX, invert),
            Stage(NvRuntimeAbi.FILTER_STAGE_DROP_SHADOW, floatArrayOf(2f, 4f, 3f, 0f), 0x80000000.toInt()),
        )

        val e1 = NvFilterEffects.renderEffect(chain1, 2f, Shader.TileMode.DECAL)
        val e2 = NvFilterEffects.renderEffect(chain2, 2f, Shader.TileMode.DECAL)
        assertNotNull(e1)
        assertSame("identical stages + density + tile must reuse cached RenderEffect", e1, e2)
        assertEquals(1, NvFilterEffects.cacheSize())

        // Backdrop CLAMP tile mode must not alias DECAL content filter.
        val backdrop = NvFilterEffects.renderEffect(chain1, 2f, Shader.TileMode.CLAMP)
        assertNotNull(backdrop)
        assertNotSame(e1, backdrop)
        assertEquals(2, NvFilterEffects.cacheSize())

        // Fill past MAX_RENDER_EFFECT_CACHE and verify LRU cap holds cleanly.
        val cap = NvFilterEffects.maxCacheSize()
        for (i in 1..(cap + 32)) {
            val s = encodeStages(Stage(NvRuntimeAbi.FILTER_STAGE_BLUR, floatArrayOf(2f + i * 0.25f)))
            assertNotNull(NvFilterEffects.renderEffect(s, 1f, Shader.TileMode.DECAL))
        }
        assertTrue(
            "cache size ${NvFilterEffects.cacheSize()} must not exceed cap $cap",
            NvFilterEffects.cacheSize() <= cap,
        )

        NvFilterEffects.clearCache()
        assertEquals(0, NvFilterEffects.cacheSize())
        val rebuilt = NvFilterEffects.renderEffect(chain1, 2f, Shader.TileMode.DECAL)
        assertNotNull(rebuilt)
        assertNotSame("clearCache must force fresh RenderEffect construction", e1, rebuilt)
    }

    @Test
    fun composedMatrixMultipliesMatrixStagesAndScalesBias() {
        val invert = floatArrayOf(
            -1f, 0f, 0f, 0f, 1f,
            0f, -1f, 0f, 0f, 1f,
            0f, 0f, -1f, 0f, 1f,
            0f, 0f, 0f, 1f, 0f,
        )
        val stages = encodeStages(Stage(NvRuntimeAbi.FILTER_STAGE_MATRIX, invert))
        val m = NvFilterEffects.composedMatrix(stages)
        assertNotNull(m)
        assertEquals(-1f, m!![0], 1e-4f)
        assertEquals(255f, m[4], 1e-3f)
        assertEquals(255f, m[9], 1e-3f)
        assertEquals(255f, m[14], 1e-3f)
    }
}
