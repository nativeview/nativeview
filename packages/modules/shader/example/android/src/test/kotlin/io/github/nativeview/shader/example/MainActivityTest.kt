package io.github.nativeview.shader.example

import android.graphics.Bitmap
import android.graphics.Canvas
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
import org.robolectric.shadows.ShadowChoreographer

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
    fun standaloneViewFollowsLiveMotionPreferenceAndKeepsManualPause() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        val resolver = activity.contentResolver
        val key = android.provider.Settings.Global.ANIMATOR_DURATION_SCALE
        val initial = android.provider.Settings.Global.getFloat(resolver, key, 1f)
        fun scale(value: Float) {
            android.provider.Settings.Global.putFloat(resolver, key, value)
            resolver.notifyChange(android.provider.Settings.Global.getUriFor(key), null)
            shadowOf(Looper.getMainLooper()).idle()
        }
        // Deliver settings callbacks without implicitly draining a perpetual
        // postOnAnimation loop. Vsync is independent of the settings observer.
        val paused = ShadowChoreographer.isPaused()
        try {
            scale(0f)
            val view = io.github.nativeview.modules.shader.NvShaderView(activity)
            view.setAnimate(true)
            activity.setContentView(view)
            shadowOf(Looper.getMainLooper()).idle()
            assertTrue("motion observer should be attached", view.isAttachedToWindow)
            ShadowChoreographer.setPaused(true)
            assertFalse(view.isRunning)
            scale(1f)
            assertTrue(view.isRunning)
            scale(0f)
            assertFalse(view.isRunning)
            view.setPaused(true)
            scale(1f)
            assertFalse(view.isRunning)
        } finally {
            controller.pause().stop().destroy()
            scale(initial)
            ShadowChoreographer.setPaused(paused)
        }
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
                val status = activity.requireByTag<TextView>(MainActivity.TAG_STATUS).text.toString()
                assertTrue(status.contains(palette.label))
                assertFalse(status.contains("Cache"))
                assertNotNull(ShaderUniforms.View.tryDecode(activity.stageHost.lastUniformBytes()))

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

            val resolver = activity.contentResolver
            val key = android.provider.Settings.Global.ANIMATOR_DURATION_SCALE
            val uri = android.provider.Settings.Global.getUriFor(key)
            fun scale(value: Float) {
                android.provider.Settings.Global.putFloat(resolver, key, value)
                resolver.notifyChange(uri, null)
                shadowOf(Looper.getMainLooper()).idle()
            }
            try {
                scale(0f)
                assertFalse(activity.stageHost.component.isTickScheduled())
                assertTrue(activity.config.animate)
                val status = activity.requireByTag<TextView>(MainActivity.TAG_STATUS)
                assertTrue(status.text.contains("Reduced motion"))
            } finally {
                scale(1f)
            }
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
        val uniformsView = ShaderUniforms.View.tryDecode(activity.stageHost.lastUniformBytes())
        val compiled = activity.stageHost.runtimeCache.prepareRuntimeShader(
            activity.config.preset.wireValue,
            null,
            activity.stageHost.lastWidthDp,
            activity.stageHost.lastHeightDp,
            activity.config.sanitizedTimeS,
            1f,
            uniformsView,
        )
        assertNotNull("API 34 RuntimeShader must compile built-in AGSL preset", compiled)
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
    fun onStopPausesLiveTickerWithoutMutatingConfigAndOnStartResumes() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            activity.requireByTag<Button>(MainActivity.TAG_BTN_ANIMATE).performClick()
            assertTrue(activity.config.isRunning)
            assertTrue(activity.stageHost.component.isTickScheduled())

            controller.pause().stop()
            assertFalse("onStop must stop the 60 Hz ticker while backgrounded", activity.stageHost.component.isTickScheduled())
            assertFalse("onStop must not mutate saved config.paused", activity.config.paused)
            assertTrue("saved config.isRunning must remain true across backgrounding", activity.config.isRunning)

            controller.start().resume()
            assertTrue("onStart must resume the 60 Hz ticker", activity.stageHost.component.isTickScheduled())
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun pendingResizeRunnableQueuedBeforeOnStopNeverRestartsTickerWhileBackgrounded() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            activity.requireByTag<Button>(MainActivity.TAG_BTN_ANIMATE).performClick()
            assertTrue(activity.stageHost.component.isTickScheduled())

            // Queue a resize runnable onto stageFrame before backgrounding.
            val stageRoot = activity.stageHost.stageRoot
            val nextW = if (stageRoot.width == 220) 260 else 220
            val nextH = if (stageRoot.height == 140) 160 else 140
            stageRoot.layout(0, 0, nextW, nextH)

            // Transition to stopped BEFORE the posted pendingResizeRunnable executes.
            controller.pause().stop()
            assertFalse("onStop must stop the ticker immediately", activity.stageHost.component.isTickScheduled())
            assertFalse("onStop must clear live shader nodes", activity.stageHost.component.hasLiveNodes())

            // Drain all pending main-looper callbacks and also trigger a layout while stopped.
            shadowOf(Looper.getMainLooper()).idle()
            stageRoot.layout(0, 0, nextW + 20, nextH + 10)
            shadowOf(Looper.getMainLooper()).idle()

            assertFalse(
                "queued or stopped-state resize runnable must not restart ticker while backgrounded",
                activity.stageHost.component.isTickScheduled(),
            )
            assertFalse(
                "queued or stopped-state resize runnable must not re-register live nodes while backgrounded",
                activity.stageHost.component.hasLiveNodes(),
            )

            // Returning to foreground resumes the ticker at the latest stage size.
            controller.start().resume()
            assertTrue("onStart must resume ticker on foreground return", activity.stageHost.component.isTickScheduled())
            assertTrue(activity.stageHost.component.hasLiveNodes())
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun clickingAnimateWhileStoppedDoesNotStartTickerUntilOnStart() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).create()
        val activity = controller.get()
        try {
            activity.requireByTag<Button>(MainActivity.TAG_BTN_ANIMATE).performClick()
            assertTrue("clicking animate while stopped must update config.isRunning", activity.config.isRunning)
            assertFalse(
                "clicking animate before onStart must not schedule ticker while stopped",
                activity.stageHost.component.isTickScheduled(),
            )
            assertFalse(
                "clicking animate before onStart must not register live shader nodes while stopped",
                activity.stageHost.component.hasLiveNodes(),
            )

            controller.start()
            assertTrue(
                "onStart must schedule ticker once activity starts",
                activity.stageHost.component.isTickScheduled(),
            )
            assertTrue(activity.stageHost.component.hasLiveNodes())
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun startupAppliesSinglePreAttachFrameAndSmallPositiveSizesUseOneDpFloor() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).create().start()
        val activity = controller.get()
        try {
            assertEquals("create+start must apply a single initial frame before attach", 1L, activity.stageHost.frameId)

            activity.stageHost.apply(activity.config, 8f, 6f)
            assertEquals(8f, activity.stageHost.lastWidthDp, 1e-4f)
            assertEquals(6f, activity.stageHost.lastHeightDp, 1e-4f)

            activity.stageHost.apply(activity.config, 0.25f, 0.5f)
            assertEquals(1f, activity.stageHost.lastWidthDp, 1e-4f)
            assertEquals(1f, activity.stageHost.lastHeightDp, 1e-4f)

            activity.stageHost.apply(activity.config, 0f, -4f)
            assertEquals(StageHost.DEFAULT_STAGE_WIDTH_DP, activity.stageHost.lastWidthDp, 1e-4f)
            assertEquals(StageHost.DEFAULT_STAGE_HEIGHT_DP, activity.stageHost.lastHeightDp, 1e-4f)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun stageRootHierarchyRendersAndSnapshotRestoresViewBounds() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val stageRoot = activity.stageHost.stageRoot
            val w = 160
            val h = 100
            stageRoot.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
            )
            stageRoot.layout(0, 0, w, h)
            val stageBmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            stageRoot.draw(Canvas(stageBmp))
            val stageBg = Color.parseColor("#0B1120")
            var paintedPixels = 0
            for (y in 0 until h step 2) {
                for (x in 0 until w step 2) {
                    if (stageBmp.getPixel(x, y) != stageBg) paintedPixels++
                }
            }
            assertTrue("stageRoot hierarchy draw must paint shader pixels beyond background ($paintedPixels)", paintedPixels > 1000)

            val shaderView = checkNotNull(activity.stageHost.shaderView())
            val beforeBounds = listOf(shaderView.left, shaderView.top, shaderView.right, shaderView.bottom)
            activity.stageHost.renderSnapshot(96, 64)
            val afterBounds = listOf(shaderView.left, shaderView.top, shaderView.right, shaderView.bottom)
            assertEquals("renderSnapshot must restore prior view layout bounds", beforeBounds, afterBounds)
        } finally {
            controller.destroy()
        }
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
