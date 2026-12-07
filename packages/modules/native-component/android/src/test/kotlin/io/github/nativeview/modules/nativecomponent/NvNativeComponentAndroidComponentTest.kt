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
import java.nio.ByteOrder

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
        host.resources[7] = NvNativeComponentSupport.encodePropsWords(byteArrayOf(1, 2))
        val f1 = apply(frame(1, "RNGauge", 7))
        val view = renderer.viewOf(f1.id(2))!!
        assertArrayEquals(byteArrayOf(1, 2), factory.props[view])
        assertEquals(listOf("create:[1, 2]"), factory.log)

        // Same bytes under the same id: no update.
        apply(frame(2, "RNGauge", 7))
        assertEquals(1, factory.log.size)

        // New props resource id with new bytes: one update on the same view.
        host.resources[8] = NvNativeComponentSupport.encodePropsWords(byteArrayOf(3))
        apply(frame(3, "RNGauge", 8))
        assertSame(view, renderer.viewOf(f1.id(2)))
        assertEquals("update:[3]", factory.log.last())

        // In-place resource mutation without a dirty row: update through onDirtyResource.
        host.resources[8] = NvNativeComponentSupport.encodePropsWords(byteArrayOf(4, 5))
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
        host.resources[3] = NvNativeComponentSupport.encodePropsWords(byteArrayOf(1))
        apply(frame(1, "Echo", 0))
        apply(frame(2, "Echo", 3))
        assertEquals("update:[1]", factory.log.last())
        assertTrue(host.events.isEmpty())
    }

    @Test
    fun mismatchedKindAndMalformedFramingPropsReadAsEmpty() {
        val kind = NativeComponent.PROPS_RESOURCE_KIND
        val maxProps = NvNativeComponentPolicy.NATIVE_COMPONENT_MAX_PROPS_BYTES

        val big = ByteBuffer.allocate(maxProps + 8)
        assertEquals(0, NvNativeComponentSupport.props(kind, big).size)

        // Truncated < 4 bytes.
        for (n in 0..3) {
            assertEquals(0, NvNativeComponentSupport.props(kind, ByteBuffer.allocate(n)).size)
        }

        // Unaligned lengths (5, 6, 7 bytes).
        for (n in 5..7) {
            val unaligned = ByteBuffer.allocate(n).order(ByteOrder.LITTLE_ENDIAN).putInt(1)
            unaligned.flip()
            assertEquals(0, NvNativeComponentSupport.props(kind, unaligned).size)
        }

        // Signed-negative lengths (Int.MIN_VALUE = 0x80000000 and -1 = 0xFFFFFFFF), len == 0, over-cap.
        for (badLen in intArrayOf(Int.MIN_VALUE, -1, 0, maxProps + 1)) {
            val hdr = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putInt(badLen)
            hdr.flip()
            assertEquals(0, NvNativeComponentSupport.props(kind, hdr).size)
        }
        val overCapLen = maxProps + 1
        val overCapPadded = (overCapLen + 3) and 3.inv()
        val overCapBuf = ByteBuffer.allocate(4 + overCapPadded).order(ByteOrder.LITTLE_ENDIAN)
        overCapBuf.putInt(overCapLen)
        overCapBuf.rewind()
        assertEquals(0, NvNativeComponentSupport.props(kind, overCapBuf).size)

        // Mismatched payload length: short payload and trailing extra word.
        val shortPayload = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putInt(8)
        shortPayload.rewind()
        assertEquals(0, NvNativeComponentSupport.props(kind, shortPayload).size)

        val trailingWord = ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN).putInt(2)
        trailingWord.put(0xAA.toByte()).put(0xBB.toByte())
        trailingWord.rewind()
        assertEquals(0, NvNativeComponentSupport.props(kind, trailingWord).size)

        val valid = NvNativeComponentSupport.encodePropsWords(byteArrayOf(1, 2))
        assertEquals(0, NvNativeComponentSupport.props(Key64.ZERO, ByteBuffer.wrap(valid)).size)
        val nonZeroPad = valid.copyOf().also { it[it.lastIndex] = 0x7F }
        assertEquals(0, NvNativeComponentSupport.props(kind, ByteBuffer.wrap(nonZeroPad)).size)
        val shifted = ByteArray(1 + valid.size).also { System.arraycopy(valid, 0, it, 1, valid.size) }
        val buf = ByteBuffer.wrap(shifted).position(1) as ByteBuffer
        assertArrayEquals(byteArrayOf(1, 2), NvNativeComponentSupport.props(kind, buf))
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

    @Test
    fun ratingCardDogfoodFactoryDecodesPropsUpdatesTextViewAndEmitsRateEvent() {
        lateinit var labelView: TextView
        lateinit var emitter: NvNativeComponentFactory.Emitter
        val factory = object : NvNativeComponentFactory {
            override fun create(context: Context, props: ByteArray, emit: NvNativeComponentFactory.Emitter): View {
                emitter = emit
                labelView = TextView(context).apply { text = RatingCardTestCodec.decodeSummary(props) }
                return FrameLayout(context).apply { addView(labelView) }
            }

            override fun update(view: View, props: ByteArray) {
                labelView.text = RatingCardTestCodec.decodeSummary(props)
            }
        }

        registry.register("RatingCard", factory)
        host.resources[10] = RatingCardTestCodec.encodePropsWords(
            title = "Release Readiness",
            rating = 3,
            interactive = true,
            variant = "detailed",
            accentColor = 0xFF0B9EF5L,
            highlightOpacity = 1.0,
        )
        val f1 = apply(frame(1, "RatingCard", 10))
        assertEquals(
            "Release Readiness [3/5] detailed interactive accent=ff0b9ef5 opacity=1.00",
            labelView.text.toString(),
        )

        host.resources[11] = RatingCardTestCodec.encodePropsWords(
            title = "Audio Engine Latency",
            rating = 4,
            interactive = false,
            variant = "compact",
            accentColor = 0xFF81B910L,
            highlightOpacity = 0.55,
        )
        apply(frame(2, "RatingCard", 11))
        assertEquals(
            "Audio Engine Latency [4/5] compact readonly accent=ff81b910 opacity=0.55",
            labelView.text.toString(),
        )

        assertTrue(emitter.emit("onRate", RatingCardTestCodec.encodeRateEvent(5L, 4L, "android_views")))
        assertTrue(emitter.emit("onReset", null))
        assertEquals(2, host.events.size)
        assertEquals(f1.id(2), host.events[0].node(0))
        assertEquals("onRate", host.events[0].customName(0))
        val fields = RatingCardTestCodec.decodeRateEvent(host.events[0].customData(0))
        assertEquals(5L, fields["rating"])
        assertEquals(4L, fields["previousRating"])
        assertEquals("android_views", fields["source"])
        assertEquals("onReset", host.events[1].customName(0))
        assertEquals(0, host.events[1].customData(0).size)
    }
}
