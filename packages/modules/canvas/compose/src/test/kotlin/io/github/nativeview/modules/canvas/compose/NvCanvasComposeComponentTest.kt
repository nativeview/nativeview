package io.github.nativeview.modules.canvas.compose

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.host.Key64
import io.github.nativeview.modules.canvas.CanonicalParity96x96
import io.github.nativeview.modules.canvas.DrawList
import io.github.nativeview.modules.canvas.generated.NvCanvasTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** [NvDrawListPainter] and [NvCanvasComposeComponent] on real Skia pixels. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvCanvasComposeComponentTest {
    private val red = rgba(255, 0, 0)
    private val blue = rgba(0, 0, 255)

    @Test
    fun paintsScaledOpsInsideBalancedClips() {
        val list = DrawListBytes()
            .clip(0f, 0f, 5f, 5f).fillRect(0f, 0f, 20f, 20f, red).restore()
            .fillRect(15f, 15f, 2f, 2f, blue)
            .polyline(1f, blue, 0f, 19f, 19f, 19f)
            .build()
        val image = ImageBitmap(40, 40)
        val canvas = Canvas(image)
        val saves = canvas.nativeCanvas.saveCount
        assertNull(paint(canvas, list, scale = 2f))
        assertEquals("every clip is restored", saves, canvas.nativeCanvas.saveCount)
        val px = image.toPixelMap()
        assertEquals(Color.Red, px[4, 4])
        assertEquals("outside the clip", 0f, px[12, 12].alpha)
        assertEquals(Color.Blue, px[31, 31])
        assertEquals("polyline stroked at 2x", Color.Blue, px[20, 38])
    }

    @Test
    fun singlePointPolylineDrawsRoundDotWithMinimumRadius() {
        val list = DrawListBytes()
            .polyline(6f, red, 6f, 6f)
            .polyline(0.2f, blue, 14f, 6f)
            .build()
        val image = ImageBitmap(40, 40)
        assertNull(paint(Canvas(image), list, scale = 2f))
        val px = image.toPixelMap()
        assertEquals("1-point polyline dot center painted red at 2x", Color.Red, px[12, 12])
        assertEquals("outside 1-point polyline dot remains transparent", 0f, px[2, 2].alpha)
        val hairlinePx = px[28, 12]
        assertEquals("hairline 1-point polyline clamps radius to 0.5dp (blue channel)", 1f, hairlinePx.blue, 0.01f)
        assertEquals("hairline 1-point polyline has zero red channel", 0f, hairlinePx.red, 0.01f)
        org.junit.Assert.assertTrue("hairline 1-point polyline alpha >= 0.7f (got ${hairlinePx.alpha})", hairlinePx.alpha >= 0.7f)
    }

    @Test
    fun openClipsAreClosedAndUnmatchedRestoresDropped() {
        val list = DrawListBytes().restore().clip(0f, 0f, 2f, 2f).clip(0f, 0f, 1f, 1f).build()
        val canvas = Canvas(ImageBitmap(8, 8))
        val saves = canvas.nativeCanvas.saveCount
        assertNull(paint(canvas, list))
        assertEquals(saves, canvas.nativeCanvas.saveCount)
    }

    @Test
    fun clipDepthCapsAt64WithOverflowTracking() {
        val b = DrawListBytes()
        repeat(DrawList.MAX_CLIP_DEPTH - 1) { b.clip(0f, 0f, 40f, 40f) }
        b.clip(0f, 0f, 10f, 10f)
            .clip(0f, 0f, 4f, 4f)
            .clip(0f, 0f, 2f, 2f)
            .restore()
            .restore()
            .fillRect(0f, 0f, 40f, 40f, red)
            .restore()
            .fillRect(20f, 20f, 10f, 10f, blue)
        val image = ImageBitmap(40, 40)
        val canvas = Canvas(image)
        val saves = canvas.nativeCanvas.saveCount
        assertNull(paint(canvas, b.build()))
        assertEquals("all 64 saves restored", saves, canvas.nativeCanvas.saveCount)
        val px = image.toPixelMap()
        assertEquals("inside clip #64", Color.Red, px[5, 5])
        assertEquals("clip #64 stays active after 2 overflow restores", 0f, px[35, 35].alpha)
        assertEquals("3rd restore pops clip #64", Color.Blue, px[25, 25])
    }

    @Test
    fun aMalformedListPaintsNothing() {
        val good = DrawListBytes().fillRect(0f, 0f, 8f, 8f, red).build()
        val image = ImageBitmap(8, 8)
        assertEquals(DrawList.Error.TRAILING_BYTES, paint(Canvas(image), good + 0.toByte()))
        assertEquals(DrawList.Error.TRAILING_BYTES, paint(Canvas(image), good + ByteArray(4)))
        assertEquals(DrawList.Error.TRUNCATED, paint(Canvas(image), good.copyOf(good.size - 1)))
        val negWidth = DrawListBytes().polyline(-1f, red, 0f, 0f, 4f, 4f).build()
        assertEquals(DrawList.Error.NEGATIVE_FLOAT, paint(Canvas(image), negWidth))
        assertEquals(0f, image.toPixelMap()[4, 4].alpha)
    }

    @Test
    fun cachesValidationPerByteArrayRefAcrossRepaintsAndSwitches() {
        val painter = NvDrawListPainter()
        val good = DrawListBytes().fillRect(0f, 0f, 4f, 4f, red).build()
        val bad = good + 0.toByte()
        fun runDraw(image: ImageBitmap, list: ByteArray, scale: Float = 1f): DrawList.Error? {
            var error: DrawList.Error? = null
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(16f, 16f)) {
                error = painter.draw(this, list, scale)
            }
            return error
        }

        val first = ImageBitmap(16, 16)
        assertEquals(0, painter.validationCount)
        assertNull(runDraw(first, good, scale = 1f))
        assertEquals(1, painter.validationCount)
        assertEquals(Color.Red, first.toPixelMap()[2, 2])
        assertEquals(0f, first.toPixelMap()[6, 6].alpha)

        val second = ImageBitmap(16, 16)
        assertNull(runDraw(second, good, scale = 2f))
        assertEquals(1, painter.validationCount)
        assertEquals(Color.Red, second.toPixelMap()[6, 6])

        val third = ImageBitmap(16, 16)
        assertEquals(DrawList.Error.TRAILING_BYTES, runDraw(third, bad))
        assertEquals(2, painter.validationCount)
        assertEquals(DrawList.Error.TRAILING_BYTES, runDraw(third, bad))
        assertEquals(2, painter.validationCount)
        assertEquals(0f, third.toPixelMap()[2, 2].alpha)

        val fourth = ImageBitmap(16, 16)
        assertNull(runDraw(fourth, good, scale = 1f))
        assertEquals(3, painter.validationCount)
        assertEquals(Color.Red, fourth.toPixelMap()[2, 2])
    }

    @Test
    fun componentCapturesImmutableSnapshotHandlesDirtyResourcesAndRejectsForeignKind() {
        val comp = NvCanvasComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        var currentBytes = DrawListBytes().fillRect(0f, 0f, 16f, 16f, red).build()
        var currentKind = DrawList.KIND
        var reads = 0
        val lookup = { id: Int ->
            reads++
            if (id == 4) NvResource(currentKind, ByteBuffer.wrap(currentBytes)) else null
        }
        fun scene(frameId: Long): TestScene = TestScene(frameId = frameId, epoch = 1)
            .node(2, 1, 0f, 0f, 16f, 16f)
            .also {
                val t = it.table(NvCanvasTables.Canvas.KEY, NvCanvasTables.Canvas.WORDS)
                it.set(t, 2, NvCanvasTables.Canvas.DRAW_LIST, 4).primary(2, 0)
            }

        NvSceneCapture.capture(scene(1).reader(), lookup, state, registry)
        val snap1 = state[0x1000002]?.component as? NvCanvasSnapshot
        assertNotNull(snap1?.drawList)
        assertEquals(1, reads)

        // Frame 2: clean resource reused without re-reading.
        NvSceneCapture.capture(scene(2).reader(), lookup, state, registry)
        assertSame(snap1!!.drawList, (state[0x1000002]?.component as NvCanvasSnapshot).drawList)
        assertEquals(1, reads)

        // Frame 3: dirty resource re-captured even when node row is clean.
        currentBytes = DrawListBytes().fillRect(0f, 0f, 16f, 16f, blue).build()
        NvSceneCapture.capture(scene(3).also { it.dirty = intArrayOf(); it.dirtyResources.add(4) }.reader(), lookup, state, registry)
        val snap3 = state[0x1000002]?.component as NvCanvasSnapshot
        assertEquals(2, reads)
        val img = ImageBitmap(16, 16)
        val painter = comp.createPainter()
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(16f, 16f)) {
            painter.draw(this, snap3)
        }
        assertEquals(Color.Blue, img.toPixelMap()[8, 8])

        // Frame 4: foreign resource kind rejected.
        currentKind = Key64.of("nv.res.foreign")
        NvSceneCapture.capture(scene(4).also { it.dirty = intArrayOf(); it.dirtyResources.add(4) }.reader(), lookup, state, registry)
        assertNull((state[0x1000002]?.component as NvCanvasSnapshot).drawList)
    }

    @Test
    fun matchesCanonical96x96CrossHostParityMatrix() {
        val bytes = CanonicalParity96x96.buildDrawListBytes()
        assertEquals(CanonicalParity96x96.BYTE_LEN, bytes.size)

        // 1. Direct NvDrawListPainter onto 96x96 ImageBitmap.
        val directImg = ImageBitmap(CanonicalParity96x96.WIDTH, CanonicalParity96x96.HEIGHT)
        var directErr: DrawList.Error? = null
        CanvasDrawScope().draw(
            Density(1f),
            LayoutDirection.Ltr,
            Canvas(directImg),
            Size(CanonicalParity96x96.WIDTH.toFloat(), CanonicalParity96x96.HEIGHT.toFloat()),
        ) {
            directErr = NvDrawListPainter().draw(this, bytes, 1f)
        }
        assertNull(directErr)
        val directPx = directImg.toPixelMap()
        CanonicalParity96x96.verifyParity { x, y -> directPx[x, y].toArgb() }

        // 2. Live Compose scene capture (`NvSceneCapture` -> `NvCanvasComposeComponent`).
        val comp = NvCanvasComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val scene = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, CanonicalParity96x96.WIDTH.toFloat(), CanonicalParity96x96.HEIGHT.toFloat())
            .also {
                val t = it.table(NvCanvasTables.Canvas.KEY, NvCanvasTables.Canvas.WORDS)
                it.set(t, 2, NvCanvasTables.Canvas.DRAW_LIST, 9).primary(2, 0)
            }
        NvSceneCapture.capture(
            scene.reader(),
            { id -> if (id == 9) NvResource(DrawList.KIND, ByteBuffer.wrap(bytes)) else null },
            state,
            registry,
        )
        val snap = state[0x1000002]?.component as? NvCanvasSnapshot
        assertNotNull(snap?.drawList)
        val liveImg = ImageBitmap(CanonicalParity96x96.WIDTH, CanonicalParity96x96.HEIGHT)
        val painter = comp.createPainter()
        CanvasDrawScope().draw(
            Density(1f),
            LayoutDirection.Ltr,
            Canvas(liveImg),
            Size(CanonicalParity96x96.WIDTH.toFloat(), CanonicalParity96x96.HEIGHT.toFloat()),
        ) {
            painter.draw(this, snap!!)
        }
        val livePx = liveImg.toPixelMap()
        CanonicalParity96x96.verifyParity { x, y -> livePx[x, y].toArgb() }
    }

    private fun paint(canvas: Canvas, list: ByteArray, scale: Float = 1f): DrawList.Error? {
        var error: DrawList.Error? = null
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, canvas, Size(40f, 40f)) {
            error = NvDrawListPainter().draw(this, list, scale)
        }
        return error
    }

    private fun rgba(r: Int, g: Int, b: Int, a: Int = 255) = r or (g shl 8) or (b shl 16) or (a shl 24)

    private class DrawListBytes {
        private val ops = ByteBuffer.allocate(4096).order(ByteOrder.LITTLE_ENDIAN)
        private var count = 0

        private fun op(code: Int, vararg floats: Float): DrawListBytes {
            ops.putInt(code)
            floats.forEach { ops.putFloat(it) }
            count++
            return this
        }

        fun clip(x: Float, y: Float, w: Float, h: Float) = op(DrawList.OP_CLIP_RECT, x, y, w, h)
        fun restore() = op(DrawList.OP_RESTORE_CLIP)
        fun fillRect(x: Float, y: Float, w: Float, h: Float, rgba: Int) = op(DrawList.OP_FILL_RECT, x, y, w, h).also { ops.putInt(rgba) }
        fun polyline(width: Float, rgba: Int, vararg xy: Float) = op(DrawList.OP_STROKE_POLYLINE, width).also {
            ops.putInt(rgba).putInt(xy.size / 2)
            xy.forEach { ops.putFloat(it) }
        }

        fun build(): ByteArray {
            val out = ByteBuffer.allocate(DrawList.HEADER_SIZE + ops.position()).order(ByteOrder.LITTLE_ENDIAN)
            out.putInt(count)
            out.put(ops.array(), 0, ops.position())
            return out.array()
        }
    }
}
