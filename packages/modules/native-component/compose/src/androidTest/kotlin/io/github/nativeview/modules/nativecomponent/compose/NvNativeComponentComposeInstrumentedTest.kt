package io.github.nativeview.modules.nativecomponent.compose

import android.content.Context
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.nativecomponent.NvNativeComponentFactory
import io.github.nativeview.modules.nativecomponent.NvNativeComponentRegistry
import io.github.nativeview.modules.nativecomponent.NvNativeComponentSupport
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.nio.ByteBuffer

/**
 * Live Android Emulator / on-device instrumentation tests for [NvNativeComponentComposeComponent]
 * hosting real Android [View] factories inside Jetpack Compose `AndroidView` on ART.
 */
@RunWith(AndroidJUnit4::class)
class NvNativeComponentComposeInstrumentedTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    @Before
    fun keepWindowAwake() {
        compose.runOnUiThread {
            if (Build.VERSION.SDK_INT >= 27) {
                compose.activity.setShowWhenLocked(true)
                compose.activity.setTurnScreenOn(true)
            }
            compose.activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    private val resources = HashMap<Int, NvResource>()
    private val lookup = NvResourceLookup { id -> resources[id]?.let { NvResource(it.kind, it.bytes.duplicate()) } }

    private inner class FakeRuntimeHost(var builder: PackedSceneBuilder) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val rings = ArrayList<EventRingReader>()
        var nextFrame = 1L

        override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
            this.listener = listener
        }

        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}
        override fun start(source: NvSource): Int = 0
        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = 0
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = 0

        override fun render(): Boolean {
            builder.frame(nextFrame++, 1)
            val reader = SceneReader().attach(builder.header(), builder.slabs())
            listener?.invoke(reader, lookup)
            return true
        }

        override fun send(write: FrameHost.EventWriter): Int {
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            rings.add(EventRingReader().attach(w.buffer().array().copyOf(w.length())))
            return 0
        }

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
        override val dispatchIsSynchronous: Boolean get() = true
        override val lastError: String = ""
        override fun close() {}
    }

    private class RecordingFactory : NvNativeComponentFactory {
        val log = ArrayList<String>()
        var lastProps: ByteArray = ByteArray(0)
        var lastView: View? = null
        var emitter: NvNativeComponentFactory.Emitter? = null

        override fun create(context: Context, props: ByteArray, emit: NvNativeComponentFactory.Emitter): View {
            log.add("create:${props.size}")
            lastProps = props.copyOf()
            emitter = emit
            val box = FrameLayout(context)
            box.addView(TextView(context).apply { text = "NativeAndroidView" })
            lastView = box
            return box
        }

        override fun update(view: View, props: ByteArray) {
            if (view === lastView) log.add("update:${props.size}")
            lastProps = props.copyOf()
        }

        override fun release(view: View) {
            if (view === lastView) log.add("release")
        }
    }

    private fun encodeProps(value: Long): ByteArray {
        val w = BinWriter(32)
        val m = w.beginMap(1)
        w.writeMapKey("value")
        w.writeI64(value)
        w.end(m)
        return w.toByteArray()
    }

    private fun scene(name: String, propsResId: Int, includeMissing: Boolean = true): PackedSceneBuilder {
        val b = PackedSceneBuilder(8, 1L, 1)
            .node(2, 1, 0f, 0f, 200f, 80f)
            .node(4, 2, 8f, 8f, 160f, 28f)
        val t = b.table(NativeComponent.KEY, 0, NativeComponent.WORDS, false)
        val text = b.table(NvTables.Text.KEY, 1, NvTables.Text.WORDS, false)
        text.set(4, NvTables.Text.TEXT, "Native Child Content")
        b.primary(2, 0)
        t.set(2, NativeComponent.COMPONENT, name).set(2, NativeComponent.PROPS, propsResId)
        if (includeMissing) {
            b.node(3, 1, 0f, 90f, 200f, 44f).primary(3, 0)
            t.set(3, NativeComponent.COMPONENT, "MissingComposeWidget").set(3, NativeComponent.PROPS, 0)
        }
        return b
    }

    private fun findTextViewWithText(root: View, expected: String): TextView? {
        if (root is TextView && expected == root.text?.toString()) return root
        if (root is ViewGroup) {
            for (i in 0 until root.childCount) {
                findTextViewWithText(root.getChildAt(i), expected)?.let { return it }
            }
        }
        return null
    }

    @Test
    fun mountsUpdatesBinaryPropsEmitsCustomEventShowsPlaceholderAndReleasesOnArt() {
        val gaugeFactory = RecordingFactory()
        val switchFactory = RecordingFactory()
        val ncRegistry = NvNativeComponentRegistry()
            .register("E2eGauge", gaugeFactory)
            .register("E2eSwitch", switchFactory)
        val compRegistry = NvComposeComponentRegistry()
            .register(NvNativeComponentComposeComponent(ncRegistry))

        val props1 = encodeProps(42L)
        val props2 = encodeProps(99L)
        resources[1] = NvResource(NativeComponent.PROPS_RESOURCE_KIND, ByteBuffer.wrap(NvNativeComponentSupport.encodePropsWords(props1)))
        resources[2] = NvResource(NativeComponent.PROPS_RESOURCE_KIND, ByteBuffer.wrap(NvNativeComponentSupport.encodePropsWords(props2)))
        resources[3] = NvResource(NativeComponent.PROPS_RESOURCE_KIND, ByteBuffer.wrap(NvNativeComponentSupport.encodePropsWords(props2.copyOf())))

        val host = FakeRuntimeHost(scene("E2eGauge", 1))
        val controller = NvSurfaceController(host, compRegistry)
        controller.start(NvSource.App("/libnv_nc_compose.so"))

        compose.setContent { NvSurface(controller, Modifier.size(240.dp, 200.dp)) }
        compose.waitForIdle()

        // 1. Initial mount with verbatim binary props, non-zero bounds, NV child composable, & mounted placeholder view.
        assertEquals(listOf("create:${props1.size}"), gaugeFactory.log)
        assertArrayEquals(props1, gaugeFactory.lastProps)
        compose.onNodeWithText("Native Child Content").assertIsDisplayed()
        val expectedPlaceholder = NvNativeComponentSupport.label("MissingComposeWidget")
        var gaugeBoundsOk = false
        var placeholderOk = false
        compose.runOnUiThread {
            val gv = gaugeFactory.lastView
            gaugeBoundsOk = gv != null && gv.isAttachedToWindow && gv.width > 0 && gv.height > 0
            val ph = findTextViewWithText(compose.activity.window.decorView, expectedPlaceholder)
            placeholderOk = ph != null && ph.isAttachedToWindow && ph.width > 0 && ph.height > 0
        }
        assertTrue("native factory view attached with non-zero bounds", gaugeBoundsOk)
        assertTrue("unregistered placeholder TextView mounted with non-zero bounds", placeholderOk)

        // 2. Binary props update invokes update() on same View; equal bytes under new resource id skips update().
        host.builder = scene("E2eGauge", 2)
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        assertEquals(listOf("create:${props1.size}", "update:${props2.size}"), gaugeFactory.log)
        assertArrayEquals(props2, gaugeFactory.lastProps)

        host.builder = scene("E2eGauge", 3)
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        assertEquals("equal bytes skip redundant update", 2, gaugeFactory.log.size)

        // 3. Custom event emission reaches runtime as non-bubbling custom event with verbatim payload.
        val payload = encodeProps(7L)
        compose.runOnIdle { assertTrue(gaugeFactory.emitter!!.emit("onGaugeChange", payload)) }
        val custom = host.rings.last()
        assertEquals(NvAbi.TABLE_CUSTOM, custom.table(0))
        assertEquals("onGaugeChange", custom.customName(0))
        assertArrayEquals(payload, custom.customData(0))
        assertTrue((custom.flags(0) and NvAbi.EVENT_FLAG_NO_BUBBLE) != 0)

        // 4. Rename remounts via key(snap.name): old factory releases, new factory creates.
        host.builder = scene("E2eSwitch", 2, includeMissing = false)
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        assertEquals(listOf("create:${props1.size}", "update:${props2.size}", "release"), gaugeFactory.log)
        assertEquals(listOf("create:${props2.size}"), switchFactory.log)

        // 5. Removal invokes AndroidView onRelease -> factory.release(view).
        host.builder = PackedSceneBuilder(8, 5L, 1).removed(host.builder.nodeId(2))
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        assertEquals(listOf("create:${props2.size}", "release"), switchFactory.log)
    }
}
