package io.github.nativeview.compose

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.PackConformance
import io.github.nativeview.modules.canvas.NvCanvasAndroidComponent
import io.github.nativeview.modules.charts.NvChartsAndroidComponent
import io.github.nativeview.modules.gauge.NvGaugeAndroidComponent
import io.github.nativeview.modules.shader.NvShaderAndroidComponent
import io.github.nativeview.modules.svg.NvSvgAndroidComponent
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.ceil
import kotlin.math.floor

/**
 * Opt-in Android Views runner for the single-sourced pack-level module conformance suite
 * (`nv.canvas`, `nv.svg`, `nv.shader`, `nv.gauge`, `nv.chart`), strictly outside zero-module backend conformance.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PackConformanceTest {
    private class PackFrameHost : FrameHost {
        private val resources = HashMap<Int, Pair<Key64, ByteArray>>()
        private var lastKind = Key64.ZERO

        fun clearResources() {
            resources.clear()
            lastKind = Key64.ZERO
        }

        fun putResource(id: Int, kindHash: Long, bytes: ByteArray) {
            resources[id] = Key64.of(kindHash) to bytes
        }

        override fun send(writer: FrameHost.EventWriter): Int = NvRuntimeAbi.STATUS_OK
        override fun dispatchesSynchronously(): Boolean = true
        override fun pressHit(x: Float, y: Float): Long = FrameHost.PRESS_HIT_UNKNOWN
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK

        override fun resource(id: Int): ByteBuffer? {
            val entry = resources[id] ?: run {
                lastKind = Key64.ZERO
                return null
            }
            lastKind = entry.first
            return ByteBuffer.wrap(entry.second).order(ByteOrder.LITTLE_ENDIAN)
        }

        override fun resourceKind(): Key64 = lastKind
    }

    private class AndroidPackProbe(c: PackConformance.Case) : PackConformance.Probe {
        private val context = RuntimeEnvironment.getApplication()
        private val widthPx = ceil(c.width).toInt().coerceAtLeast(1)
        private val heightPx = ceil(c.height).toInt().coerceAtLeast(1)
        private val root = FrameLayout(context)
        private val host = PackFrameHost()
        private val components = NvAndroidComponentRegistry()
            .register(NvCanvasAndroidComponent())
            .register(NvSvgAndroidComponent())
            .register(NvShaderAndroidComponent())
            .register(NvGaugeAndroidComponent())
            .register(NvChartsAndroidComponent())
        private val renderer = NvSceneRenderer(context, root, 1f, components)
        private val reader = SceneReader()

        override fun deliver(frame: ByteArray) {
            throw UnsupportedOperationException("AndroidPackProbe uses packed frames via deliverFrame")
        }

        override fun deliverFrame(c: PackConformance.Case, index: Int) {
            host.clearResources()
            c.attachPacked(index, reader) { id, kindHash, bytes ->
                host.putResource(id, kindHash, bytes)
            }
            renderer.apply(reader, host)
            root.measure(
                View.MeasureSpec.makeMeasureSpec(widthPx, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(heightPx, View.MeasureSpec.EXACTLY),
            )
            root.layout(0, 0, widthPx, heightPx)
        }

        override fun frame(node: Int): FloatArray? {
            val v = renderer.viewOf(node) ?: return null
            if (v === root || v.visibility != View.VISIBLE) return null
            var x = 0f
            var y = 0f
            var cur: View? = v
            while (cur != null && cur !== root) {
                if (cur.visibility != View.VISIBLE) return null
                x += cur.x
                y += cur.y
                cur = cur.parent as? View
            }
            if (cur !== root) return null
            return floatArrayOf(x, y, v.width.toFloat(), v.height.toFloat())
        }

        override fun hit(x: Float, y: Float): Int =
            throw UnsupportedOperationException("AndroidPackProbe does not implement hit()")
        override fun click(x: Float, y: Float) =
            throw UnsupportedOperationException("AndroidPackProbe does not implement click()")
        override fun key(node: Int, key: String) =
            throw UnsupportedOperationException("AndroidPackProbe does not implement key()")
        override fun takeEvents(): IntArray =
            throw UnsupportedOperationException("AndroidPackProbe does not implement takeEvents()")
        override fun a11y(node: Int): PackConformance.A11y? = null

        override fun pixel(x: Float, y: Float): Int? {
            if (!x.isFinite() || !y.isFinite()) return null
            val ix = floor(x.toDouble()).toInt()
            val iy = floor(y.toDouble()).toInt()
            if (ix !in 0 until widthPx || iy !in 0 until heightPx) return null
            val bmp = Bitmap.createBitmap(widthPx, heightPx, Bitmap.Config.ARGB_8888)
            try {
                root.draw(Canvas(bmp))
                val argb = bmp.getPixel(ix, iy)
                val a = (argb ushr 24) and 0xFF
                val r = (argb ushr 16) and 0xFF
                val g = (argb ushr 8) and 0xFF
                val b = argb and 0xFF
                return (r shl 24) or (g shl 16) or (b shl 8) or a
            } finally {
                bmp.recycle()
            }
        }

        override fun focus(node: Int) =
            throw UnsupportedOperationException("AndroidPackProbe does not implement focus()")
        override fun focused(): Int =
            throw UnsupportedOperationException("AndroidPackProbe does not implement focused()")
        override fun takeCloseEvents(): IntArray =
            throw UnsupportedOperationException("AndroidPackProbe does not implement takeCloseEvents()")
        override fun scroll(node: Int, dx: Float, dy: Float) =
            throw UnsupportedOperationException("AndroidPackProbe does not implement scroll()")
        override fun scrollOffset(node: Int): FloatArray? = null

        override fun close() {
            renderer.clear()
            reader.detach()
        }
    }

    @Test
    fun androidViewsRunsEveryPackConformanceCase() {
        val report = PackConformance.run("android-jvm") { c -> AndroidPackProbe(c) }
        val summary = "android-jvm (pack): ran ${report.ran} + skipped ${report.skipped.size} of ${report.cases} cases" +
            if (report.failures.isEmpty()) "" else "\n" + report.failures.joinToString("\n")
        assertTrue(summary, report.complete())
    }
}
