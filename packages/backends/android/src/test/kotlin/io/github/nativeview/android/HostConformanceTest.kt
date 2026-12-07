package io.github.nativeview.android

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.CheckBox
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.RadioButton
import android.widget.Switch
import android.widget.TextView
import io.github.nativeview.host.AndroidKeys
import io.github.nativeview.host.KeySend
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.HostConformance
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.math.ceil

/**
 * Android Views host conformance runner ([INV:host-conformance-single-source]): runs every case
 * from the single-sourced generated spec against real Android {@link View}s reconciled by
 * {@link NvSceneRenderer} under Robolectric native Skia graphics (`@GraphicsMode(NATIVE)`).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class HostConformanceTest {
    private class AndroidViewProbe(c: HostConformance.Case) : HostConformance.Probe {
        private val activityController = Robolectric.buildActivity(Activity::class.java).setup()
        private val activity = activityController.get()
        private val widthPx = ceil(c.width).toInt().coerceAtLeast(1)
        private val heightPx = ceil(c.height).toInt().coerceAtLeast(1)
        private val root = FrameLayout(activity).also { activity.setContentView(it) }
        private val renderer = NvSceneRenderer(activity, root, 1f)
        private val host = FakeFrameHost()
        private val reader = SceneReader()
        private val keySend = KeySend()

        override fun deliver(frame: ByteArray) {
            throw UnsupportedOperationException("AndroidViewProbe uses packed SurfaceRuntime frames via deliverFrame")
        }

        override fun deliverFrame(c: HostConformance.Case, index: Int) {
            c.attachPacked(index, reader)
            renderer.apply(reader, host)
            relayout()
        }

        private fun relayout() {
            root.measure(
                View.MeasureSpec.makeMeasureSpec(widthPx, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(heightPx, View.MeasureSpec.EXACTLY),
            )
            root.layout(0, 0, widthPx, heightPx)
        }

        private fun isEffectivelyVisible(v: View): Boolean {
            var cur: View? = v
            while (cur != null) {
                if (cur.visibility != View.VISIBLE) return false
                if (cur === root) return true
                cur = cur.parent as? View
            }
            return false
        }

        private fun boundsInRoot(v: View): FloatArray {
            var x = 0f
            var y = 0f
            var cur: View? = v
            while (cur != null && cur !== root) {
                x += cur.left + cur.translationX
                y += cur.top + cur.translationY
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
                if (cx < 0f || cy < 0f || cx >= child.width || cy >= child.height) continue
                if (child is ViewGroup) {
                    val nested = hitView(child, cx, cy)
                    if (nested != null) return nested
                }
                if (renderer.nodeIdOf(child) != 0) return child
            }
            return null
        }

        override fun hit(x: Float, y: Float): Int {
            val v = hitView(root, x, y) ?: return 0
            return renderer.nodeIdOf(v)
        }

        override fun click(x: Float, y: Float) {
            var cur = hitView(root, x, y)
            while (cur != null && cur !== root) {
                if (cur.isClickable && cur.hasOnClickListeners()) {
                    if (cur.isEnabled) cur.performClick()
                    return
                }
                cur = cur.parent as? View
            }
        }

        override fun key(node: Int, key: String) {
            if (!renderer.focusNode(node)) return
            val keyCode = keyCodeFor(key)
            val unicodeChar = if (key.length == 1) key.codePointAt(0) else 0
            val w3cKey = AndroidKeys.key(keyCode, unicodeChar)
            val w3cCode = AndroidKeys.code(keyCode)
            keySend.send(host, NvAbi.INTERACTION_EVENT_KEY_DOWN, node, NvSceneRenderer.now(), w3cKey, w3cCode, 0, keyCode)
            keySend.send(host, NvAbi.INTERACTION_EVENT_KEY_UP, node, NvSceneRenderer.now(), w3cKey, w3cCode, 0, keyCode)
        }

        override fun takeEvents(): IntArray {
            val out = ArrayList<Int>()
            for (ring in host.rings) {
                for (i in 0 until ring.count()) {
                    if (ring.table(i) == NvAbi.TABLE_INTERACTION) {
                        out.add(ring.node(i))
                        out.add(ring.event(i))
                    }
                }
            }
            host.rings.clear()
            return out.toIntArray()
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
            return HostConformance.A11y(role, label)
        }

        override fun pixel(x: Float, y: Float): Int? {
            val px = x.toInt()
            val py = y.toInt()
            if (px < 0 || py < 0 || px >= widthPx || py >= heightPx) return null
            val bmp = Bitmap.createBitmap(widthPx, heightPx, Bitmap.Config.ARGB_8888)
            try {
                root.draw(Canvas(bmp))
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

        override fun close() {
            renderer.clear()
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
