package io.github.nativeview.shader.example

import android.graphics.Bitmap
import android.graphics.Color
import android.os.Looper
import android.view.View
import android.widget.Button
import android.widget.TextView
import io.github.nativeview.android.NvAndroidPaintView
import io.github.nativeview.host.Xxh64
import io.github.nativeview.modules.shader.ShaderPresetEvaluator
import io.github.nativeview.modules.shader.ShaderUniforms
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class MainActivityTest {

    private fun <T : View> MainActivity.requireByTag(tag: String): T {
        val root = findViewById<View>(android.R.id.content)
        val found = root.findViewWithTag<T>(tag)
        assertNotNull("Expected view with tag '$tag'", found)
        return found
    }

    private fun pixelHash(bitmap: Bitmap): Long {
        val pixels = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        val buf = ByteBuffer.allocate(pixels.size * 4).order(ByteOrder.LITTLE_ENDIAN)
        for (px in pixels) buf.putInt(px)
        return Xxh64.hash(buf.array(), 0, buf.capacity(), 0L)
    }

    private fun nonTransparentCount(bitmap: Bitmap): Int {
        var count = 0
        for (y in 0 until bitmap.height) {
            for (x in 0 until bitmap.width) {
                if (Color.alpha(bitmap.getPixel(x, y)) > 0) count++
            }
        }
        return count
    }

    @Test
    fun launchesAndRendersRealShaderPaintViewWithExpectedPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val view = activity.stageHost.shaderView()
            assertTrue("nv.shader must realize NvAndroidPaintView", view is NvAndroidPaintView)

            val bmp = activity.stageHost.renderSnapshot(96, 64)
            assertTrue("shader bitmap must contain non-transparent pixels", nonTransparentCount(bmp) > 3000)

            val uniforms = ShaderUniforms.View.tryDecode(activity.stageHost.lastUniformBytes())
            assertNotNull(uniforms)
            val expectedCenter = ShaderPresetEvaluator.evalArgb(
                ShowcasePreset.MeshGradient.wireValue,
                48.5f / 96f,
                32.5f / 64f,
                activity.config.sanitizedTimeS,
                uniforms,
            )
            assertEquals("center pixel matches CPU preset evaluator", expectedCenter, bmp.getPixel(48, 32))
            assertEquals("rounded corner (0,0) clipped by continuous corner path", 0, Color.alpha(bmp.getPixel(0, 0)))
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesAllFivePresetsAndProducesDistinctNonTransparentPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val hashes = LinkedHashMap<ShowcasePreset, Long>()
            for (preset in ShowcasePreset.entries) {
                activity.requireByTag<Button>(preset.tag).performClick()
                assertEquals(preset, activity.config.preset)
                val status = activity.requireByTag<TextView>(MainActivity.TAG_STATUS).text.toString()
                assertTrue("status mentions ${preset.fullName}: $status", status.contains(preset.fullName))

                val bmp = activity.stageHost.renderSnapshot(96, 64)
                assertEquals(
                    "preset ${preset.name} center must be opaque",
                    255,
                    Color.alpha(bmp.getPixel(48, 32)),
                )
                hashes[preset] = pixelHash(bmp)
            }
            assertEquals("all 5 presets must render distinct pixel outputs", 5, hashes.values.toSet().size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesAllThreePalettesAndUpdatesRenderedPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val hashes = LinkedHashMap<ShowcasePalette, Long>()
            for (palette in ShowcasePalette.entries) {
                activity.requireByTag<Button>(palette.tag).performClick()
                assertEquals(palette, activity.config.palette)
                val uniforms = activity.requireByTag<TextView>(MainActivity.TAG_UNIFORMS).text.toString()
                assertTrue("uniform readout lists uColorA: $uniforms", uniforms.contains("uColorA=#"))

                val bmp = activity.stageHost.renderSnapshot(96, 64)
                assertEquals(255, Color.alpha(bmp.getPixel(48, 32)))
                hashes[palette] = pixelHash(bmp)
            }
            assertEquals("all 3 palettes must produce distinct rendered pixels", 3, hashes.values.toSet().size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun timeSteppingResetAnimatePauseAndClipControlsWork() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val initialBmp = activity.stageHost.renderSnapshot(96, 64)
            val initialHash = pixelHash(initialBmp)

            // Step time +0.25s twice -> 1.25s
            activity.requireByTag<Button>(MainActivity.TAG_BTN_STEP_TIME).performClick()
            activity.requireByTag<Button>(MainActivity.TAG_BTN_STEP_TIME).performClick()
            assertEquals(1.25f, activity.config.sanitizedTimeS, 1e-4f)
            val steppedHash = pixelHash(activity.stageHost.renderSnapshot(96, 64))
            assertNotEquals("stepping iTime must change rendered shader pixels", initialHash, steppedHash)

            // Reset time -> 0.00s
            activity.requireByTag<Button>(MainActivity.TAG_BTN_RESET_TIME).performClick()
            assertEquals(0f, activity.config.sanitizedTimeS, 1e-4f)

            // Animate on -> component tracks live node and schedules frame ticker
            activity.requireByTag<Button>(MainActivity.TAG_BTN_ANIMATE).performClick()
            assertTrue(activity.config.animate)
            assertTrue(activity.config.isRunning)
            assertTrue(activity.stageHost.component.hasLiveNodes())
            assertTrue(activity.stageHost.component.isTickScheduled())

            // Pause on -> stops live node ticker while keeping animate flag
            activity.requireByTag<Button>(MainActivity.TAG_BTN_PAUSE).performClick()
            assertTrue(activity.config.paused)
            assertFalse(activity.config.isRunning)
            assertFalse(activity.stageHost.component.hasLiveNodes())

            // Toggle clip off -> corner (0,0) becomes opaque
            activity.requireByTag<Button>(MainActivity.TAG_BTN_CLIP).performClick()
            assertFalse(activity.config.clipToBounds)
            val unclipped = activity.stageHost.renderSnapshot(96, 64)
            assertEquals(255, Color.alpha(unclipped.getPixel(0, 0)))

            // Toggle corner curve Circular <-> Continuous
            activity.requireByTag<Button>(MainActivity.TAG_BTN_CURVE).performClick()
            assertEquals(ShowcaseCornerCurve.Circular, activity.config.cornerCurve)
            shadowOf(Looper.getMainLooper()).idle()
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun runtimeShaderCompilesOnApi34AndDestroyCleansUpResources() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        assertTrue(
            "API 34 RuntimeShader probe must compile built-in AGSL preset",
            activity.stageHost.runtimeShaderProbeCompiled,
        )
        activity.requireByTag<Button>(MainActivity.TAG_BTN_ANIMATE).performClick()
        assertTrue(activity.stageHost.component.hasLiveNodes())
        assertTrue(activity.stageHost.runtimeCache.shaderCacheSize() > 0)

        controller.destroy()
        assertTrue(activity.stageHost.isDisposed)
        assertFalse(activity.stageHost.component.hasLiveNodes())
        assertFalse(activity.stageHost.component.isTickScheduled())
        assertEquals(0, activity.stageHost.runtimeCache.shaderCacheSize())
        assertEquals(0, activity.stageHost.runtimeCache.bitmapCacheSize())
    }

    @Test
    fun recreatePreservesSelectedPresetPaletteAndTime() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val first = controller.get()
        first.requireByTag<Button>(ShowcasePreset.AuroraGlow.tag).performClick()
        first.requireByTag<Button>(ShowcasePalette.Emerald.tag).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_STEP_TIME).performClick()

        val recreated = controller.recreate()
        try {
            val second = recreated.get()
            assertEquals(ShowcasePreset.AuroraGlow, second.config.preset)
            assertEquals(ShowcasePalette.Emerald, second.config.palette)
            assertEquals(1.0f, second.config.sanitizedTimeS, 1e-4f)
            val bmp = second.stageHost.renderSnapshot(96, 64)
            assertEquals(255, Color.alpha(bmp.getPixel(48, 32)))
        } finally {
            recreated.destroy()
        }
    }
}
