package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** Robolectric unit coverage for mixed text containers, scroll `ownText`, a11y dedup, RTL & letterSpacing. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
class NvMixedTextComposeTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val rings = ArrayList<EventRingReader>()
        override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) { this.listener = listener }
        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}
        override fun start(source: NvSource): Int = 0
        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = 0
        var textMeasurer: NativeRuntime.TextMeasurer? = null
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int {
            textMeasurer = measurer
            return 0
        }
        override fun render(): Boolean { listener?.invoke(scene.reader(), NvResourceLookup { null }); return true }
        override fun send(write: FrameHost.EventWriter): Int {
            val w = EventRingWriter(ByteBuffer.allocate(512), 1)
            write.write(w)
            rings.add(EventRingReader().attach(w.buffer().array().copyOf(w.length())))
            return 0
        }
        override fun scrollTo(nodeId: Int, xDp: Float, yDp: Float): Int = 0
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

    @Test
    fun truncatedParagraphPaintsTheCutAndExposesTheFullTextToScreenReaders() {
        val run = { text: String, node: Int ->
            io.github.nativeview.host.PackedSceneBuilder.RunSpec.simple(text, node, 0xFF000000.toInt(), 16f, 400)
        }
        val f1 = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 120f, 24f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .node(4, 2, 0f, 0f, 0f, 0f).inline(4)
            .paragraph(2, run("Read ", 3), run("the\u2026", 4))
            .truncatedFrom("Read the full article")
            // A selectable truncated paragraph puts its text in a nested node.
            .node(5, 1, 0f, 40f, 120f, 24f)
            .node(6, 5, 0f, 0f, 0f, 0f).inline(6)
            .paragraph(5, run("Select\u2026", 6))
            .truncatedFrom("Selectable long text")
        val typo = f1.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        f1.set(typo, 5, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.TEXT)
        val captured = capture(f1, NvResourceLookup { null })
        assertEquals("Read the\u2026", captured.at(f1.id(2)).text)
        assertEquals("Read the full article", captured.at(f1.id(2)).accessibilityText)

        val host = FakeHost(f1)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_truncation_unit.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 120.dp)) }
        compose.waitForIdle()

        val spoken = compose.onAllNodesWithText("Read the full article").fetchSemanticsNodes()
        assertEquals("one node exposes the logical text", 1, spoken.size)
        val texts = spoken[0].config[androidx.compose.ui.semantics.SemanticsProperties.Text]
        assertEquals("the painted cut is not read", listOf("Read the full article"), texts.map { it.text })
        assertEquals(0, compose.onAllNodesWithText("Read the\u2026").fetchSemanticsNodes().size)
        assertEquals(1, compose.onAllNodesWithText("Selectable long text").fetchSemanticsNodes().size)
        assertEquals(0, compose.onAllNodesWithText("Select\u2026").fetchSemanticsNodes().size)

        // The text fits again: the painted text is the spoken text.
        val f2 = TestScene(frameId = 2L, epoch = 1)
            .node(2, 1, 0f, 0f, 300f, 24f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .node(4, 2, 0f, 0f, 0f, 0f).inline(4)
            .paragraph(2, run("Read ", 3), run("the full article", 4))
        f2.dirty = intArrayOf(2)
        host.scene = f2
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        val again = compose.onAllNodesWithText("Read the full article").fetchSemanticsNodes()
        assertEquals(1, again.size)
        assertEquals(listOf("Read the full article"),
            again[0].config[androidx.compose.ui.semantics.SemanticsProperties.Text].map { it.text })
    }

    @Test
    fun rendersOwnTextInContainerAndScrollSuppressesDuplicateA11yLabelAndMapsRtlAndLetterSpacing() {
        val f1 = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 300f, 80f)
            .node(3, 2, 10f, 36f, 120f, 36f)
            .node(4, 1, 0f, 90f, 300f, 120f)
            .node(5, 4, 0f, 40f, 300f, 300f)
            .node(6, 1, 0f, 220f, 300f, 60f)
            .node(7, 6, 10f, 240f, 100f, 30f)
        val text = f1.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        f1.set(text, 2, NvTables.Text.TEXT, "Container Heading")
            .set(text, 3, NvTables.Text.TEXT, "Child Button")
            .set(text, 4, NvTables.Text.TEXT, "Scroll Own Heading")
            .set(text, 5, NvTables.Text.TEXT, "Scroll Body")
            .set(text, 6, NvTables.Text.TEXT, "Hidden From Duplicate A11y")
            .set(text, 7, NvTables.Text.TEXT, "Labeled Child")
        val scroll = f1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        f1.set(scroll, 4, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        val a11y = f1.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        f1.set(a11y, 6, NvTables.Accessibility.LABEL, "Explicit Container Label")
        val typo = f1.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        f1.set(typo, 2, NvTables.Typography.FONT_SIZE, 18f)
            .set(typo, 2, NvTables.Typography.LETTER_SPACING, 2.5f)
            .set(typo, 2, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.TEXT)
        val inter = f1.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        f1.setEvents(inter, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        f1.layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)

        val captured = capture(f1, NvResourceLookup { null })
        val node2Style = captured.at(f1.id(2)).textStyle
        assertEquals(NvRuntimeAbi.BASE_DIR_RTL, node2Style.baseDirection)
        assertEquals(2.5f, node2Style.letterSpacing, 0.001f)
        val composedStyle = node2Style.toCompose(Density(density = 2f, fontScale = 2f))
        assertEquals(TextDirection.Rtl, composedStyle.textDirection)
        assertEquals(1.25f, composedStyle.letterSpacing.value, 0.01f)

        val host = FakeHost(f1)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_mixed_unit.so"))

        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 320.dp)) }
        compose.waitForIdle()

        compose.onNodeWithText("Container Heading").assertIsDisplayed()
        compose.onNodeWithText("Child Button").assertIsDisplayed()
        compose.onNodeWithText("Scroll Own Heading").assertIsDisplayed()
        compose.onNodeWithText("Scroll Body").assertIsDisplayed()
        compose.onNodeWithContentDescription("Explicit Container Label").assertIsDisplayed()
        assertEquals(0, compose.onAllNodesWithText("Hidden From Duplicate A11y").fetchSemanticsNodes().size)

        // Delta frame updates container ownText and scroll ownText in place.
        val f2 = TestScene(frameId = 2L, epoch = 1)
            .node(2, 1, 0f, 0f, 300f, 80f)
            .node(3, 2, 10f, 36f, 120f, 36f)
            .node(4, 1, 0f, 90f, 300f, 120f)
            .node(5, 4, 0f, 40f, 300f, 300f)
            .node(6, 1, 0f, 220f, 300f, 60f)
            .node(7, 6, 10f, 240f, 100f, 30f)
        val text2 = f2.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        f2.set(text2, 2, NvTables.Text.TEXT, "Container Updated")
            .set(text2, 3, NvTables.Text.TEXT, "Child Button")
            .set(text2, 4, NvTables.Text.TEXT, "Scroll Heading Updated")
            .set(text2, 5, NvTables.Text.TEXT, "Scroll Body")
            .set(text2, 6, NvTables.Text.TEXT, "Hidden From Duplicate A11y")
            .set(text2, 7, NvTables.Text.TEXT, "Labeled Child")
        val scroll2 = f2.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        f2.set(scroll2, 4, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        val a11y2 = f2.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        f2.set(a11y2, 6, NvTables.Accessibility.LABEL, "Explicit Container Label")
        f2.dirty = intArrayOf(2, 4)

        host.scene = f2
        compose.runOnIdle { host.render() }
        compose.waitForIdle()

        compose.onNodeWithText("Container Updated").assertIsDisplayed()
        compose.onNodeWithText("Scroll Heading Updated").assertIsDisplayed()

        // Live fontScale change pushes EVENT_WINDOW_TEXT_SCALE and keeps NvComposeTextMeasurer at
        // 1.0x logical dp so scene font sizes (already scaled by TextScale) never double-scale.
        val measurer1x = host.textMeasurer!!
        val out1x = FloatArray(2)
        measurer1x.measure("Dynamic Type Compose Sample", 16f, 400, 400f, out1x)
        compose.runOnIdle { controller.onFontScaleChanged(1.5f) }
        compose.waitForIdle()
        val measurerAfter = host.textMeasurer!!
        val outAfter = FloatArray(2)
        measurerAfter.measure("Dynamic Type Compose Sample", 16f, 400, 400f, outAfter)
        org.junit.Assert.assertEquals(
            "Compose NvComposeTextMeasurer stays 1.0x for fixed scene fontSize (no double-scaling)",
            out1x[0],
            outAfter[0],
            0.5f,
        )
        val outScaledScene = FloatArray(2)
        measurerAfter.measure("Dynamic Type Compose Sample", 24f, 400, 400f, outScaledScene)
        org.junit.Assert.assertTrue(
            "App-scaled 24dp text measures strictly larger than 16dp (${out1x[0]}x${out1x[1]} -> ${outScaledScene[0]}x${outScaledScene[1]})",
            outScaledScene[0] > out1x[0] || outScaledScene[1] > out1x[1],
        )
    }
}
