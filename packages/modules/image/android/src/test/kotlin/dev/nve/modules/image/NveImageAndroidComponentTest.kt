package dev.nve.modules.image

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import android.graphics.drawable.BitmapDrawable
import android.widget.FrameLayout
import android.widget.ImageView
import dev.nve.android.NveSceneRenderer
import dev.nve.android.TestScene
import dev.nve.host.FrameHost
import dev.nve.host.Key64
import dev.nve.host.SceneReader
import dev.nve.host.generated.NveTables
import dev.nve.mediafit.generated.NveMediaFitValues
import dev.nve.modules.image.generated.NveImageTables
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
class NveImageAndroidComponentTest {
    private lateinit var root: FrameLayout
    private lateinit var renderer: NveSceneRenderer
    private lateinit var host: FakeHost
    private lateinit var cache: NveBitmapCache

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
        cache = NveBitmapCache(8 * 1024 * 1024)
        renderer = NveSceneRenderer(context, root, 1f)
        renderer.registerComponent(NveImageAndroidComponent(cache))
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
        val img1 = f1.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f1.primary(2, 0)
            .set(img1, 2, NveImageTables.Image.SRC, 9)
            .set(img1, 2, NveImageTables.Image.FIT, NveMediaFitValues.ImageFit.CONTAIN)
            .set(img1, 2, NveImageTables.Image.ALT, "Hero photo")
            .set(img1, 2, NveImageTables.Image.TINT, 0x00FF00FF)
        apply(f1)

        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals(ImageView.ScaleType.FIT_CENTER, iv.scaleType)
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
        val img2 = f2.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f2.primary(2, 0)
            .set(img2, 2, NveImageTables.Image.SRC, 9)
            .set(img2, 2, NveImageTables.Image.FIT, NveMediaFitValues.ImageFit.CONTAIN)
            .set(img2, 2, NveImageTables.Image.ALT, "Hero photo")
        apply(f2)

        assertEquals(2, host.reads[9])
        val bmp2 = (iv.drawable as BitmapDrawable).bitmap
        assertEquals(0xFF0000FF.toInt(), bmp2.getPixel(1, 1))
        assertNull("cleared optional tint removes color filter", iv.colorFilter)
    }

    @Test
    fun accessibilityLabelOverridesAltAndAllFitModesMapCorrectly() {
        assertEquals(ImageView.ScaleType.CENTER_CROP, NveResourceViews.scaleType(NveMediaFitValues.ImageFit.COVER))
        assertEquals(ImageView.ScaleType.FIT_CENTER, NveResourceViews.scaleType(NveMediaFitValues.ImageFit.CONTAIN))
        assertEquals(ImageView.ScaleType.FIT_XY, NveResourceViews.scaleType(NveMediaFitValues.ImageFit.FILL))
        assertEquals(ImageView.ScaleType.CENTER, NveResourceViews.scaleType(NveMediaFitValues.ImageFit.NONE))
        assertEquals(ImageView.ScaleType.CENTER_INSIDE, NveResourceViews.scaleType(NveMediaFitValues.ImageFit.SCALE_DOWN))

        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img = f1.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f1.primary(2, 0)
            .set(img, 2, NveImageTables.Image.SRC, 0)
            .set(img, 2, NveImageTables.Image.ALT, "Fallback alt")
        val a11y = f1.table(NveTables.Accessibility.KEY, NveTables.Accessibility.WORDS)
        f1.set(a11y, 2, NveTables.Accessibility.LABEL, "Explicit aria label")
        apply(f1)

        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals("Explicit aria label", iv.contentDescription)
        assertTrue(iv.drawable == null)
    }

    @Test
    fun altUpdatesAndClearsAndRespectsAccessibilityLabelOverrideAndRemoval() {
        // 1. Mount with initial alt.
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img1 = f1.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f1.primary(2, 0).set(img1, 2, NveImageTables.Image.ALT, "Initial alt")
        apply(f1)
        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals("Initial alt", iv.contentDescription)

        // 2. Delta updates alt -> updates contentDescription.
        val f2 = TestScene(frameId = 2, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img2 = f2.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f2.primary(2, 0).set(img2, 2, NveImageTables.Image.ALT, "Updated alt")
        apply(f2)
        assertEquals("Updated alt", iv.contentDescription)

        // 3. Delta clears alt -> clears contentDescription to null.
        val f3 = TestScene(frameId = 3, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img3 = f3.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f3.primary(2, 0).set(img3, 2, NveImageTables.Image.ALT, "")
        apply(f3)
        assertNull("cleared alt clears contentDescription", iv.contentDescription)

        // 4. Restore alt, then apply Accessibility.LABEL override (including matching text edge case).
        val f4 = TestScene(frameId = 4, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img4 = f4.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f4.primary(2, 0).set(img4, 2, NveImageTables.Image.ALT, "Restored alt")
        apply(f4)
        assertEquals("Restored alt", iv.contentDescription)

        val f5 = TestScene(frameId = 5, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img5 = f5.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f5.primary(2, 0).set(img5, 2, NveImageTables.Image.ALT, "Ignored while aria set")
        val a5 = f5.table(NveTables.Accessibility.KEY, NveTables.Accessibility.WORDS)
        f5.set(a5, 2, NveTables.Accessibility.LABEL, "Aria override")
        apply(f5)
        assertEquals("Aria override", iv.contentDescription)

        // 5. Remove Accessibility.LABEL -> falls back to current Image.alt.
        val f6 = TestScene(frameId = 6, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf(2) }
        val img6 = f6.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f6.primary(2, 0).set(img6, 2, NveImageTables.Image.ALT, "Fallback after aria removed")
        apply(f6)
        assertEquals("Fallback after aria removed", iv.contentDescription)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun fullFrameGapDensityChangeAndSizeBucketChangeRebindImage() {
        host.resources[9] = imageSourceBytes(1, pngBytes(0xFFFF0000.toInt(), 8, 8))
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img1 = f1.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f1.primary(2, 0).set(img1, 2, NveImageTables.Image.SRC, 9)
        apply(f1)
        val iv = renderer.viewOf(f1.id(2)) as ImageView
        assertEquals(0xFFFF0000.toInt(), (iv.drawable as BitmapDrawable).bitmap.getPixel(1, 1))
        assertEquals(1, host.reads[9])

        // 1. Frame gap (frameId 1 -> 5) mutates resource 9 without dirtyResources -> full-frame rebind.
        host.resources[9] = imageSourceBytes(1, pngBytes(0xFF00FF00.toInt(), 8, 8))
        val f5 = TestScene(frameId = 5, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img5 = f5.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f5.primary(2, 0).set(img5, 2, NveImageTables.Image.SRC, 9)
        apply(f5)
        assertEquals(2, host.reads[9])
        assertEquals(0xFF00FF00.toInt(), (iv.drawable as BitmapDrawable).bitmap.getPixel(1, 1))

        // 2. Density change rebinds on the same frame id.
        renderer.setDensity(2f)
        apply(f5)
        assertEquals(3, host.reads[9])

        // 3. Delta resize crossing a decode bucket (40dp -> 400dp) rebinds even when res is unchanged.
        val f6 = TestScene(frameId = 6, epoch = 1).node(2, 1, 0f, 0f, 400f, 400f).also { it.dirty = intArrayOf(2) }
        val img6 = f6.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f6.primary(2, 0).set(img6, 2, NveImageTables.Image.SRC, 9)
        apply(f6)
        assertEquals(4, host.reads[9])
    }

    @Test
    @Suppress("DEPRECATION")
    fun componentRegistersComponentCallbacksOnMountAndUnregistersOnClear() {
        val app = RuntimeEnvironment.getApplication()
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val img1 = f1.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)
        f1.primary(2, 0).set(img1, 2, NveImageTables.Image.SRC, 0)
        apply(f1)

        cache.put("k", Bitmap.createBitmap(32, 32, Bitmap.Config.ARGB_8888))
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertNull("mounted component trims cache on OS memory pressure", cache.getSync("k", 32, 32, NveMediaFitValues.ImageFit.CONTAIN))

        renderer.clear()
        cache.put("k", Bitmap.createBitmap(32, 32, Bitmap.Config.ARGB_8888))
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertNotNull("cleared component unregistered ComponentCallbacks2", cache.getSync("k", 32, 32, NveMediaFitValues.ImageFit.CONTAIN))
    }
}
