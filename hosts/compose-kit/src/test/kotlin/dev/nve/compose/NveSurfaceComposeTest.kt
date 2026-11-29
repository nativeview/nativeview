package dev.nve.compose

import android.graphics.Insets as AndroidInsets
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentDataType
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import dev.nve.host.generated.NveAbi
import dev.nve.host.generated.NveRuntimeAbi
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** `NveSurface` composition under Robolectric: rendered nodes, semantics, input → runtime events. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)  // real text measurement (legacy mode fakes glyph widths)
class NveSurfaceComposeTest {
    @get:Rule
    val compose = createComposeRule()

    private fun scene(): TestScene {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 10f, 10f, 200f, 30f)
            .node(4, 2, 10f, 50f, 200f, 40f)
            .node(5, 2, 10f, 100f, 120f, 44f)
            .node(6, 2, 10f, 150f, 120f, 30f)
        val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        s.set(text, 3, NveTables.Text.TEXT, "Hello NVE").set(text, 5, NveTables.Text.TEXT, "Submit").set(text, 6, NveTables.Text.TEXT, "secret")
        val input = s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
        s.set(input, 4, NveTables.TextInput.VALUE, "draft")
        val interaction = s.table(NveTables.Interaction.KEY, NveTables.Interaction.WORDS)
        s.setEvents(interaction, 5, NveTables.Interaction.EVENTS_WORD, NveTables.Values.InteractionEventSet.PRESS)
        val a11y = s.table(NveTables.Accessibility.KEY, NveTables.Accessibility.WORDS)
        s.set(a11y, 5, NveTables.Accessibility.ROLE, NveTables.Values.AriaRole.BUTTON).set(a11y, 5, NveTables.Accessibility.LABEL, "Submit form")
            .set(a11y, 6, NveTables.Accessibility.HIDDEN, 1)
        val debug = s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS)
        s.set(debug, 5, NveTables.DebugId.TEST_ID, "submit-btn")
        return s
    }

    @Test
    fun rendersTheSceneAndSendsInputBack() {
        val host = FakeRuntimeHost(scene())
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }

        compose.onNodeWithText("Hello NVE").assertIsDisplayed()
        compose.onNodeWithContentDescription("Submit form").assertExists()
        assertEquals("hidden nodes leave the semantics tree", 0, compose.onAllNodesWithText("secret").fetchSemanticsNodes().size)
        assertEquals(listOf(300f, 400f), host.viewports.last().take(2))

        assertTrue(
            "mounting a text field sends no focus / blur: ${host.rings.map { it.table(0) to it.event(0) }}",
            host.rings.none {
                it.isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_BLUR) ||
                    it.isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_FOCUS)
            },
        )
        compose.onNodeWithTag("submit-btn").performClick()
        val press = host.rings.last()
        assertTrue(press.isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_PRESS))
        assertEquals(0x1000005, press.node(0))

        compose.onNodeWithText("draft").performTextInput("!")
        assertTrue(
            "focusing by input is a real focus event",
            host.rings.any { it.isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_FOCUS) },
        )
        val text = host.rings.last { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals(0x1000004, text.node(0))

        val measurer = host.measurer
        assertTrue("Compose text measurer installed", measurer is NveComposeTextMeasurer)
        val out = FloatArray(2)
        measurer!!.measure("Hello NVE", 16f, 400, Float.POSITIVE_INFINITY, out)
        assertTrue("measured ${out.toList()}", out[0] > 0f && out[1] > 0f)
        val huge = FloatArray(2)
        measurer.measure("Hello NVE", 16f, 400, 1e9f, huge)
        assertEquals("widths past Constraints are unconstrained", out.toList(), huge.toList())
        val nan = FloatArray(2)
        measurer.measure("Hello NVE", Float.NaN, 400, Float.NaN, nan)
        assertEquals("NaN size / width fall back to defaults", out.toList(), nan.toList())
        val empty = FloatArray(2)
        measurer.measure("", 16f, 400, Float.POSITIVE_INFINITY, empty)
        assertTrue("empty text keeps a line height: ${empty.toList()}", empty[0] == 0f && empty[1] > 0f)
        val spaces = FloatArray(2)
        measurer.measure("   ", 16f, 400, 0f, spaces)
        assertTrue("whitespace-only min-content: ${spaces.toList()}", spaces[1] > 0f)
        val narrow = FloatArray(2)
        measurer.measure("Hello NVE", 16f, 400, 0f, narrow)
        assertTrue("min-content wraps: ${narrow.toList()} vs ${out.toList()}", narrow[0] < out[0] && narrow[1] > out[1])

        // Multi-run paragraph measurement and hit-testing: per-run sizing, HIDDEN skip, trailing whitespace miss.
        val multiOut = FloatArray(2)
        val multiText = "Hello hidden World"
        val rStarts = intArrayOf(0, 6, 13)
        val rEnds = intArrayOf(6, 13, 18)
        val rNodes = intArrayOf(10, 11, 12)
        val rFlags = intArrayOf(0, dev.nve.host.generated.NveRuntimeAbi.TEXT_RUN_FLAG_HIDDEN, 0)
        val rSizes = floatArrayOf(16f, 16f, 24f)
        val rWeights = intArrayOf(400, 400, 700)
        val rStyles = intArrayOf(0, 0, 0)
        val rFamilies = arrayOf("", "monospace", "serif")
        val rLs = floatArrayOf(0f, 0f, 0f)
        val rLh = floatArrayOf(0f, 0f, 0f)
        val rLhU = intArrayOf(0, 0, 0)
        measurer.measureParagraph(
            multiText, rStarts, rEnds, rSizes, rWeights, rStyles, rFamilies, rLs, rLh, rLhU,
            NveTables.Values.TextAlign.START, NveRuntimeAbi.BASE_DIR_LTR, 0, 0, 0, 0, 400f, multiOut,
        )
        assertTrue("multi-run measured ${multiOut.toList()}", multiOut[0] > 0f && multiOut[1] > 0f)
        val midY = multiOut[1] * 0.5f
        assertEquals(10, measurer.hitTestParagraph(multiText, rStarts, rEnds, rNodes, rFlags, rSizes, rWeights, rStyles, rFamilies, rLs, rLh, rLhU, NveTables.Values.TextAlign.START, NveRuntimeAbi.BASE_DIR_LTR, 0, 0, 0, 0, 400f, 4f, midY))
        assertEquals(0, measurer.hitTestParagraph(multiText, rStarts, rEnds, rNodes, rFlags, rSizes, rWeights, rStyles, rFamilies, rLs, rLh, rLhU, NveTables.Values.TextAlign.START, NveRuntimeAbi.BASE_DIR_LTR, 0, 0, 0, 0, 400f, multiOut[0] * 0.45f, midY))
        assertEquals(12, measurer.hitTestParagraph(multiText, rStarts, rEnds, rNodes, rFlags, rSizes, rWeights, rStyles, rFamilies, rLs, rLh, rLhU, NveTables.Values.TextAlign.START, NveRuntimeAbi.BASE_DIR_LTR, 0, 0, 0, 0, 400f, multiOut[0] - 4f, midY))
        assertEquals(0, measurer.hitTestParagraph(multiText, rStarts, rEnds, rNodes, rFlags, rSizes, rWeights, rStyles, rFamilies, rLs, rLh, rLhU, NveTables.Values.TextAlign.START, NveRuntimeAbi.BASE_DIR_LTR, 0, 0, 0, 0, 400f, multiOut[0] + 40f, midY))
        // Right-aligned single run inside 400dp box: left edge misses, right edge hits!
        val rightStarts = intArrayOf(0)
        val rightEnds = intArrayOf(5)
        val rightNodes = intArrayOf(42)
        val rightFlags = intArrayOf(0)
        val rightSizes = floatArrayOf(16f)
        val rightWeights = intArrayOf(400)
        val rightStyles = intArrayOf(0)
        val rightFamilies = arrayOf("monospace")
        val rightLs = floatArrayOf(0f)
        val rightLh = floatArrayOf(0f)
        val rightLhU = intArrayOf(0)
        assertEquals(0, measurer.hitTestParagraph("Hello", rightStarts, rightEnds, rightNodes, rightFlags, rightSizes, rightWeights, rightStyles, rightFamilies, rightLs, rightLh, rightLhU, NveTables.Values.TextAlign.RIGHT, NveRuntimeAbi.BASE_DIR_LTR, 0, 0, 0, 0, 400f, 4f, midY))
        assertEquals(42, measurer.hitTestParagraph("Hello", rightStarts, rightEnds, rightNodes, rightFlags, rightSizes, rightWeights, rightStyles, rightFamilies, rightLs, rightLh, rightLhU, NveTables.Values.TextAlign.RIGHT, NveRuntimeAbi.BASE_DIR_LTR, 0, 0, 0, 0, 400f, 396f, midY))

        // Capture skips inline descendants and populates multi-run paragraph runs (incl. fontFamily) on the paragraph root.
        val ps = TestScene()
            .node(2, 1, 0f, 0f, 240f, 30f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .node(4, 2, 0f, 0f, 0f, 0f).inline(4)
            .paragraph(
                2,
                dev.nve.host.PackedSceneBuilder.RunSpec("Hi ", 3, 0xFF000000.toInt(), 0, 16f, 0f, 0f, "", 400, 0, 0, 0, 0, 0),
                dev.nve.host.PackedSceneBuilder.RunSpec("Bold", 4, 0xFF0000FF.toInt(), 0, 20f, 0f, 0f, "monospace", 700, 0, 0, 0, 0, 0),
            )
        val captured = capture(ps, NveResourceLookup { null })
        val pNode = captured.at(ps.id(2))
        assertEquals(NveNodeKind.TEXT, pNode.kind)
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
                dev.nve.host.PackedSceneBuilder.RunSpec(
                    "HoveredLink", 3, 0xFF0000FF.toInt(), 0, 18f, 2f, 0f, "", 700, 0,
                    0, NveTables.Values.TextDecoration.UNDERLINE, 0, 0,
                ),
            )
        val oneCaptured = capture(oneRunScene, NveResourceLookup { null })
        val oneNode = oneCaptured.at(oneRunScene.id(2))
        assertEquals(1, oneNode.runs.size)
        assertEquals(0xFF0000FF.toInt(), oneNode.runs[0].color)
        assertEquals(700, oneNode.runs[0].fontWeight)
        assertEquals(NveTables.Values.TextDecoration.UNDERLINE, oneNode.runs[0].decoration)
        assertEquals(2f, oneNode.runs[0].letterSpacing, 0.01f)

        // P2-B: Multi-token CSS font-family stack walks past uninstalled families to generic fallback.
        assertEquals(androidx.compose.ui.text.font.FontFamily.Monospace, composeFontFamily("\"JetBrains Mono\", monospace"))
        assertEquals(androidx.compose.ui.text.font.FontFamily.Serif, composeFontFamily("'NonExistentFont', serif"))
    }

    /** Column(2) → [scroll(3) → [rows 4, 5], image(6), canvas(7), disabled input(8), hidden button(9)]. */
    private fun richScene(epoch: Int = 0, value: String = "fixed"): TestScene {
        val s = TestScene(epoch = epoch)
            .node(2, 1, 0f, 0f, 300f, 600f)
            .node(3, 2, 0f, 0f, 300f, 100f)
            .node(4, 3, 0f, 0f, 300f, 80f)
            .node(5, 3, 0f, 80f, 300f, 80f)
            .node(6, 2, 0f, 110f, 32f, 32f)
            .node(7, 2, 0f, 150f, 100f, 40f)
            .node(8, 2, 0f, 200f, 200f, 40f)
            .node(9, 2, 0f, 250f, 120f, 44f)
        val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        s.set(text, 4, NveTables.Text.TEXT, "Row A").set(text, 5, NveTables.Text.TEXT, "Row B").set(text, 9, NveTables.Text.TEXT, "Ghost")
        val scroll = s.table(NveTables.Scroll.KEY, NveTables.Scroll.WORDS)
        s.set(scroll, 3, NveTables.Scroll.AXES, NveTables.Values.ScrollAxes.VERTICAL)
        val image = s.table(NveTables.Image.KEY, NveTables.Image.WORDS)
        s.set(image, 6, NveTables.Image.SRC, 1)
        val canvas = s.table(dev.nve.host.generated.NveModuleTables.Canvas.KEY, dev.nve.host.generated.NveModuleTables.Canvas.WORDS)
        s.set(canvas, 7, dev.nve.host.generated.NveModuleTables.Canvas.DRAW_LIST, 2)
        val input = s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
        s.set(input, 8, NveTables.TextInput.VALUE, value)
        val interaction = s.table(NveTables.Interaction.KEY, NveTables.Interaction.WORDS)
        s.set(interaction, 8, NveTables.Interaction.DISABLED, 1)
            .setEvents(interaction, 9, NveTables.Interaction.EVENTS_WORD, NveTables.Values.InteractionEventSet.PRESS)
        val visual = s.table(NveTables.Visual.KEY, NveTables.Visual.WORDS)
        s.set(visual, 9, NveTables.Visual.VISIBILITY, NveTables.Values.Visibility.HIDDEN).set(visual, 9, NveTables.Visual.OPACITY, 1f)
        val debug = s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS)
        s.set(debug, 8, NveTables.DebugId.TEST_ID, "field").set(debug, 9, NveTables.DebugId.TEST_ID, "ghost")
        return s
    }

    @Test
    fun scrollImagesCanvasesDisabledAndHiddenNodes() {
        val host = FakeRuntimeHost(richScene())
        // 1x1 PNG as a base64 data URL, decoded by `ImageSource.bytes` at capture.
        val png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
        host.resources[1] = NveResource(dev.nve.host.ImageSource.KIND, imageSourceBytes(0, png.toByteArray()))
        host.resources[2] = NveResource(dev.nve.host.DrawList.KIND, java.nio.ByteBuffer.allocate(4))
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 600.dp)) }

        compose.onNodeWithText("Row A").assertIsDisplayed()
        compose.onNodeWithText("Row B").assertExists()
        val image = controller.scene.at(0x1000006).image
        assertTrue("data URL decoded to inline bytes: $image", image is NveImage.Encoded)
        compose.onNodeWithTag("field").assertIsNotEnabled()
        assertEquals("hidden nodes leave the semantics tree", 0, compose.onAllNodesWithText("Ghost").fetchSemanticsNodes().size)
        assertEquals("and the tagged tree", 0, compose.onAllNodesWithTag("ghost").fetchSemanticsNodes().size)
    }

    @Test
    fun rejectedKeystrokesSnapBackAndANewEpochResetsFieldState() {
        val scene = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 10f, 10f, 200f, 40f)
        val input = scene.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
        scene.set(input, 3, NveTables.TextInput.VALUE, "fixed")
        val debug = scene.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS)
        scene.set(debug, 3, NveTables.DebugId.TEST_ID, "field")
        val host = FakeRuntimeHost(scene)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }

        // The fake app rejects every keystroke (its value stays "fixed"): the field snaps back.
        compose.onNodeWithTag("field").performTextInput("!")
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("fixed")
        assertTrue(host.rings.any { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) })

        // A new epoch with the same node ids: fresh state, the new value shows.
        val next = TestScene(epoch = 1).node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 10f, 10f, 200f, 40f)
        next.set(next.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 3, NveTables.TextInput.VALUE, "other")
        next.set(next.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS), 3, NveTables.DebugId.TEST_ID, "field")
        host.scene = next
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("other")
    }

    /** One text field (3) under the column (2); the app keeps `value`. */
    private fun fieldScene(value: String, frameDirty: IntArray? = null): TestScene {
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 10f, 10f, 200f, 40f)
        s.set(s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 3, NveTables.TextInput.VALUE, value)
        s.set(s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS), 3, NveTables.DebugId.TEST_ID, "field")
        s.dirty = frameDirty
        return s
    }

    @Test
    fun pairedFieldsKeepTypingAndIgnoreLateEchoesButAdoptAppRewrites() {
        val host = FakeRuntimeHost(fieldScene("a"))
        val controller = NveSurfaceController(host)
        controller.start(NveSource.Paired("ws://pair.example.test:9000/nve-wire"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }

        // The remote echo is asynchronous: the fake re-delivers the old value, the field keeps "ab".
        compose.onNodeWithTag("field").performTextReplacement("ab")
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("ab")
        compose.onNodeWithTag("field").performTextReplacement("abc")
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("abc")
        // A late echo of "ab" (sent earlier) must not clobber the newer "abc".
        host.scene = fieldScene("ab", intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("abc")
        // A value the field never sent (the app rewrote it) replaces the text.
        host.scene = fieldScene("ABC", intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("ABC")
    }

    @Test
    fun visibleChildrenOfAHiddenContainerTakeNoInput() {
        // Hidden column(2) → visible pressable button(3) and a visible field(4).
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 120f, 44f).node(4, 2, 0f, 60f, 200f, 40f)
        val visual = s.table(NveTables.Visual.KEY, NveTables.Visual.WORDS)
        s.set(visual, 2, NveTables.Visual.VISIBILITY, NveTables.Values.Visibility.HIDDEN).set(visual, 2, NveTables.Visual.OPACITY, 1f)
        s.set(s.table(NveTables.Text.KEY, NveTables.Text.WORDS), 3, NveTables.Text.TEXT, "Go")
        s.setEvents(
            s.table(NveTables.Interaction.KEY, NveTables.Interaction.WORDS),
            3,
            NveTables.Interaction.EVENTS_WORD,
            NveTables.Values.InteractionEventSet.PRESS,
        )
        s.set(s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.VALUE, "x")
        val debug = s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS)
        s.set(debug, 3, NveTables.DebugId.TEST_ID, "go").set(debug, 4, NveTables.DebugId.TEST_ID, "field")
        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()
        assertEquals("no semantics under a hidden ancestor", 0, compose.onAllNodesWithTag("go", useUnmergedTree = true).fetchSemanticsNodes().size)
        assertEquals(0, compose.onAllNodesWithTag("field", useUnmergedTree = true).fetchSemanticsNodes().size)
        assertTrue("no press / focus / text event", host.rings.none {
            it.isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_PRESS) ||
                it.isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_FOCUS) ||
                it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE)
        })
    }

    @Test
    fun aBothAxesScrollReportsBothAxesTogether() {
        // Scroll container(3) scrolling BOTH at runtime offset (30, 45) over a 400x400 row(4).
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 200f, 200f).node(4, 3, 0f, 0f, 400f, 400f)
            .scroll(3, 30f, 45f)
        s.set(s.table(NveTables.Scroll.KEY, NveTables.Scroll.WORDS), 3, NveTables.Scroll.AXES, NveTables.Values.ScrollAxes.BOTH)
        s.set(s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS), 4, NveTables.DebugId.TEST_ID, "content")
        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()
        assertTrue("restoring the runtime offset sends nothing", host.scrolls.isEmpty())

        compose.onNodeWithTag("content").performTouchInput { swipeUp() }
        compose.waitForIdle()
        assertTrue("the vertical gesture reached the runtime", host.scrolls.isNotEmpty())
        assertTrue("no horizontal delta: ${host.scrolls}", host.scrolls.all { it.second == 0f })
        val scroll = host.rings.last { it.isEvent(NveAbi.TABLE_SCROLL, NveAbi.SCROLL_EVENT_SCROLL) }
        assertEquals("the untouched axis keeps its position (not 0)", 30f, scroll.payloadF32(0, 0), 0.5f)
        assertTrue("vertical position advanced: ${scroll.payloadF32(0, 1)}", scroll.payloadF32(0, 1) > 45f)
        val dySum = host.scrolls.sumOf { it.third.toDouble() }.toFloat()
        assertEquals("deltas add up to the absolute position", scroll.payloadF32(0, 1) - 45f, dySum, 0.5f)
    }

    @Test
    fun aClippingContainerStillFollowsItsRuntimeScrollOffset() {
        // ScrollAxes.NONE container(3) at runtime offset (10, 30) over a 400x400 row(4).
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 200f, 200f).node(4, 3, 0f, 0f, 400f, 400f)
            .scroll(3, 10f, 30f)
        s.set(s.table(NveTables.Scroll.KEY, NveTables.Scroll.WORDS), 3, NveTables.Scroll.AXES, NveTables.Values.ScrollAxes.NONE)
        s.set(s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS), 4, NveTables.DebugId.TEST_ID, "content")
        val controller = NveSurfaceController(FakeRuntimeHost(s))
        controller.start(NveSource.App("/libnve_app.so"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()
        val bounds = compose.onNodeWithTag("content").getUnclippedBoundsInRoot()
        assertEquals(-10f, bounds.left.value, 0.5f)
        assertEquals(-30f, bounds.top.value, 0.5f)
    }

    @Test
    fun aFrameRecomposesOnlyTheNodesItChanged() {
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 200f, 30f).node(4, 2, 0f, 40f, 200f, 30f)
            .node(5, 2, 0f, 80f, 200f, 30f)
        val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        s.set(text, 3, NveTables.Text.TEXT, "one").set(text, 4, NveTables.Text.TEXT, "two").set(text, 5, NveTables.Text.TEXT, "three")
        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))
        val counts = HashMap<Int, Int>()
        compose.setContent {
            CompositionLocalProvider(LocalNodeCompositions provides { id: Int -> counts[id] = (counts[id] ?: 0) + 1 }) {
                NveSurface(controller, Modifier.size(300.dp, 400.dp))
            }
        }
        compose.waitForIdle()
        val before = HashMap(counts)
        assertEquals(setOf(0x1000002, 0x1000003, 0x1000004, 0x1000005), before.keys)

        // Next frame: only node 4's text changed.
        s.set(text, 4, NveTables.Text.TEXT, "TWO")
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
        val scroll = s.table(NveTables.Scroll.KEY, NveTables.Scroll.WORDS)
        s.set(scroll, 3, NveTables.Scroll.AXES, NveTables.Values.ScrollAxes.VERTICAL)
        val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        s.set(text, 4, NveTables.Text.TEXT, "initial")
        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))
        val counts = HashMap<Int, Int>()
        compose.setContent {
            CompositionLocalProvider(LocalNodeCompositions provides { id: Int -> counts[id] = (counts[id] ?: 0) + 1 }) {
                NveSurface(controller, Modifier.size(300.dp, 400.dp))
            }
        }
        compose.waitForIdle()
        val before = HashMap(counts)

        // Child 4 updates text without changing geometry: scroll container 3 must NOT recompose.
        s.set(text, 4, NveTables.Text.TEXT, "updated")
        s.dirty = intArrayOf(4)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithText("updated").assertIsDisplayed()
        val delta = counts.mapValues { (id, n) -> n - (before[id] ?: 0) }.filterValues { it != 0 }
        assertEquals("only the child recomposed, not its scroll parent: $delta", mapOf(0x1000004 to 1), delta)
    }

    @Test
    fun pairedFieldCapsInFlightEchoQueueAt32Entries() {
        val host = FakeRuntimeHost(fieldScene("v0"))
        val controller = NveSurfaceController(host)
        controller.start(NveSource.Paired("ws://pair.example.test:9000/nve-wire"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }

        // Cycle 1: type 35 distinct values without echoes (v1..v3 evicted; v4..v35 stay in-flight).
        for (k in 1..35) {
            compose.onNodeWithTag("field").performTextReplacement("v$k")
        }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("v35")

        // Deliver v3 FIRST: because v3 was evicted at the 32-entry cap, it is treated as an app
        // rewrite and resets the field to "v3" (an unbounded queue would ignore v3 and keep "v35").
        host.scene = fieldScene("v3", intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("v3")

        // Cycle 2: in a fresh queue (cleared by the app rewrite above), type v1..v35 again and
        // deliver v4 FIRST — the 32nd entry from the end stays retained, so the field keeps "v35".
        for (k in 1..35) {
            compose.onNodeWithTag("field").performTextReplacement("v$k")
        }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("v35")

        host.scene = fieldScene("v4", intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("v35")
    }

    @Test
    fun autofillHintsInputModesAndMaxLengthWireIntoComposeSemanticsAndOptions() {
        // Exhaustive 16-variant autofill ContentType mapping + absent null.
        assertNull(NveTextInputHints.contentType(null))
        assertNull(NveTextInputHints.contentType(NveTables.Values.AutofillHint.OFF))
        val expectedTypes = mapOf(
            NveTables.Values.AutofillHint.NAME to ContentType.PersonFullName,
            NveTables.Values.AutofillHint.GIVEN_NAME to ContentType.PersonFirstName,
            NveTables.Values.AutofillHint.FAMILY_NAME to ContentType.PersonLastName,
            NveTables.Values.AutofillHint.EMAIL to ContentType.EmailAddress,
            NveTables.Values.AutofillHint.USERNAME to ContentType.Username,
            NveTables.Values.AutofillHint.CURRENT_PASSWORD to ContentType.Password,
            NveTables.Values.AutofillHint.NEW_PASSWORD to ContentType.NewPassword,
            NveTables.Values.AutofillHint.ONE_TIME_CODE to ContentType.SmsOtpCode,
            NveTables.Values.AutofillHint.TEL to ContentType.PhoneNumber,
            NveTables.Values.AutofillHint.STREET_ADDRESS to ContentType.AddressStreet,
            NveTables.Values.AutofillHint.POSTAL_CODE to ContentType.PostalCode,
            NveTables.Values.AutofillHint.COUNTRY to ContentType.AddressCountry,
            NveTables.Values.AutofillHint.CC_NUMBER to ContentType.CreditCardNumber,
            NveTables.Values.AutofillHint.CC_EXP to ContentType.CreditCardExpirationDate,
            NveTables.Values.AutofillHint.CC_CSC to ContentType.CreditCardSecurityCode,
        )
        for ((hint, ct) in expectedTypes) {
            assertEquals("hint=$hint", ct, NveTextInputHints.contentType(hint))
        }

        // InputMode + secure numeric password + IME action + capitalization.
        fun opts(
            mode: Int = NveTables.Values.InputMode.TEXT,
            kind: Int = NveTables.Values.InputKind.TEXT,
            secure: Boolean = false,
            multiline: Boolean = false,
            autofill: Int? = null,
        ) = NveTextInputHints.keyboardOptions(
            NveInput("", "", secure, multiline, false, kind, mode, autofill, 0),
        )
        assertEquals(KeyboardType.Email, opts(mode = NveTables.Values.InputMode.EMAIL).keyboardType)
        assertEquals(KeyboardType.Phone, opts(mode = NveTables.Values.InputMode.TEL).keyboardType)
        assertEquals(KeyboardType.Uri, opts(mode = NveTables.Values.InputMode.URL).keyboardType)
        assertEquals(KeyboardType.Number, opts(mode = NveTables.Values.InputMode.NUMERIC).keyboardType)
        assertEquals(KeyboardType.Decimal, opts(mode = NveTables.Values.InputMode.DECIMAL).keyboardType)
        assertEquals(KeyboardType.NumberPassword, opts(mode = NveTables.Values.InputMode.NUMERIC, secure = true).keyboardType)
        assertEquals(KeyboardType.Password, opts(mode = NveTables.Values.InputMode.TEXT, secure = true).keyboardType)
        assertEquals(ImeAction.Search, opts(mode = NveTables.Values.InputMode.SEARCH).imeAction)
        assertEquals(ImeAction.Default, opts(mode = NveTables.Values.InputMode.SEARCH, multiline = true).imeAction)
        assertEquals(KeyboardCapitalization.Words, opts(autofill = NveTables.Values.AutofillHint.NAME).capitalization)
        assertEquals(KeyboardCapitalization.None, opts(autofill = NveTables.Values.AutofillHint.ONE_TIME_CODE).capitalization)

        // Grapheme-safe maxLength clamping (emoji sequence counts as 1 grapheme).
        assertEquals("123456", NveTextInputHints.clampMaxLength("12345678", 6))
        assertEquals("a\uD83D\uDC4B\uD83C\uDFFD", NveTextInputHints.clampMaxLength("a\uD83D\uDC4B\uD83C\uDFFDxyz", 2))

        // Live Compose semantics + maxLength clamping inside NveSurface.
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 40f)
            .node(4, 2, 0f, 50f, 200f, 40f)
            .node(5, 2, 0f, 100f, 200f, 40f)
            .node(6, 2, 0f, 150f, 200f, 40f)
        val inp = s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
        s.set(inp, 3, NveTables.TextInput.VALUE, "")
            .set(inp, 3, NveTables.TextInput.AUTOFILL, NveTables.Values.AutofillHint.ONE_TIME_CODE)
            .set(inp, 3, NveTables.TextInput.INPUT_MODE, NveTables.Values.InputMode.NUMERIC)
            .set(inp, 3, NveTables.TextInput.MAX_LENGTH, 6)
        s.set(inp, 4, NveTables.TextInput.VALUE, "")
            .set(inp, 4, NveTables.TextInput.AUTOFILL, NveTables.Values.AutofillHint.OFF)
        s.set(inp, 5, NveTables.TextInput.VALUE, "")
            .set(inp, 5, NveTables.TextInput.AUTOFILL, NveTables.Values.AutofillHint.CC_CSC)
        s.set(inp, 6, NveTables.TextInput.VALUE, "")
        val dbg = s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS)
        s.set(dbg, 3, NveTables.DebugId.TEST_ID, "otp")
            .set(dbg, 4, NveTables.DebugId.TEST_ID, "off")
            .set(dbg, 5, NveTables.DebugId.TEST_ID, "csc")
            .set(dbg, 6, NveTables.DebugId.TEST_ID, "plain")

        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.Paired("ws://pair.example.test:9000/nve-wire"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        val otpNode = compose.onNodeWithTag("otp").fetchSemanticsNode()
        val offNode = compose.onNodeWithTag("off").fetchSemanticsNode()
        val cscNode = compose.onNodeWithTag("csc").fetchSemanticsNode()
        val plainNode = compose.onNodeWithTag("plain").fetchSemanticsNode()

        assertEquals(ContentType.SmsOtpCode, otpNode.config.getOrNull(SemanticsProperties.ContentType))
        assertEquals(ContentDataType.None, offNode.config.getOrNull(SemanticsProperties.ContentDataType))
        assertEquals(ContentType.CreditCardSecurityCode, cscNode.config.getOrNull(SemanticsProperties.ContentType))
        assertNull(plainNode.config.getOrNull(SemanticsProperties.ContentType))
        assertFalse(plainNode.config.getOrNull(SemanticsProperties.ContentDataType) == ContentDataType.None)

        compose.onNodeWithTag("otp").performTextReplacement("123456789")
        compose.waitForIdle()
        compose.onNodeWithTag("otp").assertTextEquals("123456")
        val lastChange = host.rings.last { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals("123456", lastChange.text(0))

        // Active IME composition (`composition != null`) is NEVER clamped mid-preedit; once
        // composition commits (`composition == null`), grapheme-safe `maxLength` clamping applies.
        val composing = TextFieldValue(text = "にほんごとてもながい", selection = TextRange(10), composition = TextRange(0, 10))
        val preeditOutcome = reconcileTextFieldValue("ab", composing, maxLength = 4)
        assertEquals("IME preedit preserved unclamped", "にほんごとてもながい", preeditOutcome.nextValue.text)
        assertEquals(TextRange(0, 10), preeditOutcome.nextValue.composition)
        assertNull("no premature textChange during IME composition", preeditOutcome.committedText)

        val zwj = "\uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67"
        val commitOutcome = reconcileTextFieldValue("ab", TextFieldValue("$zwj$zwj${zwj}12", TextRange(17)), maxLength = 4)
        assertEquals("committed text clamped by grapheme clusters", "$zwj$zwj${zwj}1", commitOutcome.committedText)
        assertEquals("$zwj$zwj${zwj}1", commitOutcome.nextValue.text)
    }

    @Test
    fun gboardComposingTextFlushesClampsAndSubmitsOnDoneSearchAndBlur() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 40f)
            .node(4, 2, 0f, 50f, 200f, 40f)
            .node(5, 2, 0f, 100f, 200f, 40f)
        val inp = s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
        s.set(inp, 3, NveTables.TextInput.VALUE, "")
            .set(inp, 3, NveTables.TextInput.MAX_LENGTH, 4)
            .set(inp, 4, NveTables.TextInput.VALUE, "")
            .set(inp, 4, NveTables.TextInput.INPUT_MODE, NveTables.Values.InputMode.SEARCH)
            .set(inp, 4, NveTables.TextInput.MAX_LENGTH, 4)
            .set(inp, 5, NveTables.TextInput.VALUE, "")
            .set(inp, 5, NveTables.TextInput.MAX_LENGTH, 4)
        val dbg = s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS)
        s.set(dbg, 3, NveTables.DebugId.TEST_ID, "comp-done")
            .set(dbg, 4, NveTables.DebugId.TEST_ID, "comp-search")
            .set(dbg, 5, NveTables.DebugId.TEST_ID, "comp-blur")

        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.Paired("ws://pair.example.test:9000/nve-wire"))
        var hostView: View? = null
        compose.setContent {
            hostView = LocalView.current
            NveSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        compose.waitForIdle()

        // 1. Live Gboard composing span + ImeAction.Done flushes clamped textChange and submits.
        compose.onNodeWithTag("comp-done").requestFocus()
        compose.waitForIdle()
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())
            assertTrue("AndroidComposeView supplies active InputConnection", ic != null)
            ic!!.setComposingText("helloworld", 1)
        }
        compose.waitForIdle()
        assertTrue(
            "no unclamped textChange while composing",
            host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
        )
        compose.onNodeWithTag("comp-done").performImeAction()
        compose.waitForIdle()
        compose.onNodeWithTag("comp-done").assertTextEquals("hell")
        val doneChange = host.rings.last { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        val doneSubmit = host.rings.last { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_SUBMIT) }
        assertEquals("hell", doneChange.text(0))
        assertEquals("hell", doneSubmit.text(0))

        // 2. Live Gboard composing span + ImeAction.Search flushes clamped textChange and submits.
        host.rings.clear()
        compose.onNodeWithTag("comp-search").requestFocus()
        compose.waitForIdle()
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())
            assertTrue(ic != null)
            ic!!.setComposingText("searching", 1)
        }
        compose.waitForIdle()
        compose.onNodeWithTag("comp-search").performImeAction()
        compose.waitForIdle()
        compose.onNodeWithTag("comp-search").assertTextEquals("sear")
        val searchChange = host.rings.last { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        val searchSubmit = host.rings.last { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_SUBMIT) }
        assertEquals("sear", searchChange.text(0))
        assertEquals("sear", searchSubmit.text(0))

        // 3. Blurring a field while Gboard holds a live composing span flushes & clamps before blur.
        host.rings.clear()
        compose.onNodeWithTag("comp-blur").requestFocus()
        compose.waitForIdle()
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())
            assertTrue(ic != null)
            ic!!.setComposingText("blurredtext", 1)
        }
        compose.waitForIdle()
        compose.onNodeWithTag("comp-done").requestFocus()
        compose.waitForIdle()
        compose.onNodeWithTag("comp-blur").assertTextEquals("blur")
        val blurChangeIdx = host.rings.indexOfLast {
            it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) && it.node(0) == s.id(5)
        }
        val blurEventIdx = host.rings.indexOfLast {
            it.isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_BLUR) && it.node(0) == s.id(5)
        }
        assertTrue("blur flushed clamped textChange before blur event", blurChangeIdx in 0 until blurEventIdx)
        assertEquals("blur", host.rings[blurChangeIdx].text(0))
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
        val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        s.set(text, 3, NveTables.Text.TEXT, "AutoText")
            .set(text, 4, NveTables.Text.TEXT, "NoneText")
            .set(text, 5, NveTables.Text.TEXT, "SelectableText")
            .set(text, 6, NveTables.Text.TEXT, "AllSelectable")
            .set(text, 7, NveTables.Text.TEXT, "HiddenSelectable")
        val typo = s.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
        s.set(typo, 4, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.NONE)
            .set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.TEXT)
            .set(typo, 6, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.ALL)
            .set(typo, 7, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.TEXT)
        val vis = s.table(NveTables.Visual.KEY, NveTables.Visual.WORDS)
        s.set(vis, 7, NveTables.Visual.VISIBILITY, NveTables.Values.Visibility.HIDDEN)
        val dbg = s.table(NveTables.DebugId.KEY, NveTables.DebugId.WORDS)
        s.set(dbg, 3, NveTables.DebugId.TEST_ID, "t-auto")
            .set(dbg, 4, NveTables.DebugId.TEST_ID, "t-none")
            .set(dbg, 5, NveTables.DebugId.TEST_ID, "t-text")
            .set(dbg, 6, NveTables.DebugId.TEST_ID, "t-all")
            .set(dbg, 7, NveTables.DebugId.TEST_ID, "t-hidden")

        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))
        compose.setContent { NveSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        // Capture resolved userSelect accurately for every variant.
        assertEquals(NveTables.Values.UserSelect.AUTO, controller.scene.at(s.id(3)).textStyle.userSelect)
        assertEquals(NveTables.Values.UserSelect.NONE, controller.scene.at(s.id(4)).textStyle.userSelect)
        assertEquals(NveTables.Values.UserSelect.TEXT, controller.scene.at(s.id(5)).textStyle.userSelect)
        assertEquals(NveTables.Values.UserSelect.ALL, controller.scene.at(s.id(6)).textStyle.userSelect)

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
        assertTrue(NveWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE))
        assertFalse(NveWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING))
        // Partial embedded Compose surface ending 100px above window bottom under 300px IME -> 200px local overlap.
        assertEquals(200f, NveWindowInsetsBridge.clampLocalBottomOcclusionPx(900, 1000, 300), 0.01f)
        assertEquals(0f, NveWindowInsetsBridge.clampLocalBottomOcclusionPx(600, 1000, 300), 0.01f)

        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 30f)
        s.set(s.table(NveTables.Text.KEY, NveTables.Text.WORDS), 3, NveTables.Text.TEXT, "Sibling")
        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host)
        controller.start(NveSource.App("/libnve_app.so"))

        val counts = HashMap<Int, Int>()
        var hostView: View? = null
        compose.setContent {
            hostView = LocalView.current
            CompositionLocalProvider(LocalNodeCompositions provides { id: Int -> counts[id] = (counts[id] ?: 0) + 1 }) {
                NveSurface(controller, Modifier.fillMaxSize())
            }
        }
        compose.waitForIdle()
        val beforeCounts = HashMap(counts)
        assertTrue(
            "initial SERVICE_WINDOW safe-area & keyboard pushes sent",
            host.hostPushEvents.any { it.first == NveAbi.SERVICE_WINDOW && it.second == NveAbi.EVENT_WINDOW_SAFE_AREA_INSETS } &&
                host.hostPushEvents.any { it.first == NveAbi.SERVICE_WINDOW && it.second == NveAbi.EVENT_WINDOW_KEYBOARD_INSETS },
        )

        // Dispatch live IME + status-bar WindowInsets to the Compose host view: observer must push
        // updated 8B/16B payloads while causing ZERO sibling NveNodeContent recompositions!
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
            it.first == NveAbi.SERVICE_WINDOW && it.second == NveAbi.EVENT_WINDOW_KEYBOARD_INSETS
        }
        val safePushes = host.hostPushEvents.filter {
            it.first == NveAbi.SERVICE_WINDOW && it.second == NveAbi.EVENT_WINDOW_SAFE_AREA_INSETS
        }
        val lastKb = ByteBuffer.wrap(kbPushes.last().third!!).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(300f, lastKb.getFloat(0), 1f)
        assertEquals(NveAbi.KEYBOARD_INSET_FLAG_VISIBLE, lastKb.getShort(6).toInt() and 0xFFFF)
        val lastSafe = ByteBuffer.wrap(safePushes.last().third!!).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(48f, lastSafe.getFloat(0), 1f)
        assertEquals("120Hz IME inset updates must cause 0 sibling recompositions", beforeCounts, HashMap(counts))
    }
}
