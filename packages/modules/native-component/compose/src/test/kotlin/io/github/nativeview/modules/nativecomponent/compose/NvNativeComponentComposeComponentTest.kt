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
import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinWriter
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
        fun encodeProps(title: String, rating: Int, variant: String, interactive: Boolean): NvResource {
            val w = BinWriter(128)
            val m = w.beginMap(5)
            w.writeMapKey("title"); w.writeStr(title)
            w.writeMapKey("rating"); w.writeI64(rating.toLong())
            w.writeMapKey("maxRating"); w.writeI64(5L)
            w.writeMapKey("interactive"); w.writeBool(interactive)
            w.writeMapKey("variant"); w.writeStr(variant)
            w.end(m)
            return NvResource(
                NativeComponent.PROPS_RESOURCE_KIND,
                ByteBuffer.wrap(NvNativeComponentSupport.encodePropsWords(w.toByteArray())),
            )
        }

        fun decodeSummary(bytes: ByteArray): String {
            var title = "RatingCard"
            var rating = 3L
            var maxRating = 5L
            var interactive = true
            var variant = "detailed"
            val r = BinReader(bytes)
            val m = r.beginMap()
            repeat(m.count) {
                when (r.readMapKey()) {
                    "title" -> title = r.readStr()
                    "rating" -> rating = r.readI64()
                    "maxRating" -> maxRating = r.readI64()
                    "interactive" -> interactive = r.readBool()
                    "variant" -> variant = r.readStr()
                    else -> r.skipValue()
                }
            }
            r.end(m)
            return "$title [$rating/$maxRating] $variant ${if (interactive) "interactive" else "readonly"}"
        }

        var labelView: TextView? = null
        var emitter: NvNativeComponentFactory.Emitter? = null
        val factory = object : NvNativeComponentFactory {
            override fun create(context: Context, props: ByteArray, emit: NvNativeComponentFactory.Emitter): View {
                emitter = emit
                labelView = TextView(context).apply { text = decodeSummary(props) }
                return FrameLayout(context).apply { addView(labelView) }
            }

            override fun update(view: View, props: ByteArray) {
                labelView?.text = decodeSummary(props)
            }
        }

        val factories = NvNativeComponentRegistry().register("RatingCard", factory)
        resources[20] = encodeProps("Release Readiness", 3, "detailed", true)
        val host = FakeRuntimeHost(scene("RatingCard", 20))
        val controller = NvSurfaceController(
            host,
            NvComposeComponentRegistry().register(NvNativeComponentComposeComponent(factories)),
        )
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(240.dp, 120.dp)) }
        compose.waitForIdle()
        assertEquals("Release Readiness [3/5] detailed interactive", labelView?.text?.toString())

        resources[21] = encodeProps("Audio Engine Latency", 4, "compact", false)
        compose.runOnIdle {
            host.scene = scene("RatingCard", 21, dirty = intArrayOf(2))
            host.render()
        }
        compose.waitForIdle()
        assertEquals("Audio Engine Latency [4/5] compact readonly", labelView?.text?.toString())

        val evWriter = BinWriter(64)
        val m = evWriter.beginMap(3)
        evWriter.writeMapKey("rating"); evWriter.writeI64(5L)
        evWriter.writeMapKey("previousRating"); evWriter.writeI64(4L)
        evWriter.writeMapKey("source"); evWriter.writeStr("android_compose")
        evWriter.end(m)
        assertTrue(emitter!!.emit("onRate", evWriter.toByteArray()))
        assertTrue(emitter!!.emit("onReset", null))

        val rateEv = host.rings.last { it.count() > 0 && it.customName(0) == "onRate" }
        val r = BinReader(rateEv.customData(0))
        val em = r.beginMap()
        val fields = HashMap<String, Any>()
        repeat(em.count) {
            when (val k = r.readMapKey()) {
                "rating", "previousRating" -> fields[k] = r.readI64()
                "source" -> fields[k] = r.readStr()
                else -> r.skipValue()
            }
        }
        r.end(em)
        assertEquals(5L, fields["rating"])
        assertEquals(4L, fields["previousRating"])
        assertEquals("android_compose", fields["source"])
        val resetEv = host.rings.last { it.count() > 0 && it.customName(0) == "onReset" }
        assertEquals(0, resetEv.customData(0).size)
    }
}
