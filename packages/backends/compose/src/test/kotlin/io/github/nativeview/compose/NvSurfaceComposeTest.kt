package io.github.nativeview.compose

import android.graphics.Insets as AndroidInsets
import android.view.RoundedCorner
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.internal.NvWindowInsetsBridge
import io.github.nativeview.host.TextRes
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** `NvSurface` composition under Robolectric: rendered nodes, semantics, input → runtime events. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)  // real text measurement (legacy mode fakes glyph widths)
class NvSurfaceComposeTest {
    @get:Rule
    val compose = createComposeRule()

    private fun scene(): TestScene {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 10f, 10f, 200f, 30f)
            .node(4, 2, 10f, 50f, 200f, 40f)
            .node(5, 2, 10f, 100f, 120f, 44f)
            .node(6, 2, 10f, 150f, 120f, 30f)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(text, 3, NvTables.Text.TEXT, "Hello NV").set(text, 5, NvTables.Text.TEXT, "Submit").set(text, 6, NvTables.Text.TEXT, "secret")
        val interaction = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.setEvents(interaction, 5, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s.set(a11y, 5, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON).set(a11y, 5, NvTables.Accessibility.LABEL, "Submit form")
            .set(a11y, 6, NvTables.Accessibility.HIDDEN, 1)
        val debug = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(debug, 5, NvTables.DebugId.TEST_ID, "submit-btn")
        return s
    }

    @Test
    fun rendersTheSceneAndSendsInputBack() {
        val host = FakeRuntimeHost(scene())
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }

        compose.onNodeWithText("Hello NV").assertIsDisplayed()
        compose.onNodeWithContentDescription("Submit form").assertExists()
        assertEquals("hidden nodes leave the semantics tree", 0, compose.onAllNodesWithText("secret").fetchSemanticsNodes().size)
        assertEquals(listOf(300f, 400f), host.viewports.last().take(2))

        assertTrue(
            "mounting a text field sends no focus / blur: ${host.rings.map { it.table(0) to it.event(0) }}",
            host.rings.none {
                it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR) ||
                    it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS)
            },
        )
        compose.onNodeWithTag("submit-btn").performClick()
        val press = host.rings.last()
        assertTrue(press.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(0x1000005, press.node(0))

        val measurer = host.measurer
        assertTrue("Compose text measurer installed", measurer is NvComposeTextMeasurer)
        val out = FloatArray(2)
        measurer!!.measure("Hello NV", 16f, 400, Float.POSITIVE_INFINITY, out)
        assertTrue("measured ${out.toList()}", out[0] > 0f && out[1] > 0f)
        val huge = FloatArray(2)
        measurer.measure("Hello NV", 16f, 400, 1e9f, huge)
        assertEquals("widths past Constraints are unconstrained", out.toList(), huge.toList())
        val nan = FloatArray(2)
        measurer.measure("Hello NV", Float.NaN, 400, Float.NaN, nan)
        assertEquals("NaN size / width fall back to defaults", out.toList(), nan.toList())
        val empty = FloatArray(2)
        measurer.measure("", 16f, 400, Float.POSITIVE_INFINITY, empty)
        assertTrue("empty text keeps a line height: ${empty.toList()}", empty[0] == 0f && empty[1] > 0f)
        val spaces = FloatArray(2)
        measurer.measure("   ", 16f, 400, 0f, spaces)
        assertTrue("whitespace-only min-content: ${spaces.toList()}", spaces[1] > 0f)
        val narrow = FloatArray(2)
        measurer.measure("Hello NV", 16f, 400, 0f, narrow)
        assertTrue("min-content wraps: ${narrow.toList()} vs ${out.toList()}", narrow[0] < out[0] && narrow[1] > out[1])

        // Multi-run paragraph measurement and hit-testing: per-run sizing, HIDDEN skip, trailing whitespace miss.
        val multiOut = FloatArray(2)
        val multiText = "Hello hidden World"
        val hidden = io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN
        val multi = io.github.nativeview.host.ParagraphRunsBuilder(multiText)
            .run(0, 6, 16f).node(10)
            .run(6, 13, 16f).node(11).flags(hidden).family("monospace")
            .run(13, 18, 24f).node(12).weight(700).family("serif")
            .baseDirection(NvRuntimeAbi.BASE_DIR_LTR).build()
        measurer.measureParagraph(multi, 400f, multiOut)
        assertTrue("multi-run measured ${multiOut.toList()}", multiOut[0] > 0f && multiOut[1] > 0f)
        val midY = multiOut[1] * 0.5f
        assertEquals(10, measurer.hitTestParagraph(multi, 400f, 4f, midY))
        assertEquals(0, measurer.hitTestParagraph(multi, 400f, multiOut[0] * 0.45f, midY))
        assertEquals(12, measurer.hitTestParagraph(multi, 400f, multiOut[0] - 4f, midY))
        assertEquals(0, measurer.hitTestParagraph(multi, 400f, multiOut[0] + 40f, midY))
        // Right-aligned single run inside 400dp box: left edge misses, right edge hits!
        val right = io.github.nativeview.host.ParagraphRunsBuilder("Hello").run(0, 5, 16f).node(42).family("monospace")
            .align(NvTables.Values.TextAlign.RIGHT).baseDirection(NvRuntimeAbi.BASE_DIR_LTR).build()
        assertEquals(0, measurer.hitTestParagraph(right, 400f, 4f, midY))
        assertEquals(42, measurer.hitTestParagraph(right, 400f, 396f, midY))
        // Tabular figures give every digit one advance in measurement.
        fun digits(text: String, features: String?) = FloatArray(2).also {
            measurer.measureParagraph(
                io.github.nativeview.host.ParagraphRunsBuilder(text).run(0, text.length, 40f).features(features).build(),
                Float.POSITIVE_INFINITY, it,
            )
        }[0]
        assertEquals(digits("1111111111", "\"tnum\" 1"), digits("0000000000", "\"tnum\" 1"), 0.01f)

        // Capture skips inline descendants and populates multi-run paragraph runs (incl. fontFamily) on the paragraph root.
        val ps = TestScene()
            .node(2, 1, 0f, 0f, 240f, 30f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .node(4, 2, 0f, 0f, 0f, 0f).inline(4)
            .paragraph(
                2,
                io.github.nativeview.host.PackedSceneBuilder.RunSpec("Hi ", 3, 0xFF000000.toInt(), 0, 16f, 0f, 0f, "", 400, 0, 0, 0, 0),
                io.github.nativeview.host.PackedSceneBuilder.RunSpec("Bold", 4, 0xFF0000FF.toInt(), 0, 20f, 0f, 0f, "", 700, 0, 0, 0, 0)
                    .withFontFamilyRes(77),
            )
        val monoBytes = requireNotNull(TextRes.encode("monospace"))
        val captured = capture(ps, NvResourceLookup { id ->
            if (id == 77) NvResource(TextRes.KIND, ByteBuffer.wrap(monoBytes)) else null
        })
        val pNode = captured.at(ps.id(2))
        assertEquals(NvNodeKind.TEXT, pNode.kind)
        assertEquals("Hi Bold", pNode.text)
        assertEquals(2, pNode.runs.size)
        assertEquals("monospace", pNode.runs[1].fontFamily)
        assertTrue("inline children are not box children of paragraph root", pNode.children.isEmpty())
        assertEquals("inline nodes are excluded from captured slots", null, captured[ps.id(3)])
        assertEquals("inline nodes are excluded from captured slots", null, captured[ps.id(4)])

        // P1-A: Single-run compiled paragraph with inline-child style (red, bold, underline, kern)
        // must still populate `runs` so Compose renders run-level styling instead of root textStyle.
        val oneRunScene = TestScene()
            .node(2, 1, 0f, 0f, 200f, 30f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .paragraph(
                2,
                io.github.nativeview.host.PackedSceneBuilder.RunSpec(
                    "HoveredLink", 3, 0xFF0000FF.toInt(), 0, 18f, 2f, 0f, "", 700, 0,
                    0, NvTables.Values.TextDecoration.UNDERLINE, 0,
                ),
            )
        val oneCaptured = capture(oneRunScene, NvResourceLookup { null })
        val oneNode = oneCaptured.at(oneRunScene.id(2))
        assertEquals(1, oneNode.runs.size)
        assertEquals(0xFF0000FF.toInt(), oneNode.runs[0].color)
        assertEquals(700, oneNode.runs[0].fontWeight)
        assertEquals(NvTables.Values.TextDecoration.UNDERLINE, oneNode.runs[0].decoration)
        assertEquals(2f, oneNode.runs[0].letterSpacing, 0.01f)

        // P2-B: Multi-token CSS font-family stack walks past uninstalled families to generic fallback.
        assertEquals(androidx.compose.ui.text.font.FontFamily.Monospace, composeFontFamily("\"JetBrains Mono\", monospace"))
        assertEquals(androidx.compose.ui.text.font.FontFamily.Serif, composeFontFamily("'NonExistentFont', serif"))
    }

    /** Column(2) → [scroll(3) → [rows 4, 5], box(6), box(7), disabled box(8), hidden button(9)]. */
    private fun richScene(epoch: Int = 0): TestScene {
        val s = TestScene(epoch = epoch)
            .node(2, 1, 0f, 0f, 300f, 600f)
            .node(3, 2, 0f, 0f, 300f, 100f)
            .node(4, 3, 0f, 0f, 300f, 80f)
            .node(5, 3, 0f, 80f, 300f, 80f)
            .node(6, 2, 0f, 110f, 32f, 32f)
            .node(7, 2, 0f, 150f, 100f, 40f)
            .node(8, 2, 0f, 200f, 200f, 40f)
            .node(9, 2, 0f, 250f, 120f, 44f)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(text, 4, NvTables.Text.TEXT, "Row A").set(text, 5, NvTables.Text.TEXT, "Row B").set(text, 9, NvTables.Text.TEXT, "Ghost")
        val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(scroll, 3, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        val interaction = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(interaction, 8, NvTables.Interaction.DISABLED, 1)
            .setEvents(interaction, 9, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val visual = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(visual, 9, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.HIDDEN).set(visual, 9, NvTables.Visual.OPACITY, 1f)
        val debug = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(debug, 8, NvTables.DebugId.TEST_ID, "disabled-node").set(debug, 9, NvTables.DebugId.TEST_ID, "ghost")
        return s
    }

    @Test
    fun scrollDisabledAndHiddenNodes() {
        val host = FakeRuntimeHost(richScene())
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 600.dp)) }

        compose.onNodeWithText("Row A").assertIsDisplayed()
        compose.onNodeWithText("Row B").assertExists()
        compose.onNodeWithTag("disabled-node").assertIsNotEnabled()
        assertEquals("hidden nodes leave the semantics tree", 0, compose.onAllNodesWithText("Ghost").fetchSemanticsNodes().size)
        assertEquals("and the tagged tree", 0, compose.onAllNodesWithTag("ghost").fetchSemanticsNodes().size)
    }

    @Test
    fun visibleChildrenOfAHiddenContainerTakeNoInput() {
        // Hidden column(2) → visible pressable button(3).
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 120f, 44f)
        val visual = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(visual, 2, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.HIDDEN).set(visual, 2, NvTables.Visual.OPACITY, 1f)
        s.set(s.table(NvTables.Text.KEY, NvTables.Text.WORDS), 3, NvTables.Text.TEXT, "Go")
        s.setEvents(
            s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS),
            3,
            NvTables.Interaction.EVENTS_WORD,
            NvTables.Values.InteractionEventSet.PRESS,
        )
        val debug = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(debug, 3, NvTables.DebugId.TEST_ID, "go")
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()
        assertEquals("no semantics under a hidden ancestor", 0, compose.onAllNodesWithTag("go", useUnmergedTree = true).fetchSemanticsNodes().size)
        assertTrue("no press / focus event", host.rings.none {
            it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) ||
                it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS)
        })
    }

    @Test
    fun aBothAxesScrollReportsBothAxesTogether() {
        // Scroll container(3) scrolling BOTH at runtime offset (30, 45) over a 400x400 row(4).
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 200f, 200f).node(4, 3, 0f, 0f, 400f, 400f)
            .scroll(3, 30f, 45f)
        s.set(s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 3, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.BOTH)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 4, NvTables.DebugId.TEST_ID, "content")
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()
        assertTrue("restoring the runtime offset sends nothing", host.scrolls.isEmpty())

        compose.onNodeWithTag("content").performTouchInput { swipeUp() }
        compose.waitForIdle()
        assertTrue("the vertical gesture reached the runtime", host.scrolls.isNotEmpty())
        assertTrue("no horizontal delta: ${host.scrolls}", host.scrolls.all { it.second == 0f })
        val scroll = host.rings.last { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }
        assertEquals("the untouched axis keeps its position (not 0)", 30f, scroll.payloadF32(0, 0), 0.5f)
        assertTrue("vertical position advanced: ${scroll.payloadF32(0, 1)}", scroll.payloadF32(0, 1) > 45f)
        val dySum = host.scrolls.sumOf { it.third.toDouble() }.toFloat()
        assertEquals("deltas add up to the absolute position", scroll.payloadF32(0, 1) - 45f, dySum, 0.5f)
    }

    @Test
    fun scrollPagingSnapsOnSettleAndSuppressesProgrammatic() {
        fun buildScene(paging: Boolean, listenSnap: Boolean, disabled: Boolean, scrollY: Float = 0f): TestScene {
            val s = TestScene()
                .node(2, 1, 0f, 0f, 200f, 200f)
                .node(3, 2, 0f, 0f, 200f, 600f)
                .also { if (scrollY != 0f) it.scroll(2, 0f, scrollY) }
            val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
            s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
            s.set(sc, 2, NvTables.Scroll.PAGING, if (paging) 1 else 0)
            s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD,
                NvTables.Values.ScrollEventSet.SCROLL or (if (listenSnap) NvTables.Values.ScrollEventSet.SNAP else 0))
            if (disabled) {
                val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
                s.set(inter, 2, NvTables.Interaction.DISABLED, 1)
            }
            s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 3, NvTables.DebugId.TEST_ID, "page-content")
            return s
        }
        val s1 = buildScene(paging = true, listenSnap = true, disabled = false, scrollY = 200f)
        val host = FakeRuntimeHost(s1)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 200.dp)) }
        compose.waitForIdle()
        assertTrue("programmatic initial scroll emits zero snap events",
            host.rings.none { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) })

        // User swipe up advances past page 1 -> snaps to page multiple (200f or 400f) and emits SCROLL_EVENT_SNAP.
        compose.onNodeWithTag("page-content").performTouchInput { swipeUp() }
        compose.waitForIdle()
        val snaps = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) }
        assertEquals("one snap event after user swipe settle", 1, snaps.size)
        val snappedY = snaps[0].payloadF32(0, 1)
        assertEquals("snapped to exact 200dp page multiple ($snappedY)", 0f, snappedY % 200f, 0.5f)
        assertEquals(600f, snaps[0].payloadF32(0, 3), 0.5f)
    }

    @Test
    fun scrollSnapIsSuppressedWhenPagingOffOrUnlistenedOrDisabled() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 200f, 600f)
        val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 3, NvTables.DebugId.TEST_ID, "supp-content")
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 200.dp)) }
        compose.waitForIdle()
        for ((paging, listenSnap, disabled) in listOf(
            Triple(true, false, false),
            Triple(false, true, false),
            Triple(true, true, true),
        )) {
            s.set(sc, 2, NvTables.Scroll.PAGING, if (paging) 1 else 0)
            s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD,
                NvTables.Values.ScrollEventSet.SCROLL or (if (listenSnap) NvTables.Values.ScrollEventSet.SNAP else 0))
            s.set(inter, 2, NvTables.Interaction.DISABLED, if (disabled) 1 else 0)
            s.dirty = intArrayOf(2)
            compose.runOnIdle { controller.render() }
            compose.waitForIdle()
            host.rings.clear()
            compose.onNodeWithTag("supp-content").performTouchInput { swipeUp() }
            compose.waitForIdle()
            assertTrue("no snap for paging=$paging listen=$listenSnap disabled=$disabled",
                host.rings.none { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) })
        }
    }

    @Test
    fun scrollPagingProgrammaticCancelAndAncestorDeltaDisable() {
        val s = TestScene()
            .node(10, 1, 0f, 0f, 200f, 200f)
            .node(2, 10, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 200f, 600f)
        val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.set(sc, 2, NvTables.Scroll.PAGING, 1)
        s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD,
            NvTables.Values.ScrollEventSet.SCROLL or NvTables.Values.ScrollEventSet.SNAP)
        s.set(inter, 10, NvTables.Interaction.DISABLED, 0)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 3, NvTables.DebugId.TEST_ID, "anc-content")
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 200.dp)) }
        compose.waitForIdle()

        // 1. Incremental delta frame disabling ONLY ancestor (10) blocks scroll/snap on clean descendant (2).
        s.set(inter, 10, NvTables.Interaction.DISABLED, 1)
        s.dirty = intArrayOf(10)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        host.rings.clear()
        compose.onNodeWithTag("anc-content").performTouchInput { swipeUp() }
        compose.waitForIdle()
        assertTrue("ancestor delta disable suppresses snap",
            host.rings.none { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) })

        // 2. Incremental delta frame re-enabling ONLY ancestor (10) restores snapping on clean descendant (2).
        s.set(inter, 10, NvTables.Interaction.DISABLED, 0)
        s.dirty = intArrayOf(10)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        host.rings.clear()
        compose.onNodeWithTag("anc-content").performTouchInput { swipeUp() }
        compose.waitForIdle()
        assertEquals("re-enabled ancestor restores snap", 1,
            host.rings.count { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) })

        // 3. Programmatic `requested_scroll_seq` seek arriving during settle suppresses snap and preserves offset.
        host.rings.clear()
        compose.mainClock.autoAdvance = false
        try {
            compose.onNodeWithTag("anc-content").performTouchInput {
                down(center)
                moveBy(Offset(0f, -60f), delayMillis = 16L)
                up()
            }
            compose.mainClock.advanceTimeByFrame()
            s.scroll(2, 0f, 140f)
            s.set(sc, 2, NvTables.Scroll.REQUESTED_SCROLL_SEQ, 1)
            s.dirty = intArrayOf(2)
            compose.runOnUiThread { controller.render() }
            repeat(6) { compose.mainClock.advanceTimeByFrame() }
        } finally {
            compose.mainClock.autoAdvance = true
        }
        compose.waitForIdle()
        assertTrue("programmatic seek during settle emits zero snap events",
            host.rings.none { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) })
    }

    @Test
    fun aClippingContainerStillFollowsItsRuntimeScrollOffset() {
        // ScrollAxes.NONE container(3) at runtime offset (10, 30) over a 400x400 row(4).
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 200f, 200f).node(4, 3, 0f, 0f, 400f, 400f)
            .scroll(3, 10f, 30f)
        s.set(s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 3, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.NONE)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 4, NvTables.DebugId.TEST_ID, "content")
        val controller = NvSurfaceController(FakeRuntimeHost(s))
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()
        val bounds = compose.onNodeWithTag("content").getUnclippedBoundsInRoot()
        assertEquals(-10f, bounds.left.value, 0.5f)
        assertEquals(-30f, bounds.top.value, 0.5f)
    }

    @Test
    fun aFrameRecomposesOnlyTheNodesItChanged() {
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 200f, 30f).node(4, 2, 0f, 40f, 200f, 30f)
            .node(5, 2, 0f, 80f, 200f, 30f)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(text, 3, NvTables.Text.TEXT, "one").set(text, 4, NvTables.Text.TEXT, "two").set(text, 5, NvTables.Text.TEXT, "three")
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        val counts = HashMap<Int, Int>()
        compose.setContent {
            CompositionLocalProvider(LocalNodeCompositions provides { id: Int -> counts[id] = (counts[id] ?: 0) + 1 }) {
                NvSurface(controller, Modifier.size(300.dp, 400.dp))
            }
        }
        compose.waitForIdle()
        val before = HashMap(counts)
        assertEquals(setOf(0x1000002, 0x1000003, 0x1000004, 0x1000005), before.keys)

        // Next frame: only node 4's text changed.
        s.set(text, 4, NvTables.Text.TEXT, "TWO")
        s.dirty = intArrayOf(4)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithText("TWO").assertIsDisplayed()
        val delta = counts.mapValues { (id, n) -> n - (before[id] ?: 0) }.filterValues { it != 0 }
        assertEquals("only the changed node recomposed: $delta", mapOf(0x1000004 to 1), delta)

        // A frame that changes nothing recomposes nothing.
        val settled = HashMap(counts)
        s.dirty = intArrayOf()
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        assertEquals(settled, HashMap(counts))
    }

    @Test
    fun scrollContainerDoesNotRecomposeWhenChildChangesTextOnly() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 300f, 100f)
            .node(4, 3, 0f, 0f, 300f, 180f)
        val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(scroll, 3, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(text, 4, NvTables.Text.TEXT, "initial")
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        val counts = HashMap<Int, Int>()
        compose.setContent {
            CompositionLocalProvider(LocalNodeCompositions provides { id: Int -> counts[id] = (counts[id] ?: 0) + 1 }) {
                NvSurface(controller, Modifier.size(300.dp, 400.dp))
            }
        }
        compose.waitForIdle()
        val before = HashMap(counts)

        // Child 4 updates text without changing geometry: scroll container 3 must NOT recompose.
        s.set(text, 4, NvTables.Text.TEXT, "updated")
        s.dirty = intArrayOf(4)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithText("updated").assertIsDisplayed()
        val delta = counts.mapValues { (id, n) -> n - (before[id] ?: 0) }.filterValues { it != 0 }
        assertEquals("only the child recomposed, not its scroll parent: $delta", mapOf(0x1000004 to 1), delta)
    }

    @Test
    fun selectionContainerMountsStrictlyForUserSelectTextAndAll() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 30f)
            .node(4, 2, 0f, 40f, 200f, 30f)
            .node(5, 2, 0f, 80f, 200f, 30f)
            .node(6, 2, 0f, 120f, 200f, 30f)
            .node(7, 2, 0f, 160f, 200f, 30f)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(text, 3, NvTables.Text.TEXT, "AutoText")
            .set(text, 4, NvTables.Text.TEXT, "NoneText")
            .set(text, 5, NvTables.Text.TEXT, "SelectableText")
            .set(text, 6, NvTables.Text.TEXT, "AllSelectable")
            .set(text, 7, NvTables.Text.TEXT, "HiddenSelectable")
        val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        s.set(typo, 4, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.NONE)
            .set(typo, 5, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.TEXT)
            .set(typo, 6, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.ALL)
            .set(typo, 7, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.TEXT)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 7, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.HIDDEN)
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(dbg, 3, NvTables.DebugId.TEST_ID, "t-auto")
            .set(dbg, 4, NvTables.DebugId.TEST_ID, "t-none")
            .set(dbg, 5, NvTables.DebugId.TEST_ID, "t-text")
            .set(dbg, 6, NvTables.DebugId.TEST_ID, "t-all")
            .set(dbg, 7, NvTables.DebugId.TEST_ID, "t-hidden")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        // Capture resolved userSelect accurately for every variant.
        assertEquals(NvTables.Values.UserSelect.AUTO, controller.scene.at(s.id(3)).textStyle.userSelect)
        assertEquals(NvTables.Values.UserSelect.NONE, controller.scene.at(s.id(4)).textStyle.userSelect)
        assertEquals(NvTables.Values.UserSelect.TEXT, controller.scene.at(s.id(5)).textStyle.userSelect)
        assertEquals(NvTables.Values.UserSelect.ALL, controller.scene.at(s.id(6)).textStyle.userSelect)

        // SelectionContainer wraps ONLY visible TEXT and ALL nodes (exposing a distinct child BasicText
        // under the tagged SelectionContainer vs a single leaf BasicText for AUTO / NONE).
        val autoSem = compose.onNodeWithTag("t-auto", useUnmergedTree = true).fetchSemanticsNode()
        val noneSem = compose.onNodeWithTag("t-none", useUnmergedTree = true).fetchSemanticsNode()
        val textSem = compose.onNodeWithTag("t-text", useUnmergedTree = true).fetchSemanticsNode()
        val allSem = compose.onNodeWithTag("t-all", useUnmergedTree = true).fetchSemanticsNode()
        assertEquals("AUTO has no SelectionContainer wrapper", 0, autoSem.children.size)
        assertEquals("NONE has no SelectionContainer wrapper", 0, noneSem.children.size)
        assertTrue("TEXT mounts SelectionContainer around BasicText", textSem.children.isNotEmpty())
        assertTrue("ALL mounts SelectionContainer around BasicText", allSem.children.isNotEmpty())
        assertTrue(textSem.children.any { it.config.contains(SemanticsActions.GetTextLayoutResult) })
        assertTrue(allSem.children.any { it.config.contains(SemanticsActions.GetTextLayoutResult) })
        // Hidden selectable text clears semantics AND does NOT mount a SelectionContainer.
        assertEquals(
            "visibility:hidden selectable text must not mount selectable text semantics",
            0,
            compose.onAllNodesWithText("HiddenSelectable", useUnmergedTree = true).fetchSemanticsNodes().size,
        )
    }

    @Test
    fun windowInsetsObserverPushesServiceWindowPayloadsWithZeroSiblingRecompositions() {
        assertTrue(NvWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE))
        assertFalse(NvWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING))
        // Partial embedded Compose surface ending 100px above window bottom under 300px IME -> 200px local overlap.
        assertEquals(200f, NvWindowInsetsBridge.clampLocalBottomOcclusionPx(900, 1000, 300), 0.01f)
        assertEquals(0f, NvWindowInsetsBridge.clampLocalBottomOcclusionPx(600, 1000, 300), 0.01f)

        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 30f)
        s.set(s.table(NvTables.Text.KEY, NvTables.Text.WORDS), 3, NvTables.Text.TEXT, "Sibling")
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))

        val counts = HashMap<Int, Int>()
        var hostView: View? = null
        compose.setContent {
            hostView = LocalView.current
            CompositionLocalProvider(LocalNodeCompositions provides { id: Int -> counts[id] = (counts[id] ?: 0) + 1 }) {
                NvSurface(controller, Modifier.fillMaxSize())
            }
        }
        compose.waitForIdle()
        val beforeCounts = HashMap(counts)
        assertTrue(
            "initial SERVICE_WINDOW safe-area & keyboard pushes sent",
            host.hostPushEvents.any { it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS } &&
                host.hostPushEvents.any { it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_KEYBOARD_INSETS },
        )

        // Dispatch live IME + status-bar WindowInsets to the Compose host view: observer must push
        // updated 8B/16B payloads while causing ZERO sibling NvNodeContent recompositions!
        val density = hostView!!.resources.displayMetrics.density
        val imePx = (300f * density).toInt()
        val topPx = (48f * density).toInt()
        val updated = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, topPx, 0, 0))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.of(0, 0, 0, imePx))
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        compose.runOnIdle {
            hostView!!.dispatchApplyWindowInsets(updated)
        }
        compose.waitForIdle()

        val kbPushes = host.hostPushEvents.filter {
            it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_KEYBOARD_INSETS
        }
        val safePushes = host.hostPushEvents.filter {
            it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
        }
        val lastKb = ByteBuffer.wrap(kbPushes.last().third!!).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(300f, lastKb.getFloat(0), 1f)
        assertEquals(NvAbi.KEYBOARD_INSET_FLAG_VISIBLE, lastKb.getShort(6).toInt() and 0xFFFF)
        val lastSafe = ByteBuffer.wrap(safePushes.last().third!!).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(48f, lastSafe.getFloat(0), 1f)
        assertEquals("120Hz IME inset updates must cause 0 sibling recompositions", beforeCounts, HashMap(counts))
    }

    @Test
    fun ariaCurrentValueTextAndSelectedCombineAndClearAcrossFrames() {
        fun buildFrame(frameId: Long, current: Int?, valueText: String?, selected: Int?): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(3, 2, 10f, 10f, 120f, 40f)
            val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            s.set(dbg, 3, NvTables.DebugId.TEST_ID, "nav-item")
            val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
            s.set(a11y, 3, NvTables.Accessibility.LABEL, "Settings")
            if (current != null) s.set(a11y, 3, NvTables.Accessibility.CURRENT, current)
            if (valueText != null) s.set(a11y, 3, NvTables.Accessibility.VALUE_TEXT, valueText)
            if (selected != null) s.set(a11y, 3, NvTables.Accessibility.SELECTED, selected)
            return s
        }

        val host = FakeRuntimeHost(buildFrame(1L, NvTables.Values.AriaCurrent.PAGE, "Step 2 of 4", null))
        val ctrl = NvSurfaceController(host)
        ctrl.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(ctrl, Modifier.size(300.dp, 200.dp)) }

        compose.onNodeWithTag("nav-item")
            .assertIsSelected()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Step 2 of 4, current page"))

        // Frame 2: clear current & valueText, verify selected & stateDescription clear cleanly.
        host.scene = buildFrame(2L, null, null, null).also { it.dirty = intArrayOf(3) }
        compose.runOnIdle { ctrl.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("nav-item")
            .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.Selected))
            .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.StateDescription))

        // Frame 3: explicit selected=TRUE without current still exposes selected=true.
        host.scene = buildFrame(3L, null, null, NvTables.Values.AriaTriState.TRUE).also { it.dirty = intArrayOf(3) }
        compose.runOnIdle { ctrl.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("nav-item")
            .assertIsSelected()
            .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.StateDescription))
    }

    @Test
    fun rawPointerInitialPassSynthesizesTouchButtonsScopesReleaseAndCancelsOnDispose() {
        val host = FakeRuntimeHost(scene()).apply {
            rawPointerEnabled = true
            rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        }
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var mounted by mutableStateOf(true)
        compose.setContent {
            if (mounted) NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }

        // 1. Touch down/move/up over non-pressable region (node 3 text) synthesizes buttons=1 on DOWN/MOVE
        // and clears rawPointerHandledRelease at PointerEventPass.Final.
        host.rings.clear()
        compose.onNodeWithText("Hello NV").performTouchInput {
            down(Offset(20f, 10f))
            moveBy(Offset(5f, 5f))
            up()
        }
        compose.waitForIdle()
        val downRing = host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_POINTER_DOWN) }
        val moveRing = host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_POINTER_MOVE) }
        val upRing = host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_POINTER_UP) }
        assertTrue("expected raw POINTER_DOWN", downRing != null)
        assertTrue("expected raw POINTER_MOVE", moveRing != null)
        assertTrue("expected raw POINTER_UP", upRing != null)
        assertEquals("touch DOWN must synthesize buttons=1", 1, downRing!!.payloadU32(0, 3) and 0xFFFF)
        assertEquals("touch MOVE must synthesize buttons=1", 1, moveRing!!.payloadU32(0, 3) and 0xFFFF)

        // 2. Subsequent TalkBack / accessibility semantics click on submit-btn must NOT be dropped by sticky release flag.
        host.rings.clear()
        compose.onNodeWithTag("submit-btn").performSemanticsAction(SemanticsActions.OnClick)
        assertTrue(
            "expected PRESS after raw release over non-pressable node: ${host.rings.map { it.event(0) }}",
            host.rings.any { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) },
        )

        // 3. Touch performClick() on submit-btn forwards raw DOWN/UP and suppresses duplicate Modifier.clickable PRESS.
        host.rings.clear()
        compose.onNodeWithTag("submit-btn").performClick()
        assertTrue(host.rings.any { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_POINTER_UP) })
        assertFalse(
            "touch click handled by raw pointer path must not double-emit Modifier.clickable PRESS",
            host.rings.any { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) },
        )

        // 4. Disposing NvSurface cancels the pointerInput coroutine and emits POINTER_CANCEL(POINTER_ID_ALL).
        host.rings.clear()
        compose.runOnIdle { mounted = false }
        compose.waitForIdle()
        val cancelRing = host.rings.lastOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_POINTER_CANCEL) }
        assertTrue("expected POINTER_CANCEL on dispose", cancelRing != null)
        assertEquals(NvAbi.POINTER_ID_ALL, cancelRing!!.payloadU32(0, 2))
    }

    @Test
    fun liveReducedMotionContentObserverUpdatesAndDisposesCleanly() {
        val ctx = org.robolectric.RuntimeEnvironment.getApplication()
        val cr = ctx.contentResolver
        val uri = android.provider.Settings.Global.getUriFor(android.provider.Settings.Global.ANIMATOR_DURATION_SCALE)
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        val host = FakeRuntimeHost(scene())
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var mounted by mutableStateOf(true)
        compose.setContent {
            if (mounted) NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        compose.waitForIdle()
        assertEquals(false, host.reducedMotionHistory.last())

        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        cr.notifyChange(uri, null)
        compose.waitForIdle()
        assertEquals(true, host.reducedMotionHistory.last())

        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        cr.notifyChange(uri, null)
        compose.waitForIdle()
        assertEquals(false, host.reducedMotionHistory.last())

        val countBeforeDispose = host.reducedMotionHistory.size
        compose.runOnIdle { mounted = false }
        compose.waitForIdle()
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        cr.notifyChange(uri, null)
        compose.waitForIdle()
        assertEquals("DisposableEffect must unregister observer on dispose", countBeforeDispose, host.reducedMotionHistory.size)
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
    }

    @Test
    fun tvBackGamepadBAndBackHandlerFactWorkWithoutAnOpenOverlay() {
        val backScene = scene().facts(closeTarget = 0, topmostModal = 0, backHandler = true)
        val host = FakeRuntimeHost(backScene).apply {
            keyDispositionHandler = { reader ->
                if (reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN)
                    && (reader.key(0) == io.github.nativeview.host.generated.NvSceneFacts.CLOSE_KEY_GO_BACK
                        || reader.key(0) == io.github.nativeview.host.generated.NvSceneFacts.CLOSE_KEY_ESCAPE)
                ) {
                    NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT
                } else {
                    NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
                }
            }
        }
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: View? = null
        var inputModeManager: InputModeManager? = null
        compose.setContent {
            hostView = LocalView.current
            inputModeManager = LocalInputModeManager.current
            NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        compose.waitForIdle()
        // Switch out of touch mode (matching Android TV / hardware keyboard) so clickable nodes take focus
        // and Compose routes hardware key events through NvSurface's `.onPreviewKeyEvent`.
        compose.runOnUiThread { requireNotNull(inputModeManager).requestInputMode(InputMode.Keyboard) }
        compose.onNodeWithTag("submit-btn").performSemanticsAction(SemanticsActions.RequestFocus)
        compose.waitForIdle()
        compose.onNodeWithTag("submit-btn").assertIsFocused()

        assertEquals(0, controller.scene.closeTarget)
        assertTrue("back_handler fact must propagate into Compose NvSceneState", controller.scene.hasBackHandler)

        // 1. Hardware Back & Gamepad B dispatched through the live View -> Compose `.onPreviewKeyEvent`.
        val view = requireNotNull(hostView)
        host.rings.clear()
        assertTrue(
            "Compose .onPreviewKeyEvent must consume runtime-handled KEYCODE_BACK DOWN",
            view.dispatchKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, android.view.KeyEvent.KEYCODE_BACK)),
        )
        assertTrue(
            "Compose .onPreviewKeyEvent must consume paired KEYCODE_BACK UP",
            view.dispatchKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_UP, android.view.KeyEvent.KEYCODE_BACK)),
        )
        assertTrue(
            "Compose .onPreviewKeyEvent must consume runtime-handled KEYCODE_BUTTON_B DOWN",
            view.dispatchKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, android.view.KeyEvent.KEYCODE_BUTTON_B)),
        )
        assertTrue(
            "Compose .onPreviewKeyEvent must consume paired KEYCODE_BUTTON_B UP",
            view.dispatchKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_UP, android.view.KeyEvent.KEYCODE_BUTTON_B)),
        )
        assertEquals(4, host.rings.size)
        assertEquals(io.github.nativeview.host.generated.NvSceneFacts.CLOSE_KEY_GO_BACK, host.rings[0].key(0))
        assertEquals("BrowserBack", host.rings[0].code(0))
        assertEquals(io.github.nativeview.host.generated.NvSceneFacts.CLOSE_KEY_GO_BACK, host.rings[2].key(0))
        assertEquals("BrowserBack", host.rings[2].code(0))

        // 2. Compose BackHandler fires when back_handler fact is set even with closeTarget == 0.
        val activity = view.context as androidx.activity.ComponentActivity
        host.rings.clear()
        compose.runOnUiThread { activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertFalse("Activity must stay alive when BackHandler forwards GoBack and runtime consumes it", activity.isFinishing)
        assertEquals(2, host.rings.size)
        assertEquals(io.github.nativeview.host.generated.NvSceneFacts.CLOSE_KEY_GO_BACK, host.rings[0].key(0))

        // 3. Unhandled hardware KEYCODE_BACK DOWN suppresses duplicate dispatch in forwardBackGesture().
        host.keyDispositionHandler = { NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH }
        host.rings.clear()
        assertFalse(controller.forwardCloseKey(android.view.KeyEvent.KEYCODE_BACK, down = true))
        assertFalse("BackHandler must not duplicate an unhandled KEYCODE_BACK DOWN", controller.forwardBackGesture())
        assertEquals(1, host.rings.size)
        assertFalse(controller.forwardCloseKey(android.view.KeyEvent.KEYCODE_BACK, down = false))
        assertEquals(2, host.rings.size)

        // 4. When runtime passes Back through on BackHandler without an overlay, Activity finishes cleanly.
        host.rings.clear()
        compose.runOnUiThread { activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertTrue("Activity must finish when BackHandler forwards GoBack and runtime passes through", activity.isFinishing)
    }

    @Test
    fun windowInsetsObserverEmitsAndMasksApi31DisplayCornersWithZeroSiblingRecompositions() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 30f)
        s.set(s.table(NvTables.Text.KEY, NvTables.Text.WORDS), 3, NvTables.Text.TEXT, "CornerSibling")
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))

        val counts = HashMap<Int, Int>()
        var hostView: View? = null
        var mode by mutableStateOf("full")
        compose.setContent {
            hostView = LocalView.current
            CompositionLocalProvider(LocalNodeCompositions provides { id: Int -> counts[id] = (counts[id] ?: 0) + 1 }) {
                Box(Modifier.fillMaxSize()) {
                    val mod = when (mode) {
                        "full" -> Modifier.fillMaxSize()
                        "top" -> Modifier.fillMaxWidth().height(200.dp)
                        else -> Modifier.padding(24.dp).size(150.dp, 200.dp)
                    }
                    NvSurface(controller, mod)
                }
            }
        }
        compose.waitForIdle()
        val view = requireNotNull(hostView)
        val density = view.resources.displayMetrics.density
        val rootW = view.rootView.width
        val rootH = view.rootView.height
        val tlPx = (44f * density).toInt()
        val trPx = (42f * density).toInt()
        val brPx = (32f * density).toInt()
        val blPx = (30f * density).toInt()
        val topBarPx = (32f * density).toInt()
        val insetsWithCorners = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, topBarPx, 0, 0))
            .setRoundedCorner(RoundedCorner.POSITION_TOP_LEFT, RoundedCorner(RoundedCorner.POSITION_TOP_LEFT, tlPx, tlPx, tlPx))
            .setRoundedCorner(RoundedCorner.POSITION_TOP_RIGHT, RoundedCorner(RoundedCorner.POSITION_TOP_RIGHT, trPx, rootW - trPx, trPx))
            .setRoundedCorner(RoundedCorner.POSITION_BOTTOM_RIGHT, RoundedCorner(RoundedCorner.POSITION_BOTTOM_RIGHT, brPx, rootW - brPx, rootH - brPx))
            .setRoundedCorner(RoundedCorner.POSITION_BOTTOM_LEFT, RoundedCorner(RoundedCorner.POSITION_BOTTOM_LEFT, blPx, blPx, rootH - blPx))
            .build()

        fun lastCorners(): FloatArray {
            val push = host.hostPushEvents.last {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_DISPLAY_CORNERS
            }
            val bb = ByteBuffer.wrap(push.third!!).order(ByteOrder.LITTLE_ENDIAN)
            assertEquals(NvAbi.WINDOW_DISPLAY_CORNERS_BYTES, push.third!!.size)
            assertEquals("Android corners are circular", 0, bb.getInt(NvAbi.DISPLAY_CORNER_RADII_OFFSET_CONTINUOUS))
            return floatArrayOf(
                bb.getFloat(NvAbi.DISPLAY_CORNER_RADII_OFFSET_TOP_LEFT),
                bb.getFloat(NvAbi.DISPLAY_CORNER_RADII_OFFSET_TOP_RIGHT),
                bb.getFloat(NvAbi.DISPLAY_CORNER_RADII_OFFSET_BOTTOM_RIGHT),
                bb.getFloat(NvAbi.DISPLAY_CORNER_RADII_OFFSET_BOTTOM_LEFT),
            )
        }

        val beforeCounts = HashMap(counts)
        compose.runOnIdle {
            org.robolectric.util.ReflectionHelpers.setField(view.rootView.parent, "mLastWindowInsets", insetsWithCorners)
            view.dispatchApplyWindowInsets(insetsWithCorners)
        }
        compose.waitForIdle()

        val full = lastCorners()
        assertEquals(tlPx / density, full[0], 0.05f)
        assertEquals(trPx / density, full[1], 0.05f)
        assertEquals(brPx / density, full[2], 0.05f)
        assertEquals(blPx / density, full[3], 0.05f)
        assertEquals("display-corner updates cause 0 sibling recompositions", beforeCounts, HashMap(counts))

        // Top-anchored partial surface keeps only top corners and masks bottom corners to 0.
        compose.runOnIdle { mode = "top" }
        compose.waitForIdle()
        val top = lastCorners()
        assertEquals(tlPx / density, top[0], 0.05f)
        assertEquals(trPx / density, top[1], 0.05f)
        assertEquals(0f, top[2], 0.01f)
        assertEquals(0f, top[3], 0.01f)

        // Inset card masks all four display corners to 0.
        compose.runOnIdle { mode = "inset" }
        compose.waitForIdle()
        val inset = lastCorners()
        assertEquals(0f, inset[0], 0.01f)
        assertEquals(0f, inset[1], 0.01f)
        assertEquals(0f, inset[2], 0.01f)
        assertEquals(0f, inset[3], 0.01f)
    }
}
