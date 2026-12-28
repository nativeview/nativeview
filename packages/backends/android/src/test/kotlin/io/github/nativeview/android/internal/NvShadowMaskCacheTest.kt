package io.github.nativeview.android.internal

import android.graphics.Bitmap
import android.graphics.Path
import android.graphics.RectF
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvShadowMaskCacheTest {
    private fun roundRectPath(w: Float, h: Float, r: Float): Path = Path().apply {
        addRoundRect(RectF(0f, 0f, w, h), r, r, Path.Direction.CW)
    }

    @Test
    fun cachesColorAndPositionIndependentAlpha8MasksAndEvictsLru() {
        val cache = NvShadowMaskCache(64 * 1024)
        val p1 = roundRectPath(80f, 40f, 8f)
        val e1 = cache.acquire(80, 40, 8f, false, 4f, 0f, null, p1)
        assertNotNull(e1)
        assertEquals(Bitmap.Config.ALPHA_8, e1!!.bitmap.config)
        assertEquals(0, cache.hits())
        assertEquals(1, cache.misses())

        // Same geometry at a different position / color hits the exact same cached ALPHA_8 bitmap.
        val p1Shifted = Path().apply {
            addRoundRect(RectF(200f, 350f, 280f, 390f), 8f, 8f, Path.Direction.CW)
        }
        val e2 = cache.acquire(80, 40, 8f, false, 4f, 0f, null, p1Shifted)
        assertSame(e1, e2)
        assertEquals(1, cache.hits())
        assertEquals(1, cache.misses())

        // Oversized silhouette bypasses cache cleanly without throwing or thrashing.
        val huge = roundRectPath(600f, 600f, 0f)
        assertNull(cache.acquire(600, 600, 0f, false, 10f, 0f, null, huge))
        assertEquals(1, cache.entryCount())

        // Fill until eviction triggers cleanly — evicted entries must NOT be eagerly recycled
        // (recorded Canvas display lists may still reference them).
        for (i in 1..20) {
            val p = roundRectPath(80f + i, 40f, 8f)
            assertNotNull(cache.acquire(80 + i, 40, 8f, false, 4f, 0f, 2f, null, p))
        }
        assertTrue("expected LRU eviction under tight budget", cache.evictions() > 0)
        assertTrue(cache.currentBytes() <= cache.maxBytes())
        org.junit.Assert.assertFalse("evicted bitmap must not be eagerly recycled", e1.bitmap.isRecycled)

        // Different densities must not alias cached silhouettes, fractional extents must not
        // collide on rounded pixel counts, and non-finite/overflowing inputs return null.
        val d2 = cache.acquire(80, 40, 8f, false, 4f, 0f, 2f, null, p1)
        val d3 = cache.acquire(80, 40, 8f, false, 4f, 0f, 3f, null, p1)
        assertNotNull(d2)
        assertNotNull(d3)
        org.junit.Assert.assertNotSame(d2, d3)
        val f1 = cache.acquire(100.1f, 40f, 8f, false, 4f, 0f, 2f, null, roundRectPath(100.1f, 40f, 8f))
        val f2 = cache.acquire(100.4f, 40f, 8f, false, 4f, 0f, 2f, null, roundRectPath(100.4f, 40f, 8f))
        val f1Hit = cache.acquire(100.1f, 40f, 8f, false, 4f, 0f, 2f, null, roundRectPath(100.1f, 40f, 8f))
        assertNotNull(f1)
        assertNotNull(f2)
        org.junit.Assert.assertNotSame("fractional silhouettes must not collide", f1, f2)
        assertSame("identical fractional silhouette must hit cache", f1, f1Hit)
        assertNull(cache.acquire(80, 40, Float.NaN, false, 4f, 0f, 2f, null, p1))
        assertNull(cache.acquire(Int.MAX_VALUE, 40, 8f, false, 4f, 0f, 2f, null, p1))

        cache.clear()
        assertEquals(0, cache.entryCount())
        assertEquals(0, cache.currentBytes())
        org.junit.Assert.assertFalse("clear() must not eagerly recycle in-flight bitmaps", d2!!.bitmap.isRecycled)
    }

    @Test
    fun highDpiTextWidthCeilingEliminatesFractionalDensityTruncation() {
        val densities = floatArrayOf(1.0f, 1.5f, 2.0f, 2.625f, 2.75f, 3.0f, 3.5f)
        val widthsPx = floatArrayOf(0.1f, 17.3f, 105.1f, 105.9f, 241.01f, 511.7f)
        for (d in densities) {
            for (wPx in widthsPx) {
                val dp = NvTextMeasurer.ceilPhysicalPxToDp(wPx, d)
                val ceilPx = kotlin.math.ceil(wPx.toDouble()).toInt()
                assertTrue(
                    "dp*d must cover ceil(wPx) for wPx=$wPx d=$d: dp=$dp dp*d=${dp * d}",
                    dp * d >= ceilPx.toFloat(),
                )
                assertTrue(
                    "round(dp*d) must cover ceil(wPx) for wPx=$wPx d=$d: round=${Math.round(dp * d)} ceil=$ceilPx",
                    Math.round(dp * d) >= ceilPx,
                )
            }
        }
        assertEquals(0f, NvTextMeasurer.ceilPhysicalPxToDp(0f, 2.625f), 0f)
        assertEquals(0f, NvTextMeasurer.ceilPhysicalPxToDp(Float.NaN, 2.625f), 0f)
    }
}
