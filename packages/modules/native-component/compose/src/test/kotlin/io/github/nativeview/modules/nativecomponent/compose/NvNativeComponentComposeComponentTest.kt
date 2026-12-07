package io.github.nativeview.modules.nativecomponent.compose

import android.content.Context
import android.view.View
import android.widget.FrameLayout
import android.widget.TextView
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.modules.nativecomponent.NvNativeComponentFactory
import io.github.nativeview.modules.nativecomponent.NvNativeComponentRegistry
import io.github.nativeview.modules.nativecomponent.NvNativeComponentSupport
import io.github.nativeview.modules.nativecomponent.RatingCardTestCodec
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Robolectric Compose tests for [NvNativeComponentComposeComponent]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvNativeComponentComposeComponentTest {
    @get:Rule
    val compose = androidx.compose.ui.test.junit4.createComposeRule()

    private val resources = HashMap<Int, NvResource>()
    private val lookup = NvResourceLookup { id -> resources[id]?.let { NvResource(it.kind, it.bytes.duplicate()) } }

    private inner class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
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
            scene.frameId = nextFrame++
            listener?.invoke(scene.reader(), lookup)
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
        val views = ArrayList<View>()
        var emitter: NvNativeComponentFactory.Emitter? = null

        override fun create(context: Context, props: ByteArray, emit: NvNativeComponentFactory.Emitter): View {
            log.add("create:${props.toList()}")
            emitter = emit
            return FrameLayout(context).also { views.add(it) }
        }

        override fun update(view: View, props: ByteArray) {
            log.add("update:${props.toList()}")
        }

        override fun release(view: View) {
            log.add("release")
        }
    }

    private fun scene(name: String, props: Int, dirty: IntArray? = null): TestScene {
        val s = TestScene(epoch = 1).node(2, 1, 0f, 0f, 200f, 100f)
        val t = s.table(NativeComponent.KEY, NativeComponent.WORDS)
        s.set(t, 2, NativeComponent.COMPONENT, name).set(t, 2, NativeComponent.PROPS, props)
        s.dirty = dirty
        return s
    }

    private fun props(vararg b: Int) = NvResource(
        NativeComponent.PROPS_RESOURCE_KIND,
        ByteBuffer.wrap(NvNativeComponentSupport.encodePropsWords(ByteArray(b.size) { b[it].toByte() })),
    )

    @Test
    fun captureReadsNameAndPropsReusesUnchangedAndRejectsForeignKinds() {
        val registry = NvComposeComponentRegistry().register(NvNativeComponentComposeComponent(NvNativeComponentRegistry()))
        resources[4] = props(1, 2, 3)
        val s = scene("RNGauge", 4)
        val state = NvSceneState()
        NvSceneCapture.capture(s.reader(), lookup, state, registry)
        val snap = state[s.id(2)]!!.component as NvNativeComponentSnapshot
        assertEquals("RNGauge", snap.name)
        assertEquals(4, snap.resourceId)
        assertArrayEquals(byteArrayOf(1, 2, 3), snap.props)
        assertEquals(snap, NvNativeComponentSnapshot("RNGauge", byteArrayOf(1, 2, 3), 4))
        assertNotEquals(snap, NvNativeComponentSnapshot("RNGauge", byteArrayOf(1, 2), 4))

        val comp = NvNativeComponentComposeComponent(NvNativeComponentRegistry())
        val reader = s.reader()
        val table = reader.findTable(NativeComponent.KEY)!!
        val reused = comp.capture(reader, table, 2, NvResourceLookup { null }, snap) { true } as NvNativeComponentSnapshot
        assertSame(snap.props, reused.props)

        resources[4] = NvResource(Key64.ZERO, ByteBuffer.wrap(byteArrayOf(9)))
        val foreign = comp.capture(reader, table, 2, lookup, snap) { false } as NvNativeComponentSnapshot
        assertEquals(0, foreign.props.size)
    }

    @Test
    fun hostsFactoryViewUpdatesOnPropsRecreatesOnRenameAndEmitsCustomEvents() {
        val gauge = RecordingFactory()
        val other = RecordingFactory()
        val factories = NvNativeComponentRegistry().register("RNGauge", gauge).register("Other", other)
        resources[4] = props(1)
        val host = FakeRuntimeHost(scene("RNGauge", 4))
        val controller = NvSurfaceController(host, NvComposeComponentRegistry().register(NvNativeComponentComposeComponent(factories)))
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 100.dp)) }
        compose.waitForIdle()
        assertEquals(listOf("create:[1]"), gauge.log)

        assertTrue(gauge.emitter!!.emit("onChange", byteArrayOf(7)))
        val ev = host.rings.last { it.count() > 0 && it.customName(0) == "onChange" }
        assertEquals(host.scene.id(2), ev.node(0))
        assertArrayEquals(byteArrayOf(7), ev.customData(0))
        assertTrue(ev.flags(0) and NvAbi.EVENT_FLAG_NO_BUBBLE != 0)

        resources[5] = props(2, 3)
        compose.runOnIdle {
            host.scene = scene("RNGauge", 5, dirty = intArrayOf(2))
            host.render()
        }
        compose.waitForIdle()
        assertEquals("update:[2, 3]", gauge.log.last())
        assertEquals(1, gauge.views.size)

        val emitter = gauge.emitter!!
        compose.runOnIdle {
            host.scene = scene("Other", 5, dirty = intArrayOf(2))
            host.render()
        }
        compose.waitForIdle()
        assertEquals("release", gauge.log.last())
        assertEquals(listOf("create:[2, 3]"), other.log)
        assertFalse("released views no longer emit", emitter.emit("onChange", null))
    }

    @Test
    fun ratingCardDogfoodFactoryMountsUpdatesAndEmitsRateEventInCompose() {
        var labelView: TextView? = null
        var emitter: NvNativeComponentFactory.Emitter? = null
        val factory = object : NvNativeComponentFactory {
            override fun create(context: Context, props: ByteArray, emit: NvNativeComponentFactory.Emitter): View {
                emitter = emit
                labelView = TextView(context).apply { text = RatingCardTestCodec.decodeSummary(props) }
                return FrameLayout(context).apply { addView(labelView) }
            }

            override fun update(view: View, props: ByteArray) {
                labelView?.text = RatingCardTestCodec.decodeSummary(props)
            }
        }

        val factories = NvNativeComponentRegistry().register("RatingCard", factory)
        resources[20] = NvResource(
            NativeComponent.PROPS_RESOURCE_KIND,
            ByteBuffer.wrap(
                RatingCardTestCodec.encodePropsWords(
                    title = "Release Readiness",
                    rating = 3,
                    interactive = true,
                    variant = "detailed",
                    accentColor = 0xFF0B9EF5L,
                    highlightOpacity = 1.0,
                ),
            ),
        )
        val host = FakeRuntimeHost(scene("RatingCard", 20))
        val controller = NvSurfaceController(
            host,
            NvComposeComponentRegistry().register(NvNativeComponentComposeComponent(factories)),
        )
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(240.dp, 120.dp)) }
        compose.waitForIdle()
        assertEquals(
            "Release Readiness [3/5] detailed interactive accent=ff0b9ef5 opacity=1.00",
            labelView?.text?.toString(),
        )

        resources[21] = NvResource(
            NativeComponent.PROPS_RESOURCE_KIND,
            ByteBuffer.wrap(
                RatingCardTestCodec.encodePropsWords(
                    title = "Audio Engine Latency",
                    rating = 4,
                    interactive = false,
                    variant = "compact",
                    accentColor = 0xFF81B910L,
                    highlightOpacity = 0.55,
                ),
            ),
        )
        compose.runOnIdle {
            host.scene = scene("RatingCard", 21, dirty = intArrayOf(2))
            host.render()
        }
        compose.waitForIdle()
        assertEquals(
            "Audio Engine Latency [4/5] compact readonly accent=ff81b910 opacity=0.55",
            labelView?.text?.toString(),
        )

        assertTrue(emitter!!.emit("onRate", RatingCardTestCodec.encodeRateEvent(5L, 4L, "android_compose")))
        assertTrue(emitter!!.emit("onReset", null))

        val rateEv = host.rings.last { it.count() > 0 && it.customName(0) == "onRate" }
        val fields = RatingCardTestCodec.decodeRateEvent(rateEv.customData(0))
        assertEquals(5L, fields["rating"])
        assertEquals(4L, fields["previousRating"])
        assertEquals("android_compose", fields["source"])
        val resetEv = host.rings.last { it.count() > 0 && it.customName(0) == "onReset" }
        assertEquals(0, resetEv.customData(0).size)
    }
}
