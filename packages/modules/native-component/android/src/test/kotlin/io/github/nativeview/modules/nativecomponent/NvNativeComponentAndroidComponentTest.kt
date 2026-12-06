package io.github.nativeview.modules.nativecomponent

import android.content.Context
import android.view.View
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentPolicy
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** Robolectric verification of [NvNativeComponentAndroidComponent] mounted through [NvSceneRenderer]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvNativeComponentAndroidComponentTest {
    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var registry: NvNativeComponentRegistry
    private lateinit var component: NvNativeComponentAndroidComponent
    private lateinit var host: FakeHost

    private class FakeHost : FrameHost {
        val resources = HashMap<Int, ByteArray>()
        val kinds = HashMap<Int, Key64>()
        val events = ArrayList<EventRingReader>()
        var lastKind: Key64 = Key64.ZERO

        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            events.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
            return 0
        }

        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resourceKind(): Key64 = lastKind
        override fun resource(id: Int): ByteBuffer? {
            lastKind = kinds[id] ?: NativeComponent.PROPS_RESOURCE_KIND
            return resources[id]?.let { ByteBuffer.wrap(it) }
        }
    }

    /** Records every factory call and each [FrameLayout]'s current props (the renderer owns `View.tag`). */
    private class RecordingFactory(val emitDuringUpdate: Boolean = false) : NvNativeComponentFactory {
        val log = ArrayList<String>()
        val emitters = HashMap<View, NvNativeComponentFactory.Emitter>()
        val props = HashMap<View, ByteArray>()

        override fun create(context: Context, props: ByteArray, emit: NvNativeComponentFactory.Emitter): View {
            log.add("create:${props.toList()}")
            return FrameLayout(context).also {
                this.props[it] = props
                emitters[it] = emit
            }
        }

        override fun update(view: View, props: ByteArray) {
            log.add("update:${props.toList()}")
            this.props[view] = props
            if (emitDuringUpdate) emitters[view]!!.emit("onEcho", props)
        }

        override fun release(view: View) {
            log.add("release")
        }
    }

    @Before
    fun setUp() {
        val context = RuntimeEnvironment.getApplication()
        root = FrameLayout(context)
        registry = NvNativeComponentRegistry()
        component = NvNativeComponentAndroidComponent(registry)
        renderer = NvSceneRenderer(context, root, 2f)
        renderer.registerComponent(component)
        host = FakeHost()
    }

    private fun frame(frameId: Long, name: String, props: Int, dirty: IntArray? = null): TestScene {
        val s = TestScene(frameId = frameId, epoch = 1).node(2, 1, 0f, 0f, 100f, 40f)
        s.dirty = dirty
        val t = s.table(NativeComponent.KEY, NativeComponent.WORDS)
        s.primary(2, 0).set(t, 2, NativeComponent.COMPONENT, name).set(t, 2, NativeComponent.PROPS, props)
        return s
    }

    private fun apply(s: TestScene): TestScene {
        renderer.apply(s.reader(), host)
        return s
    }

    @Test
    fun registeredFactoryCreatesUpdatesOnPropsChangeAndReleases() {
        val factory = RecordingFactory()
        registry.register("RNGauge", factory)
        host.resources[7] = byteArrayOf(1, 2)
        val f1 = apply(frame(1, "RNGauge", 7))
        val view = renderer.viewOf(f1.id(2))!!
        assertArrayEquals(byteArrayOf(1, 2), factory.props[view])
        assertEquals(listOf("create:[1, 2]"), factory.log)

        // Same bytes under the same id: no update.
        apply(frame(2, "RNGauge", 7))
        assertEquals(1, factory.log.size)

        // New props resource id with new bytes: one update on the same view.
        host.resources[8] = byteArrayOf(3)
        apply(frame(3, "RNGauge", 8))
        assertSame(view, renderer.viewOf(f1.id(2)))
        assertEquals("update:[3]", factory.log.last())

        // In-place resource mutation without a dirty row: update through onDirtyResource.
        host.resources[8] = byteArrayOf(4, 5)
        apply(frame(4, "RNGauge", 8, dirty = intArrayOf()).also { it.dirtyResources.add(8) })
        assertEquals("update:[4, 5]", factory.log.last())

        apply(TestScene(frameId = 5, epoch = 1).also { it.removed.add(it.id(2)) })
        assertEquals("release", factory.log.last())
        assertEquals(0, component.liveViews())
    }

    @Test
    fun nameChangeRecreatesTheView() {
        val a = RecordingFactory()
        val b = RecordingFactory()
        registry.register("A", a).register("B", b)
        val f1 = apply(frame(1, "A", 0))
        val first = renderer.viewOf(f1.id(2))
        apply(frame(2, "B", 0))
        assertNotSame(first, renderer.viewOf(f1.id(2)))
        assertEquals(listOf("create:[]", "release"), a.log)
        assertEquals(listOf("create:[]"), b.log)
        assertEquals(1, component.liveViews())
    }

    @Test
    fun unregisteredAndOversizedNamesRenderThePlaceholder() {
        val f1 = apply(frame(1, "MissingThing", 0))
        val ph = renderer.viewOf(f1.id(2)) as TextView
        assertEquals("Unregistered native component: MissingThing", ph.text.toString())
        assertEquals(NvNativeComponentSupport.strokeArgb(), ph.currentTextColor)
        assertFalse("second placeholder of a name does not warn again", NvNativeComponentSupport.warnOnce("MissingThing"))

        val long = "x".repeat(NvNativeComponentPolicy.NATIVE_COMPONENT_MAX_NAME_BYTES + 1)
        registry.register(long, RecordingFactory())
        assertNull(registry.find(long))
        assertTrue(registry.find("x".repeat(NvNativeComponentPolicy.NATIVE_COMPONENT_MAX_NAME_BYTES)) == null)
        apply(frame(2, long, 0))
        assertTrue(renderer.viewOf(f1.id(2)) is TextView)
    }

    @Test
    fun eventsAreNonBubblingCustomEventsWithPayloadAndDroppedAfterDestroy() {
        val factory = RecordingFactory()
        registry.register("RNSwitch", factory)
        val f1 = apply(frame(1, "RNSwitch", 0))
        val view = renderer.viewOf(f1.id(2))!!
        val emit = factory.emitters[view]!!
        assertTrue(emit.emit("onChange", byteArrayOf(9, 8)))
        val ev = host.events.single()
        assertEquals(f1.id(2), ev.node(0))
        assertEquals("onChange", ev.customName(0))
        assertArrayEquals(byteArrayOf(9, 8), ev.customData(0))
        assertTrue(ev.flags(0) and NvAbi.EVENT_FLAG_NO_BUBBLE != 0)
        assertFalse("empty names are dropped", emit.emit("", null))

        apply(TestScene(frameId = 2, epoch = 1).also { it.removed.add(it.id(2)) })
        assertFalse(emit.emit("onChange", null))
        assertEquals(1, host.events.size)
    }

    @Test
    fun emitsDuringReconciliationAreDropped() {
        val factory = RecordingFactory(emitDuringUpdate = true)
        registry.register("Echo", factory)
        host.resources[3] = byteArrayOf(1)
        apply(frame(1, "Echo", 0))
        apply(frame(2, "Echo", 3))
        assertEquals("update:[1]", factory.log.last())
        assertTrue(host.events.isEmpty())
    }

    @Test
    fun mismatchedKindAndOversizedPropsReadAsEmpty() {
        val big = ByteBuffer.allocate(NvNativeComponentPolicy.NATIVE_COMPONENT_MAX_PROPS_BYTES + 1)
        assertEquals(0, NvNativeComponentSupport.props(NativeComponent.PROPS_RESOURCE_KIND, big).size)
        assertEquals(0, NvNativeComponentSupport.props(Key64.ZERO, ByteBuffer.wrap(byteArrayOf(1))).size)
        val buf = ByteBuffer.wrap(byteArrayOf(0, 1, 2)).position(1) as ByteBuffer
        assertArrayEquals(byteArrayOf(1, 2), NvNativeComponentSupport.props(NativeComponent.PROPS_RESOURCE_KIND, buf))
        assertEquals(1, buf.position())
    }

    @Test
    fun placeholderColorsUnpackEngineRgba() {
        assertEquals(0x26D946EF, NvNativeComponentSupport.fillArgb())
        assertEquals(0xFFA21CAF.toInt(), NvNativeComponentSupport.strokeArgb())
        assertEquals(0x80030201.toInt(), NvNativeComponentSupport.argb(0x80010203L))
    }

    @Test
    fun childContainerDefaultsToTheFactoryViewGroupAndNoneForPlaceholders() {
        registry.register("Box", RecordingFactory())
        val f1 = apply(frame(1, "Box", 0))
        val view = renderer.viewOf(f1.id(2))!!
        assertSame(view, component.childContainer(view))
        apply(frame(2, "Nope", 0))
        assertNull(component.childContainer(renderer.viewOf(f1.id(2))!!))
    }
}
