package io.github.nativeview.modules.image

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import android.graphics.drawable.BitmapDrawable
import android.widget.FrameLayout
import android.widget.ImageView
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import io.github.nativeview.modules.image.generated.NvImageTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvImageAndroidComponentTest {
    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var host: FakeHost
    private lateinit var cache: NvBitmapCache

    private class FakeHost : FrameHost {
        val resources = HashMap<Int, ByteBuffer>()
        val resourceKinds = HashMap<Int, Key64>()
        val reads = HashMap<Int, Int>()
        var lastKind: Key64 = ImageSource.KIND

        override fun send(writer: FrameHost.EventWriter): Int = 0
        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resourceKind(): Key64 = lastKind
        override fun resource(id: Int): ByteBuffer? {
            reads[id] = (reads[id] ?: 0) + 1
            lastKind = resourceKinds[id] ?: ImageSource.KIND
            return resources[id]?.duplicate()
        }
    }

    @Before
    fun setUp() {
        val context = RuntimeEnvironment.getApplication()
        root = FrameLayout(context)
        cache = NvBitmapCache(8 * 1024 * 1024)
        renderer = NvSceneRenderer(context, root, 1f)
        renderer.registerComponent(NvImageAndroidComponent(cache))
        host = FakeHost()
    }

    private fun pngBytes(color: Int, w: Int = 4, h: Int = 4): ByteArray {
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply { eraseColor(color) }
        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
        return out.toByteArray()
    }

    private fun apply(scene: TestScene) {
        renderer.apply(scene.reader(), host)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun mountsImageViewWithFitAltTintAndDirtyResourceRebind() {
        host.resources[9] = imageSourceBytes(1, pngBytes(0xFFFF0000.toInt()))
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img1 = f1.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f1.primary(2, 0)
            .set(img1, 2, NvImageTables.Image.SRC, 9)
            .set(img1, 2, NvImageTables.Image.FIT, NvMediaFitValues.ImageFit.CONTAIN)
            .set(img1, 2, NvImageTables.Image.ALT, "Hero photo")
            .set(img1, 2, NvImageTables.Image.TINT, 0x00FF00FF)
        apply(f1)

        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals(ImageView.ScaleType.MATRIX, iv.scaleType)
        assertEquals(NvMediaFitValues.ImageFit.CONTAIN, (iv as FramedImageView).framing().fit)
        assertEquals("Hero photo", iv.contentDescription)
        assertNotNull(iv.colorFilter)
        val bmp1 = (iv.drawable as BitmapDrawable).bitmap
        assertEquals(0xFFFF0000.toInt(), bmp1.getPixel(1, 1))
        assertEquals(1, host.reads[9])

        // Delta frame mutates resource 9 in place without marking node 2 dirty.
        host.resources[9] = imageSourceBytes(1, pngBytes(0xFF0000FF.toInt()))
        val f2 = TestScene(frameId = 2, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also {
            it.dirty = intArrayOf()
            it.dirtyResources.add(9)
        }
        val img2 = f2.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f2.primary(2, 0)
            .set(img2, 2, NvImageTables.Image.SRC, 9)
            .set(img2, 2, NvImageTables.Image.FIT, NvMediaFitValues.ImageFit.CONTAIN)
            .set(img2, 2, NvImageTables.Image.ALT, "Hero photo")
        apply(f2)

        assertEquals(2, host.reads[9])
        val bmp2 = (iv.drawable as BitmapDrawable).bitmap
        assertEquals(0xFF0000FF.toInt(), bmp2.getPixel(1, 1))
        assertNull("cleared optional tint removes color filter", iv.colorFilter)
    }

    @Test
    fun accessibilityLabelOverridesAlt() {

        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img = f1.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f1.primary(2, 0)
            .set(img, 2, NvImageTables.Image.SRC, 0)
            .set(img, 2, NvImageTables.Image.ALT, "Fallback alt")
        val a11y = f1.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        f1.set(a11y, 2, NvTables.Accessibility.LABEL, "Explicit aria label")
        apply(f1)

        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals("Explicit aria label", iv.contentDescription)
        assertTrue(iv.drawable == null)
    }

    @Test
    fun altUpdatesAndClearsAndRespectsAccessibilityLabelOverrideAndRemoval() {
        // 1. Mount with initial alt.
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img1 = f1.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f1.primary(2, 0).set(img1, 2, NvImageTables.Image.ALT, "Initial alt")
        apply(f1)
        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals("Initial alt", iv.contentDescription)

        // 2. Delta updates alt -> updates contentDescription.
        val f2 = TestScene(frameId = 2, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img2 = f2.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f2.primary(2, 0).set(img2, 2, NvImageTables.Image.ALT, "Updated alt")
        apply(f2)
        assertEquals("Updated alt", iv.contentDescription)

        // 3. Delta clears alt -> clears contentDescription to null.
        val f3 = TestScene(frameId = 3, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img3 = f3.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f3.primary(2, 0).set(img3, 2, NvImageTables.Image.ALT, "")
        apply(f3)
        assertNull("cleared alt clears contentDescription", iv.contentDescription)

        // 4. Restore alt, then apply Accessibility.LABEL override (including matching text edge case).
        val f4 = TestScene(frameId = 4, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img4 = f4.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f4.primary(2, 0).set(img4, 2, NvImageTables.Image.ALT, "Restored alt")
        apply(f4)
        assertEquals("Restored alt", iv.contentDescription)

        val f5 = TestScene(frameId = 5, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img5 = f5.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f5.primary(2, 0).set(img5, 2, NvImageTables.Image.ALT, "Ignored while aria set")
        val a5 = f5.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        f5.set(a5, 2, NvTables.Accessibility.LABEL, "Aria override")
        apply(f5)
        assertEquals("Aria override", iv.contentDescription)

        // 5. Remove Accessibility.LABEL -> falls back to current Image.alt.
        val f6 = TestScene(frameId = 6, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img6 = f6.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f6.primary(2, 0).set(img6, 2, NvImageTables.Image.ALT, "Fallback after aria removed")
        apply(f6)
        assertEquals("Fallback after aria removed", iv.contentDescription)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun fullFrameGapDensityChangeAndSizeBucketChangeRebindImage() {
        host.resources[9] = imageSourceBytes(1, pngBytes(0xFFFF0000.toInt(), 8, 8))
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img1 = f1.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f1.primary(2, 0).set(img1, 2, NvImageTables.Image.SRC, 9)
        apply(f1)
        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals(0xFFFF0000.toInt(), (iv.drawable as BitmapDrawable).bitmap.getPixel(1, 1))
        assertEquals(1, host.reads[9])

        // 1. Frame gap (frameId 1 -> 5) mutates resource 9 without dirtyResources -> full-frame rebind.
        host.resources[9] = imageSourceBytes(1, pngBytes(0xFF00FF00.toInt(), 8, 8))
        val f5 = TestScene(frameId = 5, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img5 = f5.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f5.primary(2, 0).set(img5, 2, NvImageTables.Image.SRC, 9)
        apply(f5)
        assertEquals(2, host.reads[9])
        assertEquals(0xFF00FF00.toInt(), (iv.drawable as BitmapDrawable).bitmap.getPixel(1, 1))

        // 2. Density change rebinds on the same frame id.
        renderer.setDensity(2f)
        apply(f5)
        assertEquals(3, host.reads[9])

        // 3. Delta resize crossing a decode bucket (40dp -> 400dp) rebinds even when res is unchanged.
        val f6 = TestScene(frameId = 6, epoch = 1).node(2, 1, 0f, 0f, 400f, 400f).also { it.dirty = intArrayOf(2) }
        val img6 = f6.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f6.primary(2, 0).set(img6, 2, NvImageTables.Image.SRC, 9)
        apply(f6)
        assertEquals(4, host.reads[9])
    }

    @Test
    @Suppress("DEPRECATION")
    fun componentTrimsCacheViaOnMemoryPressureWithoutDuplicateAppCallbacks() {
        val app = RuntimeEnvironment.getApplication()
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img1 = f1.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f1.primary(2, 0).set(img1, 2, NvImageTables.Image.SRC, 0)
        apply(f1)

        cache.put("k", Bitmap.createBitmap(32, 32, Bitmap.Config.ARGB_8888))
        // Component does not register its own Application ComponentCallbacks2 (host owns fan-out).
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertNotNull("component does not double-register Application ComponentCallbacks2", cache.getSync("k", 32, 32, NvMediaFitValues.ImageFit.CONTAIN))

        // Host component registry dispatch trims the cache via onMemoryPressure.
        renderer.components().notifyMemoryPressure(io.github.nativeview.host.generated.NvAbi.MEMORY_PRESSURE_CRITICAL)
        assertNull("registry notifyMemoryPressure trims image cache", cache.getSync("k", 32, 32, NvMediaFitValues.ImageFit.CONTAIN))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun samplingControlsBitmapDrawableFilterWithoutRedecodingOnToggle() {
        host.resources[11] = imageSourceBytes(1, pngBytes(0xFF38BDF8.toInt(), 8, 8))
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 64f, 64f)
        val img1 = f1.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f1.primary(2, 0)
            .set(img1, 2, NvImageTables.Image.SRC, 11)
            .set(img1, 2, NvImageTables.Image.SAMPLING, NvMediaFitValues.ImageSampling.NEAREST)
        apply(f1)

        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals(1, host.reads[11])
        assertEquals(
            "NEAREST must disable BitmapDrawable bilinear filtering",
            false,
            (iv.drawable as BitmapDrawable).paint.isFilterBitmap,
        )

        // Delta frame switches SAMPLING from NEAREST -> LINEAR without changing SRC.
        val f2 = TestScene(frameId = 2, epoch = 1).node(2, 1, 0f, 0f, 64f, 64f).also { it.dirty = intArrayOf(2) }
        val img2 = f2.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        f2.primary(2, 0)
            .set(img2, 2, NvImageTables.Image.SRC, 11)
            .set(img2, 2, NvImageTables.Image.SAMPLING, NvMediaFitValues.ImageSampling.LINEAR)
        apply(f2)

        assertEquals("sampling change reuses decoded bitmap without re-reading resource", 1, host.reads[11])
        assertEquals(
            "LINEAR must enable BitmapDrawable bilinear filtering",
            true,
            (iv.drawable as BitmapDrawable).paint.isFilterBitmap,
        )
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun framedViewMapsTheWholeBitmapOntoThePlacementAndClipsToTheVisibleRect() {
        val context = RuntimeEnvironment.getApplication()
        val view = FramedImageView(context)
        val bmp = Bitmap.createBitmap(200, 100, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF00FF00.toInt()) }
        bmp.density = context.resources.displayMetrics.densityDpi
        view.setImageBitmap(bmp)
        view.layout(0, 0, 100, 50)
        val values = FloatArray(9)

        // Cover of the right half, aligned left: scale 1, the bitmap starts one half-width left.
        view.setFraming(io.github.nativeview.mediafit.MediaFitPlacement.Framing(
            NvMediaFitValues.ImageFit.COVER, 0f, 0.5f, 0.5f, 0f, 0.5f, 1f))
        view.imageMatrix.getValues(values)
        assertEquals(1f, values[android.graphics.Matrix.MSCALE_X], 1e-4f)
        assertEquals(-100f, values[android.graphics.Matrix.MTRANS_X], 1e-4f)
        assertEquals(-25f, values[android.graphics.Matrix.MTRANS_Y], 1e-4f)

        // Contain of the whole bitmap: 100x50, no offset.
        view.setFraming(io.github.nativeview.mediafit.MediaFitPlacement.Framing.of(NvMediaFitValues.ImageFit.CONTAIN))
        view.imageMatrix.getValues(values)
        assertEquals(0.5f, values[android.graphics.Matrix.MSCALE_X], 1e-4f)
        assertEquals(0f, values[android.graphics.Matrix.MTRANS_X], 1e-4f)

        // Re-layout re-places: a 200x200 box contains the bitmap at scale 1, centered vertically.
        view.layout(0, 0, 200, 200)
        view.imageMatrix.getValues(values)
        assertEquals(1f, values[android.graphics.Matrix.MSCALE_X], 1e-4f)
        assertEquals(50f, values[android.graphics.Matrix.MTRANS_Y], 1e-4f)

        // Pixels outside the framed part never draw: a view box beside the bitmap shows nothing.
        view.setFraming(io.github.nativeview.mediafit.MediaFitPlacement.Framing(
            NvMediaFitValues.ImageFit.FILL, 0.5f, 0.5f, 1f, 0f, 0.5f, 1f))
        val out = Bitmap.createBitmap(200, 200, Bitmap.Config.ARGB_8888)
        view.draw(android.graphics.Canvas(out))
        assertEquals(0, out.getPixel(100, 100))
        view.setFraming(io.github.nativeview.mediafit.MediaFitPlacement.Framing.of(NvMediaFitValues.ImageFit.FILL))
        view.draw(android.graphics.Canvas(out))
        assertEquals(0xFF00FF00.toInt(), out.getPixel(100, 100))
    }

}
