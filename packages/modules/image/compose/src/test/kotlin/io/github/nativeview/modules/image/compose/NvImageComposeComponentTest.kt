package io.github.nativeview.modules.image.compose

import android.graphics.Bitmap
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.unit.Density
import io.github.nativeview.android.ManualExecutor
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvTables
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import io.github.nativeview.modules.image.ImageSource
import io.github.nativeview.modules.image.NvBitmapCache
import io.github.nativeview.modules.image.generated.NvImageTables
import io.github.nativeview.modules.image.imageSourceBytes
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.nio.ByteBuffer

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvImageComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeHost : NvRuntimeHost {
        val resources = HashMap<Int, NvResource>()
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null

        override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
            this.listener = listener
        }

        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}
        override fun start(source: NvSource): Int = 0
        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = 0
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = 0
        override fun render(): Boolean = false
        override fun send(write: FrameHost.EventWriter): Int = 0
        override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = 0
        override fun pressHit(xDp: Float, yDp: Float): Long = 0L
        override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int = 0
        override fun drainEmittedEvents(): ByteArray? = null
        override fun snapshotState(): ByteArray? = null
        override fun restoreState(state: ByteArray): Int = 0
        override fun saveStateFile(path: String, schemaVersion: Int): Int = 0
        override fun restoreStateFile(path: String, schemaVersion: Int): Int = 0
        override fun clearStateFile(path: String): Int = 0
        override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int = 0
        override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int = 0
        override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int = 0
        override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int = 0
        override fun measureSurface(minWidthDp: Float, minHeightDp: Float, maxWidthDp: Float, maxHeightDp: Float, flags: Int): SurfaceMeasure? = null
        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = 0
        override fun setHostCallbackBridge(bridge: NvHostBridge?): Int = 0
        override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int = 0
        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = 0
        override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int = 0
        override val dispatchIsSynchronous: Boolean = true
        override val lastError: String = ""
        override fun close() {}

        fun emit(scene: TestScene) {
            listener?.invoke(scene.reader(), NvResourceLookup { id -> resources[id] })
        }
    }

    @Test
    fun captureReusesCleanResourcesRebuildsDirtyOnesAndDecodesDataUrls() {
        val comp = NvImageComposeComponent(NvBitmapCache(4 * 1024 * 1024))
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()

        var resBytes = imageSourceBytes(0, "asset://logo.png".toByteArray())
        val lookup = NvResourceLookup { id ->
            when (id) {
                1 -> NvResource(ImageSource.KIND, resBytes)
                2 -> NvResource(ImageSource.KIND, ByteBuffer.allocate(4)) // truncated corrupt source
                else -> null
            }
        }

        val f1 = TestScene(frameId = 1, epoch = 1).node(5, 1, 0f, 0f, 40f, 40f)
        val t1 = f1.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f1.primary(5, 0)
            .set(t1, 5, NvImageTables.Image.SRC, 1)
            .set(t1, 5, NvImageTables.Image.FIT, NvMediaFitValues.ImageFit.CONTAIN)
            .set(t1, 5, NvImageTables.Image.ALT, "Logo")
        assertTrue(NvSceneCapture.capture(f1.reader(), lookup, state, registry))

        val snap1 = state[f1.id(5)]!!.component as NvImageSnapshot
        assertEquals(NvImageSourceData.Url("asset://logo.png"), snap1.source)
        assertEquals(NvMediaFitValues.ImageFit.CONTAIN, snap1.framing.fit)
        assertTrue("defaults frame the whole image, centered", snap1.framing.isPlain)
        assertEquals("Logo", snap1.alt)

        // Delta frame dirtying node 5 without dirtying resource 1 reuses source.
        val f2 = TestScene(frameId = 2, epoch = 1).node(5, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(5) }
        val t2 = f2.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f2.primary(5, 0)
            .set(t2, 5, NvImageTables.Image.SRC, 1)
            .set(t2, 5, NvImageTables.Image.FIT, NvMediaFitValues.ImageFit.FILL)
        assertTrue(NvSceneCapture.capture(f2.reader(), lookup, state, registry))
        val snap2 = state[f2.id(5)]!!.component as NvImageSnapshot
        assertSame(snap1.source, snap2.source)

        // Dirty resource 1 rebuilds clean node 5.
        resBytes = imageSourceBytes(1, byteArrayOf(2, 3))
        val f3 = TestScene(frameId = 3, epoch = 1).node(5, 1, 0f, 0f, 40f, 40f).also {
            it.dirty = intArrayOf()
            it.dirtyResources.add(1)
        }
        val t3 = f3.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f3.primary(5, 0)
            .set(t3, 5, NvImageTables.Image.SRC, 1)
        assertTrue(NvSceneCapture.capture(f3.reader(), lookup, state, registry))
        val snap3 = state[f3.id(5)]!!.component as NvImageSnapshot
        assertArrayEquals(byteArrayOf(2, 3), (snap3.source as NvImageSourceData.Encoded).bytes.bytes)

        // Corrupt source degrades cleanly to null source.
        val f4 = TestScene(frameId = 4, epoch = 1).node(5, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(5) }
        val t4 = f4.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f4.primary(5, 0)
            .set(t4, 5, NvImageTables.Image.SRC, 2)
        assertTrue(NvSceneCapture.capture(f4.reader(), lookup, state, registry))
        assertNull((state[f4.id(5)]!!.component as NvImageSnapshot).source)
    }

    @Test
    fun surfaceRendersDataUrlImage() {

        val png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8b8AAAAASUVORK5CYII="
        val host = FakeHost()
        host.resources[1] = NvResource(ImageSource.KIND, imageSourceBytes(0, png.toByteArray()))
        val registry = NvComposeComponentRegistry().register(NvImageComposeComponent(NvBitmapCache(4 * 1024 * 1024)))
        val controller = NvSurfaceController(host, registry)
        compose.setContent { NvSurface(controller) }
        val s = TestScene(frameId = 1, epoch = 1).node(6, 1, 0f, 0f, 20f, 20f)
        val t = s.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        s.primary(6, 0)
            .set(t, 6, NvImageTables.Image.SRC, 1)
            .set(t, 6, NvImageTables.Image.ALT, "Tiny dot")
        compose.runOnUiThread { host.emit(s) }
        compose.waitForIdle()
        val snap = controller.scene[s.id(6)]!!.component as NvImageSnapshot
        assertTrue(snap.source is NvImageSourceData.Encoded)
        compose.onNodeWithContentDescription("Tiny dot").assertIsDisplayed()
    }

    @Test
    fun samplingMapsToFilterQualityAndTintAndA11yLabelOverrideAlt() {
        assertEquals(FilterQuality.None, filterQuality(NvMediaFitValues.ImageSampling.NEAREST, 100, 100, 50, 50))
        assertEquals(FilterQuality.Low, filterQuality(NvMediaFitValues.ImageSampling.LINEAR, 100, 100, 50, 50))
        assertEquals(FilterQuality.None, filterQuality(NvMediaFitValues.ImageSampling.HIGH, 64, 64, 64, 64))
        assertEquals(FilterQuality.Medium, filterQuality(NvMediaFitValues.ImageSampling.HIGH, 100, 100, 50, 50))
        assertEquals(FilterQuality.High, filterQuality(NvMediaFitValues.ImageSampling.HIGH, 50, 50, 100, 100))
        assertEquals(FilterQuality.None, filterQuality(NvMediaFitValues.ImageSampling.AUTO, 64, 64, 64, 64))
        assertEquals(FilterQuality.Medium, filterQuality(NvMediaFitValues.ImageSampling.AUTO, 128, 128, 64, 64))
        assertEquals(FilterQuality.Low, filterQuality(NvMediaFitValues.ImageSampling.AUTO, 64, 64, 128, 128))

        val png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8b8AAAAASUVORK5CYII="
        val host = FakeHost()
        host.resources[1] = NvResource(ImageSource.KIND, imageSourceBytes(0, png.toByteArray()))
        val registry = NvComposeComponentRegistry().register(NvImageComposeComponent(NvBitmapCache(4 * 1024 * 1024)))
        val controller = NvSurfaceController(host, registry)
        compose.setContent { NvSurface(controller) }
        val s = TestScene(frameId = 1, epoch = 1).node(6, 1, 0f, 0f, 20f, 20f)
        val t = s.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s.primary(6, 0)
            .set(t, 6, NvImageTables.Image.SRC, 1)
            .set(t, 6, NvImageTables.Image.SAMPLING, NvMediaFitValues.ImageSampling.NEAREST)
            .set(t, 6, NvImageTables.Image.TINT, 0xFF3366FF.toInt())
            .set(t, 6, NvImageTables.Image.ALT, "Fallback alt")
            .set(a11y, 6, NvTables.Accessibility.LABEL, "Explicit aria label")
        compose.runOnUiThread { host.emit(s) }
        compose.waitForIdle()
        val snap = controller.scene[s.id(6)]!!.component as NvImageSnapshot
        assertEquals(NvMediaFitValues.ImageSampling.NEAREST, snap.sampling)
        assertEquals(0xFF3366FF.toInt(), snap.tint)
        compose.onNodeWithContentDescription("Explicit aria label").assertIsDisplayed()
        compose.onNodeWithContentDescription("Fallback alt").assertDoesNotExist()
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun dprScalesRequestedDecodeBucket() {
        val file = File.createTempFile("nv_compose_dpr", ".png").apply { deleteOnExit() }
        val src = Bitmap.createBitmap(1024, 1024, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF11AA44.toInt()) }
        file.outputStream().use { src.compress(Bitmap.CompressFormat.PNG, 100, it) }
        val url = "file://" + file.absolutePath
        val decodes = ManualExecutor()
        val cache = NvBitmapCache(32 * 1024 * 1024, decodes)
        val host = FakeHost()
        host.resources[1] = NvResource(ImageSource.KIND, imageSourceBytes(0, url.toByteArray()))
        val registry = NvComposeComponentRegistry().register(NvImageComposeComponent(cache))
        val controller = NvSurfaceController(host, registry)
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(2f)) {
                NvSurface(controller)
            }
        }
        val s = TestScene(frameId = 1, epoch = 1).node(6, 1, 0f, 0f, 100f, 100f)
        val t = s.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        s.primary(6, 0)
            .set(t, 6, NvImageTables.Image.SRC, 1)
            .set(t, 6, NvImageTables.Image.FIT, NvMediaFitValues.ImageFit.CONTAIN)
            .set(t, 6, NvImageTables.Image.ALT, "HiDPI image")
        compose.runOnUiThread { host.emit(s) }
        compose.waitForIdle()
        decodes.settle {
            compose.mainClock.advanceTimeByFrame()
            compose.waitForIdle()
        }
        // At 2x density, 100dp x 100dp requests 200x200px (bucket 256), not 100x100px (bucket 128).
        assertNotNull(
            "2x DPR must populate the 200px (bucket 256) cache entry",
            cache.getSync(url, 200, 200, NvMediaFitValues.ImageFit.CONTAIN),
        )
        assertNull(
            "1x 100px bucket must not be populated for 2x DPR",
            cache.getSync(url, 100, 100, NvMediaFitValues.ImageFit.CONTAIN),
        )
        compose.onNodeWithContentDescription("HiDPI image").assertIsDisplayed()
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun framedPainterDrawsOnlyTheFramedPartAtThePlacement() {
        val red = 0xFFFF0000.toInt()
        val blue = 0xFF0000FF.toInt()
        val src = Bitmap.createBitmap(4, 2, Bitmap.Config.ARGB_8888)
        for (x in 0 until 4) for (y in 0 until 2) src.setPixel(x, y, if (x < 2) red else blue)
        fun render(framing: MediaFitPlacement.Framing): Bitmap {
            val out = androidx.compose.ui.graphics.ImageBitmap(20, 20)
            val painter = FramedBitmapPainter(src.asImageBitmap(), framing, FilterQuality.None)
            androidx.compose.ui.graphics.drawscope.CanvasDrawScope().draw(
                Density(1f),
                androidx.compose.ui.unit.LayoutDirection.Ltr,
                androidx.compose.ui.graphics.Canvas(out),
                androidx.compose.ui.geometry.Size(20f, 20f),
            ) { with(painter) { draw(size) } }
            return out.asAndroidBitmap()
        }

        // Right half as the view box, covering the box: only blue pixels.
        val right = render(MediaFitPlacement.Framing(NvMediaFitValues.ImageFit.COVER, 0.5f, 0.5f, 0.5f, 0f, 0.5f, 1f))
        assertEquals(blue, right.getPixel(1, 1))
        assertEquals(blue, right.getPixel(18, 18))

        // Whole image contained and pinned to the top: 20x10 at y = 0, empty below.
        val top = render(MediaFitPlacement.Framing(NvMediaFitValues.ImageFit.CONTAIN, 0.5f, 0f, 0f, 0f, 1f, 1f))
        assertEquals(red, top.getPixel(2, 5))
        assertEquals(blue, top.getPixel(18, 5))
        assertEquals(0, top.getPixel(10, 15))

        // A view box beside the image frames nothing.
        val none = render(MediaFitPlacement.Framing(NvMediaFitValues.ImageFit.FILL, 0.5f, 0.5f, 1f, 0f, 0.5f, 1f))
        assertEquals(0, none.getPixel(10, 10))
    }

}
