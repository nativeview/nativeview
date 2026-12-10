package io.github.nativeview.android

import android.view.InputDevice
import android.view.MotionEvent
import android.view.View.MeasureSpec
import io.github.nativeview.host.generated.NvAbi
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * Robolectric multi-touch forwarding on [NvAndroidViewSurface]: five simultaneous contacts reach
 * the core as untargeted raw samples with their own `MotionEvent` pointer ids (`ACTION_DOWN` /
 * `ACTION_POINTER_DOWN` per contact, every contact on `ACTION_MOVE`, only the lifting contact on
 * `ACTION_POINTER_UP`, every remaining contact on `ACTION_CANCEL`), W3C `buttons` 1 while down and
 * 0 on release, positions in dp.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MultiTouchForwardingTest {
    private data class Sample(val event: Int, val id: Int, val x: Float, val y: Float, val buttons: Int)

    @Test
    fun fiveContactsForwardEveryDownMovePointerUpAndCancel() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
        backend.nextScene = TestScene(frameId = 1L).node(2, 1, 0f, 0f, 400f, 200f)
        val surface = NvAndroidViewSurface(context, 7, backend)
        surface.attachApp("/libnv_app.so", false)
        surface.measure(MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 400, 200)
        backend.sentRings.clear()
        backend.rawOutcomeHandler = { 0 }
        val density = context.resources.displayMetrics.density

        // Android reuses small pointer ids; contact `k` has id `k` and sits at x = 20 + 60k.
        fun ev(t: Long, action: Int, contacts: List<Int>, y: Float): MotionEvent {
            val props = Array(contacts.size) { i ->
                MotionEvent.PointerProperties().apply { id = contacts[i]; toolType = MotionEvent.TOOL_TYPE_FINGER }
            }
            val coords = Array(contacts.size) { i ->
                MotionEvent.PointerCoords().apply { x = 20f + 60f * contacts[i]; this.y = y; pressure = 0.5f; size = 0.1f }
            }
            return MotionEvent.obtain(0L, t, action, contacts.size, props, coords, 0, 0, 1f, 1f, 0, 0,
                InputDevice.SOURCE_TOUCHSCREEN, 0)
        }
        fun send(e: MotionEvent) {
            surface.dispatchTouchEvent(e)
            e.recycle()
        }
        fun indexed(action: Int, index: Int) = action or (index shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)

        val all = listOf(0, 1, 2, 3, 4)
        send(ev(1L, MotionEvent.ACTION_DOWN, listOf(0), 30f))
        for (k in 1..4) send(ev(1L + k, indexed(MotionEvent.ACTION_POINTER_DOWN, k), all.take(k + 1), 30f))
        send(ev(10L, MotionEvent.ACTION_MOVE, all, 50f))
        send(ev(11L, indexed(MotionEvent.ACTION_POINTER_UP, 2), all, 50f))
        val remaining = listOf(0, 1, 3, 4)
        send(ev(12L, MotionEvent.ACTION_MOVE, remaining, 70f))
        send(ev(13L, MotionEvent.ACTION_CANCEL, remaining, 70f))

        val samples = backend.sentRings.flatMap { r ->
            (0 until r.count()).map { i ->
                assertEquals("untargeted raw sample", 0, r.node(i))
                assertEquals(NvAbi.EVENT_FLAG_RAW_POINTER, r.flags(i) and NvAbi.EVENT_FLAG_RAW_POINTER)
                assertEquals(NvAbi.POINTER_TYPE_TOUCH, r.pointerType(i))
                Sample(r.event(i), r.payloadU32(i, 2), r.payloadF32(i, 0), r.payloadF32(i, 1), r.pointerButtons(i))
            }
        }
        fun x(k: Int) = (20f + 60f * k) / density
        val expected = all.map { Sample(NvAbi.INTERACTION_EVENT_POINTER_DOWN, it, x(it), 30f / density, 1) } +
            all.map { Sample(NvAbi.INTERACTION_EVENT_POINTER_MOVE, it, x(it), 50f / density, 1) } +
            listOf(Sample(NvAbi.INTERACTION_EVENT_POINTER_UP, 2, x(2), 50f / density, 0)) +
            remaining.map { Sample(NvAbi.INTERACTION_EVENT_POINTER_MOVE, it, x(it), 70f / density, 1) } +
            remaining.map { Sample(NvAbi.INTERACTION_EVENT_POINTER_CANCEL, it, x(it), 70f / density, 0) }
        assertEquals(expected, samples)
    }
}
