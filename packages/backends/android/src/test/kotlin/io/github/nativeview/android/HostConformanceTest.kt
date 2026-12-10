package io.github.nativeview.android

import io.github.nativeview.android.internal.*
import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.CheckBox
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.ProgressBar
import android.widget.RadioButton
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.HostConformance
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import kotlin.math.ceil

/**
 * Android Views host conformance runner ([INV:host-conformance-single-source]): runs every case
 * from the single-sourced generated spec against a real {@link NvAndroidViewSurface} (real
 * {@link NvSceneRenderer}, real {@link KeyEvent} dispatch, focus lookup, and close-key routing)
 * under Robolectric native Skia graphics (`@GraphicsMode(NATIVE)`).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class HostConformanceTest {
    private class ConformanceSurfaceBackend(val host: FakeFrameHost) : NvAndroidViewSurface.SurfaceBackend {
        var activeFrameListener: NvAndroidViewSurface.SurfaceBackend.FrameListener? = null
        var pressHitOverride: ((Float, Float) -> Long)? = null
        var focusTraverseOverride: ((Int, Int, Int, IntArray, IntArray) -> Int)? = null
        var inFrame: Boolean = false

        override fun setFrameListener(listener: NvAndroidViewSurface.SurfaceBackend.FrameListener?) {
            activeFrameListener = listener
        }
        override fun setEmittedEventConsumer(consumer: RuntimeSurface.EmittedEventConsumer?) {}
        override fun attachApp(libraryPath: String?, carryState: Boolean): Int = NvRuntimeAbi.STATUS_OK
        override fun attachAppSymbol(libraryPath: String?, symbolName: String?, carryState: Boolean): Int = NvRuntimeAbi.STATUS_OK
        override fun detachApp(): Int = NvRuntimeAbi.STATUS_OK
        override fun pair(uri: String?, token: String?): Int = NvRuntimeAbi.STATUS_OK
        override fun unpair(): Int = NvRuntimeAbi.STATUS_OK
        override fun isPaired(): Boolean = false
        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = NvRuntimeAbi.STATUS_OK
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = NvRuntimeAbi.STATUS_OK
        override fun setProps(binMap: ByteArray?, outChanged: BooleanArray?): Int = NvRuntimeAbi.STATUS_OK
        override fun drainEmittedEvents(): ByteArray? = null
        override fun measureSurface(minW: Float, minH: Float, maxW: Float, maxH: Float, flags: Int, out: FloatArray): Int =
            NvRuntimeAbi.STATUS_UNSUPPORTED
        override fun measureSurface(minW: Float, minH: Float, maxW: Float, maxH: Float, flags: Int): SurfaceMeasure? = null
        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = NvRuntimeAbi.STATUS_OK
        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
        override fun render(): Boolean = false
        override fun lastError(): String = ""
        override fun runtimeSurface(): RuntimeSurface? = null
        override fun close() {}
        override fun send(writer: FrameHost.EventWriter): Int = host.send(writer)
        override fun dispatchesSynchronously(): Boolean = host.dispatchesSynchronously()
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = host.scrollBy(nodeId, dx, dy)
        override fun pressHit(x: Float, y: Float): Long = pressHitOverride?.invoke(x, y) ?: host.pressHit(x, y)
        override fun focusTraverse(
            currentFocused: Int, direction: Int, flags: Int, outTarget: IntArray, outFlags: IntArray,
        ): Int {
            if (inFrame) return NvRuntimeAbi.STATUS_BUSY
            return focusTraverseOverride?.invoke(currentFocused, direction, flags, outTarget, outFlags)
                ?: NvRuntimeAbi.STATUS_UNSUPPORTED
        }
        override fun resource(id: Int): ByteBuffer? = host.resource(id)
        override fun resourceKind() = host.resourceKind()
    }

    private class AndroidViewProbe(c: HostConformance.Case) : HostConformance.Probe {
        private val activityController = Robolectric.buildActivity(Activity::class.java).setup()
        private val activity = activityController.get()
        private val widthPx = ceil(c.width).toInt().coerceAtLeast(1)
        private val heightPx = ceil(c.height).toInt().coerceAtLeast(1)
        private val host = FakeFrameHost()
        private val backend = ConformanceSurfaceBackend(host)
        private val surface = NvAndroidViewSurface(activity, 1, backend).also { activity.setContentView(it) }
        private val renderer: NvSceneRenderer = surface.renderer()
        private val reader = SceneReader()
        private val interactionEvents = ArrayList<Int>()
        private val closeEvents = ArrayList<Int>()

        init {
            backend.pressHitOverride = { hx, hy -> hit(hx, hy).toLong() and 0xFFFFFFFFL }
            backend.focusTraverseOverride = { cur, dir, _, outTarget, outFlags ->
                val list = activeFocusables(reader)
                val target = when {
                    list.isEmpty() -> 0
                    dir == NvRuntimeAbi.FOCUS_DIR_FIRST -> list.first()
                    dir == NvRuntimeAbi.FOCUS_DIR_PREV -> {
                        val idx = list.indexOf(cur)
                        if (idx <= 0) list.last() else list[idx - 1]
                    }
                    else -> {
                        val idx = list.indexOf(cur)
                        if (idx < 0 || idx + 1 >= list.size) list.first() else list[idx + 1]
                    }
                }
                outTarget[0] = target
                outFlags[0] = if (reader.overlays().topmostModal() != 0) NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED else 0
                NvRuntimeAbi.STATUS_OK
            }
        }

        private fun activeFocusables(s: SceneReader): List<Int> {
            val out = ArrayList<Int>()
            val ov = s.overlays()
            val modal = ov.topmostModal()
            fun visit(nodeId: Int, depth: Int) {
                if (depth > s.nodeCapacity()) return
                val idx = s.resolve(nodeId)
                if (idx <= 0 || io.github.nativeview.host.SceneSemantics.displayNone(s, idx)) return
                if (s.facts().focusableAt(idx) != 0) out.add(nodeId)
                for (k in 0 until s.childCount(idx)) {
                    val cid = s.childId(idx, k)
                    val cIdx = s.resolve(cid)
                    if (cIdx > 0 && !io.github.nativeview.host.SceneSemantics.isHoisted(s, cIdx)) {
                        visit(cid, depth + 1)
                    }
                }
            }
            if (modal != 0) {
                val modalPos = ov.find(modal)
                if (modalPos >= 0) {
                    for (i in modalPos until ov.count()) visit(ov.nodeId(i), 0)
                }
            } else {
                visit(s.nodeId(io.github.nativeview.host.SceneSemantics.ROOT_INDEX), 0)
                for (i in 0 until ov.count()) visit(ov.nodeId(i), 0)
            }
            return out
        }

        private fun drainRings(
            closeTarget: Int = 0,
            expectedKeyNode: Int = 0,
            keyDownConsumed: Boolean = false,
        ) {
            for (ring in host.rings) {
                for (i in 0 until ring.count()) {
                    val tbl = ring.table(i)
                    if (tbl == NvAbi.TABLE_INTERACTION) {
                        val ev = ring.event(i)
                        val nodeId = ring.node(i)
                        interactionEvents.add(nodeId)
                        interactionEvents.add(ev)
                        // Honest close-request check: only route a close event when the real NV0V
                        // wire batch actually carried a non-repeat close-request KeyDown to the
                        // focused node AND the host consumed the press while closeTarget != 0.
                        if (ev == NvAbi.INTERACTION_EVENT_KEY_DOWN
                            && closeTarget != 0
                            && keyDownConsumed
                            && nodeId == expectedKeyNode
                            && (ring.flags(i) and NvAbi.EVENT_FLAG_MOD_REPEAT) == 0
                            && io.github.nativeview.host.generated.NvSceneFacts.isCloseRequestKey(ring.key(i))
                        ) {
                            closeEvents.add(closeTarget)
                        }
                    } else if (tbl == NvAbi.TABLE_CUSTOM && ring.customName(i) == "close") {
                        closeEvents.add(ring.node(i))
                    }
                }
            }
            host.rings.clear()
        }

        override fun deliver(frame: ByteArray) {
            throw UnsupportedOperationException("AndroidViewProbe uses packed SurfaceRuntime frames via deliverFrame")
        }

        override fun deliverFrame(c: HostConformance.Case, index: Int) {
            c.attachPacked(index, reader)
            backend.inFrame = true
            try {
                backend.activeFrameListener?.onFrame(reader, backend)
            } finally {
                backend.inFrame = false
            }
            relayout()
            backend.activeFrameListener?.afterFrame(backend)
        }

        private fun relayout() {
            surface.measure(
                View.MeasureSpec.makeMeasureSpec(widthPx, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(heightPx, View.MeasureSpec.EXACTLY),
            )
            surface.layout(0, 0, widthPx, heightPx)
        }

        private fun isEffectivelyVisible(v: View): Boolean {
            var cur: View? = v
            while (cur != null) {
                if (cur.visibility != View.VISIBLE) return false
                if (cur === surface) return true
                cur = cur.parent as? View
            }
            return false
        }

        /** Layout box in the surface (`nv.transform` moves paint, not the box: no `translation`). */
        private fun boundsInRoot(v: View): FloatArray {
            var x = 0f
            var y = 0f
            var cur: View? = v
            while (cur != null && cur !== surface) {
                x += cur.left
                y += cur.top
                cur = cur.parent as? View
            }
            return floatArrayOf(x, y, v.width.toFloat(), v.height.toFloat())
        }

        override fun frame(node: Int): FloatArray? {
            val v = renderer.viewOf(node) ?: return null
            if (!isEffectivelyVisible(v)) return null
            return boundsInRoot(v)
        }

        private fun hitView(parent: ViewGroup, x: Float, y: Float): View? {
            for (i in parent.childCount - 1 downTo 0) {
                val child = parent.getChildAt(i)
                if (child.visibility != View.VISIBLE) continue
                val cx = x - (child.left + child.translationX)
                val cy = y - (child.top + child.translationY)
                val inside = cx >= 0f && cy >= 0f && cx < child.width && cy < child.height
                val clips = child !is NvBoxViews.BoxFrameLayout || child.clipsOverflow()
                if (!inside && clips) continue
                if (child is ViewGroup) {
                    val nested = hitView(child, cx, cy)
                    if (nested != null) return nested
                }
                if (inside && renderer.nodeIdOf(child) != 0) return child
            }
            return null
        }

        override fun hit(x: Float, y: Float): Int {
            val v = hitView(surface, x, y) ?: return 0
            return renderer.nodeIdOf(v)
        }

        override fun click(x: Float, y: Float) {
            val down = MotionEvent.obtain(100L, 100L, MotionEvent.ACTION_DOWN, x, y, 0)
            down.source = InputDevice.SOURCE_TOUCHSCREEN
            val up = MotionEvent.obtain(100L, 110L, MotionEvent.ACTION_UP, x, y, 0)
            up.source = InputDevice.SOURCE_TOUCHSCREEN
            try {
                surface.dispatchTouchEvent(down)
                surface.dispatchTouchEvent(up)
            } finally {
                down.recycle()
                up.recycle()
            }
            shadowOf(Looper.getMainLooper()).idle()
        }

        override fun key(node: Int, key: String) {
            if (!renderer.focusNode(node)) return
            drainRings()
            val keyCode = keyCodeFor(key)
            val meta = if (key.length == 1 && key[0].isUpperCase()) KeyEvent.META_SHIFT_ON else 0
            val closeTargetBefore = renderer.closeTarget()
            val focusedBefore = renderer.nodeIdOf(surface.findFocus())
            val down = KeyEvent(0L, 0L, KeyEvent.ACTION_DOWN, keyCode, 0, meta)
            val up = KeyEvent(0L, 0L, KeyEvent.ACTION_UP, keyCode, 0, meta)
            val consumed = surface.dispatchKeyEvent(down)
            surface.dispatchKeyEvent(up)
            drainRings(
                closeTarget = closeTargetBefore,
                expectedKeyNode = focusedBefore,
                keyDownConsumed = consumed,
            )
        }

        override fun takeEvents(): IntArray {
            drainRings()
            val out = interactionEvents.toIntArray()
            interactionEvents.clear()
            return out
        }

        override fun a11y(node: Int): HostConformance.A11y? {
            val v = renderer.viewOf(node) ?: return null
            val info = v.createAccessibilityNodeInfo() ?: return null
            val role = roleOf(info)
            if (role < 0) return null
            val label = info.contentDescription?.toString()
                ?: info.text?.toString()
                ?: (v as? TextView)?.text?.toString()
                ?: ""
            val checked = if (info.isCheckable) {
                if (info.isChecked) NvTables.Values.AriaTriState.TRUE else NvTables.Values.AriaTriState.FALSE
            } else {
                -1
            }
            val valueNow = info.rangeInfo?.current ?: Float.NaN
            return HostConformance.A11y(role, label, checked, valueNow)
        }

        override fun pixel(x: Float, y: Float): Int? {
            val px = x.toInt()
            val py = y.toInt()
            if (px < 0 || py < 0 || px >= widthPx || py >= heightPx) return null
            val bmp = Bitmap.createBitmap(widthPx, heightPx, Bitmap.Config.ARGB_8888)
            try {
                surface.draw(Canvas(bmp))
                val argb = bmp.getPixel(px, py)
                val r = (argb ushr 16) and 0xFF
                val g = (argb ushr 8) and 0xFF
                val b = argb and 0xFF
                val a = (argb ushr 24) and 0xFF
                return (r shl 24) or (g shl 16) or (b shl 8) or a
            } finally {
                bmp.recycle()
            }
        }

        override fun focus(node: Int) {
            if (node != 0) renderer.focusNode(node)
            else {
                val prev = focused()
                if (prev != 0) renderer.blurNode(prev)
            }
        }

        override fun focus(c: HostConformance.Case, node: Int, packedFrame: Int) {
            val prevFocused = focused()
            focus(node)
            if (packedFrame > 0) {
                var sawFocus = false
                var sawBlur = false
                for (ring in host.rings) {
                    for (i in 0 until ring.count()) {
                        if (ring.table(i) != NvAbi.TABLE_INTERACTION) continue
                        if (node != 0 && ring.event(i) == NvAbi.INTERACTION_EVENT_FOCUS && ring.node(i) == node) {
                            sawFocus = true
                        }
                        if (prevFocused != 0 && prevFocused != node
                            && ring.event(i) == NvAbi.INTERACTION_EVENT_BLUR && ring.node(i) == prevFocused
                        ) {
                            sawBlur = true
                        }
                    }
                }
                if (node != 0) {
                    assertTrue("expected NV0V Focus event for node 0x${Integer.toHexString(node)}", sawFocus)
                }
                if (prevFocused != 0 && prevFocused != node) {
                    assertTrue("expected NV0V Blur event for node 0x${Integer.toHexString(prevFocused)}", sawBlur)
                }
                drainRings()
                deliverFrame(c, packedFrame - 1)
            }
        }

        override fun focused(): Int = renderer.nodeIdOf(surface.findFocus())

        override fun takeCloseEvents(): IntArray {
            drainRings()
            val out = closeEvents.toIntArray()
            closeEvents.clear()
            return out
        }

        override fun scroll(node: Int, dx: Float, dy: Float) {
            val v = renderer.viewOf(node) ?: return
            v.scrollTo(v.scrollX + dx.toInt(), v.scrollY + dy.toInt())
        }

        override fun scrollOffset(node: Int): FloatArray? {
            val v = renderer.viewOf(node) ?: return null
            return floatArrayOf(v.scrollX.toFloat(), v.scrollY.toFloat())
        }

        override fun close() {
            surface.destroy()
            reader.detach()
            activityController.destroy()
            shadowOf(Looper.getMainLooper()).idle()
        }
    }

    @Test
    fun runsEveryHostConformanceCase() {
        val report = HostConformance.run("android-jvm") { c -> AndroidViewProbe(c) }
        val details = buildString {
            append("conformance android-jvm: ran ${report.ran} + skipped ${report.skipped.size} of ${report.cases} cases")
            if (report.failures.isNotEmpty()) {
                append('\n')
                append(report.failures.joinToString("\n"))
            }
        }
        assertTrue(details, report.complete())
    }

    private companion object {
        private fun roleOf(info: AccessibilityNodeInfo): Int {
            if (info.isHeading) return NvTables.Values.AriaRole.HEADING
            return when (info.className?.toString()) {
                Button::class.java.name -> NvTables.Values.AriaRole.BUTTON
                CheckBox::class.java.name -> NvTables.Values.AriaRole.CHECKBOX
                Switch::class.java.name -> NvTables.Values.AriaRole.SWITCH
                RadioButton::class.java.name -> NvTables.Values.AriaRole.RADIO
                ProgressBar::class.java.name -> NvTables.Values.AriaRole.PROGRESS_BAR
                ImageView::class.java.name -> NvTables.Values.AriaRole.IMAGE
                else -> -1
            }
        }

        private fun keyCodeFor(key: String): Int = when (key) {
            "ArrowDown" -> KeyEvent.KEYCODE_DPAD_DOWN
            "ArrowUp" -> KeyEvent.KEYCODE_DPAD_UP
            "ArrowLeft" -> KeyEvent.KEYCODE_DPAD_LEFT
            "ArrowRight" -> KeyEvent.KEYCODE_DPAD_RIGHT
            "Enter" -> KeyEvent.KEYCODE_ENTER
            "Escape" -> KeyEvent.KEYCODE_ESCAPE
            "Tab" -> KeyEvent.KEYCODE_TAB
            "Backspace" -> KeyEvent.KEYCODE_DEL
            " " -> KeyEvent.KEYCODE_SPACE
            else -> if (key.length == 1) {
                val ch = key[0].uppercaseChar()
                when (ch) {
                    in 'A'..'Z' -> KeyEvent.KEYCODE_A + (ch - 'A')
                    in '0'..'9' -> KeyEvent.KEYCODE_0 + (ch - '0')
                    else -> KeyEvent.KEYCODE_UNKNOWN
                }
            } else {
                KeyEvent.KEYCODE_UNKNOWN
            }
        }
    }
}
