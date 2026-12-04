package dev.nve.modules.image.compose

import android.graphics.Bitmap
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.unit.Density
import dev.nve.android.ManualExecutor
import dev.nve.android.TestScene
import dev.nve.compose.NveComposeComponentRegistry
import dev.nve.compose.NveResource
import dev.nve.compose.NveResourceLookup
import dev.nve.compose.NveSceneCapture
import dev.nve.compose.NveSceneState
import dev.nve.compose.NveHostBridge
import dev.nve.compose.NveRuntimeHost
import dev.nve.compose.NveSource
import dev.nve.compose.NveSurface
import dev.nve.compose.NveSurfaceController
import dev.nve.host.FrameHost
import dev.nve.host.NativeRuntime
import dev.nve.host.SceneReader
import dev.nve.host.SurfaceMeasure
import dev.nve.host.generated.NveTables
import dev.nve.mediafit.generated.NveMediaFitValues
import dev.nve.modules.image.ImageSource
import dev.nve.modules.image.NveBitmapCache
import dev.nve.modules.image.generated.NveImageTables
import dev.nve.modules.image.imageSourceBytes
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
class NveImageComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeHost : NveRuntimeHost {
        val resources = HashMap<Int, NveResource>()
        private var listener: ((SceneReader, NveResourceLookup) -> Unit)? = null

        override fun setFrameListener(listener: (SceneReader, NveResourceLookup) -> Unit) {
            this.listener = listener
        }

        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}
        override fun start(source: NveSource): Int = 0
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
        override fun setHostCallbackBridge(bridge: NveHostBridge?): Int = 0
        override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int = 0
        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = 0
        override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int = 0
        override val dispatchIsSynchronous: Boolean = true
        override val lastError: String = ""
        override fun close() {}

        fun emit(scene: TestScene) {
            listener?.invoke(scene.reader(), NveResourceLookup { id -> resources[id] })
        }
    }

    @Test
    fun captureReusesCleanResourcesRebuildsDirtyOnesAndDecodesDataUrls() {
        val comp = NveImageComposeComponent(NveBitmapCache(4 * 1024 * 1024))
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()

        var resBytes = imageSourceBytes(0, "asset://logo.png".toByteArray())
        val lookup = NveResourceLookup { id ->
            when (id) {
                1 -> NveResource(ImageSource.KIND, resBytes)
                2 -> NveResource(ImageSource.KIND, ByteBuffer.allocate(4)) // truncated corrupt source
                else -> null
            }
        }

        val f1 = TestScene(frameId = 1, epoch = 1).node(5, 1, 0f, 0f, 40f, 40f)
        val t1 = f1.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f1.primary(5, 0)
            .set(t1, 5, NveImageTables.Image.SRC, 1)
            .set(t1, 5, NveImageTables.Image.FIT, NveMediaFitValues.ImageFit.CONTAIN)
            .set(t1, 5, NveImageTables.Image.ALT, "Logo")
        assertTrue(NveSceneCapture.capture(f1.reader(), lookup, state, registry))

        val snap1 = state[f1.id(5)]!!.component as NveImageSnapshot
        assertEquals(NveImageSourceData.Url("asset://logo.png"), snap1.source)
        assertEquals(NveMediaFitValues.ImageFit.CONTAIN, snap1.fit)
        assertEquals("Logo", snap1.alt)

        // Delta frame dirtying node 5 without dirtying resource 1 reuses source.
        val f2 = TestScene(frameId = 2, epoch = 1).node(5, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(5) }
        val t2 = f2.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f2.primary(5, 0)
            .set(t2, 5, NveImageTables.Image.SRC, 1)
            .set(t2, 5, NveImageTables.Image.FIT, NveMediaFitValues.ImageFit.FILL)
        assertTrue(NveSceneCapture.capture(f2.reader(), lookup, state, registry))
        val snap2 = state[f2.id(5)]!!.component as NveImageSnapshot
        assertSame(snap1.source, snap2.source)

        // Dirty resource 1 rebuilds clean node 5.
        resBytes = imageSourceBytes(1, byteArrayOf(2, 3))
        val f3 = TestScene(frameId = 3, epoch = 1).node(5, 1, 0f, 0f, 40f, 40f).also {
            it.dirty = intArrayOf()
            it.dirtyResources.add(1)
        }
        val t3 = f3.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f3.primary(5, 0)
            .set(t3, 5, NveImageTables.Image.SRC, 1)
        assertTrue(NveSceneCapture.capture(f3.reader(), lookup, state, registry))
        val snap3 = state[f3.id(5)]!!.component as NveImageSnapshot
        assertArrayEquals(byteArrayOf(2, 3), (snap3.source as NveImageSourceData.Encoded).bytes.bytes)

        // Corrupt source degrades cleanly to null source.
        val f4 = TestScene(frameId = 4, epoch = 1).node(5, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(5) }
        val t4 = f4.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f4.primary(5, 0)
            .set(t4, 5, NveImageTables.Image.SRC, 2)
        assertTrue(NveSceneCapture.capture(f4.reader(), lookup, state, registry))
        assertNull((state[f4.id(5)]!!.component as NveImageSnapshot).source)
    }

    @Test
    fun contentScaleMapsAllMediaFitVariantsAndSurfaceRendersDataUrlImage() {
        assertEquals(ContentScale.Crop, contentScale(NveMediaFitValues.ImageFit.COVER))
        assertEquals(ContentScale.Fit, contentScale(NveMediaFitValues.ImageFit.CONTAIN))
        assertEquals(ContentScale.FillBounds, contentScale(NveMediaFitValues.ImageFit.FILL))
        assertEquals(ContentScale.None, contentScale(NveMediaFitValues.ImageFit.NONE))
        assertEquals(ContentScale.Inside, contentScale(NveMediaFitValues.ImageFit.SCALE_DOWN))

        val png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8b8AAAAASUVORK5CYII="
        val host = FakeHost()
        host.resources[1] = NveResource(ImageSource.KIND, imageSourceBytes(0, png.toByteArray()))
        val registry = NveComposeComponentRegistry().register(NveImageComposeComponent(NveBitmapCache(4 * 1024 * 1024)))
        val controller = NveSurfaceController(host, registry)
        compose.setContent { NveSurface(controller) }
        val s = TestScene(frameId = 1, epoch = 1).node(6, 1, 0f, 0f, 20f, 20f)
        val t = s.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        s.primary(6, 0)
            .set(t, 6, NveImageTables.Image.SRC, 1)
            .set(t, 6, NveImageTables.Image.ALT, "Tiny dot")
        compose.runOnUiThread { host.emit(s) }
        compose.waitForIdle()
        val snap = controller.scene[s.id(6)]!!.component as NveImageSnapshot
        assertTrue(snap.source is NveImageSourceData.Encoded)
        compose.onNodeWithContentDescription("Tiny dot").assertIsDisplayed()
    }

    @Test
    fun samplingMapsToFilterQualityAndTintAndA11yLabelOverrideAlt() {
        assertEquals(FilterQuality.None, filterQuality(NveMediaFitValues.ImageSampling.NEAREST, 100, 100, 50, 50))
        assertEquals(FilterQuality.Low, filterQuality(NveMediaFitValues.ImageSampling.LINEAR, 100, 100, 50, 50))
        assertEquals(FilterQuality.None, filterQuality(NveMediaFitValues.ImageSampling.HIGH, 64, 64, 64, 64))
        assertEquals(FilterQuality.Medium, filterQuality(NveMediaFitValues.ImageSampling.HIGH, 100, 100, 50, 50))
        assertEquals(FilterQuality.High, filterQuality(NveMediaFitValues.ImageSampling.HIGH, 50, 50, 100, 100))
        assertEquals(FilterQuality.None, filterQuality(NveMediaFitValues.ImageSampling.AUTO, 64, 64, 64, 64))
        assertEquals(FilterQuality.Medium, filterQuality(NveMediaFitValues.ImageSampling.AUTO, 128, 128, 64, 64))
        assertEquals(FilterQuality.Low, filterQuality(NveMediaFitValues.ImageSampling.AUTO, 64, 64, 128, 128))

        val png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8b8AAAAASUVORK5CYII="
        val host = FakeHost()
        host.resources[1] = NveResource(ImageSource.KIND, imageSourceBytes(0, png.toByteArray()))
        val registry = NveComposeComponentRegistry().register(NveImageComposeComponent(NveBitmapCache(4 * 1024 * 1024)))
        val controller = NveSurfaceController(host, registry)
        compose.setContent { NveSurface(controller) }
        val s = TestScene(frameId = 1, epoch = 1).node(6, 1, 0f, 0f, 20f, 20f)
        val t = s.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        val a11y = s.table(NveTables.Accessibility.KEY, NveTables.Accessibility.WORDS)
        s.primary(6, 0)
            .set(t, 6, NveImageTables.Image.SRC, 1)
            .set(t, 6, NveImageTables.Image.SAMPLING, NveMediaFitValues.ImageSampling.NEAREST)
            .set(t, 6, NveImageTables.Image.TINT, 0xFF3366FF.toInt())
            .set(t, 6, NveImageTables.Image.ALT, "Fallback alt")
            .set(a11y, 6, NveTables.Accessibility.LABEL, "Explicit aria label")
        compose.runOnUiThread { host.emit(s) }
        compose.waitForIdle()
        val snap = controller.scene[s.id(6)]!!.component as NveImageSnapshot
        assertEquals(NveMediaFitValues.ImageSampling.NEAREST, snap.sampling)
        assertEquals(0xFF3366FF.toInt(), snap.tint)
        compose.onNodeWithContentDescription("Explicit aria label").assertIsDisplayed()
        compose.onNodeWithContentDescription("Fallback alt").assertDoesNotExist()
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun dprScalesRequestedDecodeBucket() {
        val file = File.createTempFile("nve_compose_dpr", ".png").apply { deleteOnExit() }
        val src = Bitmap.createBitmap(1024, 1024, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF11AA44.toInt()) }
        file.outputStream().use { src.compress(Bitmap.CompressFormat.PNG, 100, it) }
        val url = "file://" + file.absolutePath
        val decodes = ManualExecutor()
        val cache = NveBitmapCache(32 * 1024 * 1024, decodes)
        val host = FakeHost()
        host.resources[1] = NveResource(ImageSource.KIND, imageSourceBytes(0, url.toByteArray()))
        val registry = NveComposeComponentRegistry().register(NveImageComposeComponent(cache))
        val controller = NveSurfaceController(host, registry)
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(2f)) {
                NveSurface(controller)
            }
        }
        val s = TestScene(frameId = 1, epoch = 1).node(6, 1, 0f, 0f, 100f, 100f)
        val t = s.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        s.primary(6, 0)
            .set(t, 6, NveImageTables.Image.SRC, 1)
            .set(t, 6, NveImageTables.Image.FIT, NveMediaFitValues.ImageFit.CONTAIN)
            .set(t, 6, NveImageTables.Image.ALT, "HiDPI image")
        compose.runOnUiThread { host.emit(s) }
        compose.waitForIdle()
        decodes.settle {
            compose.mainClock.advanceTimeByFrame()
            compose.waitForIdle()
        }
        // At 2x density, 100dp x 100dp requests 200x200px (bucket 256), not 100x100px (bucket 128).
        assertNotNull(
            "2x DPR must populate the 200px (bucket 256) cache entry",
            cache.getSync(url, 200, 200, NveMediaFitValues.ImageFit.CONTAIN),
        )
        assertNull(
            "1x 100px bucket must not be populated for 2x DPR",
            cache.getSync(url, 100, 100, NveMediaFitValues.ImageFit.CONTAIN),
        )
        compose.onNodeWithContentDescription("HiDPI image").assertIsDisplayed()
    }
}
