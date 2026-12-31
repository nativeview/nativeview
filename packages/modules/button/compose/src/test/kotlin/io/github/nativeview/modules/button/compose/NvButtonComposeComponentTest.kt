package io.github.nativeview.modules.button.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import org.junit.Assert.assertNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.button.generated.NvButtonTables
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonRole
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonSize
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonVariant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Full Robolectric Compose UI tests for [NvButtonComposeComponent] and [NvPressableComposeComponent]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvButtonComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeRuntimeHost(
        var scene: TestScene,
        override val handlesRawPointer: Boolean = false,
        var rawPointerOutcome: Int = 0,
    ) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val presses = ArrayList<Triple<Int, Float, Float>>()
        val rawPointerUpCount = IntArray(1)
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
            listener?.invoke(scene.reader(), NvResourceLookup { null })
            return true
        }

        override fun send(write: FrameHost.EventWriter): Int = sendEx(write, null)

        override fun sendEx(write: FrameHost.EventWriter, outDisposition: IntArray?): Int {
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            val reader = EventRingReader().attach(w.buffer().array().copyOf(w.length()))
            for (i in 0 until reader.count()) {
                if (reader.isRawPointer(i)) {
                    if (reader.event(i) == NvAbi.INTERACTION_EVENT_POINTER_UP) {
                        rawPointerUpCount[0]++
                        if (outDisposition != null && outDisposition.size > 1) {
                            outDisposition[1] = rawPointerOutcome
                        }
                    }
                } else if (reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS, i)) {
                    presses.add(Triple(reader.node(i), reader.payloadF32(i, 0), reader.payloadF32(i, 1)))
                }
            }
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
        override val dispatchIsSynchronous: Boolean = true
        override val lastError: String = ""
        override fun close() {}
    }

    private fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    private fun registry() = NvComposeComponentRegistry()
        .register(NvButtonComposeComponent())
        .register(NvPressableComposeComponent())

    @Test
    fun mountsAllFiveVariantsDispatchesPressAndHonorsDisabledAndLoading() {
        val scene = TestScene(capacity = 16, frameId = 1L)
            .node(2, 1, 0f, 0f, 140f, 38f) // Primary
            .node(3, 1, 0f, 44f, 140f, 38f) // Secondary
            .node(4, 1, 0f, 88f, 140f, 38f) // Outline
            .node(5, 1, 0f, 132f, 140f, 38f) // Ghost
            .node(6, 1, 0f, 176f, 140f, 38f) // Destructive + disabled
            .node(7, 1, 0f, 220f, 140f, 38f) // Loading

        val btn = scene.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
        btn.set(2, NvButtonTables.Button.LABEL, "Primary")
            .set(2, NvButtonTables.Button.VARIANT, ButtonVariant.PRIMARY)
            .set(2, NvButtonTables.Button.SIZE, ButtonSize.MD)
            .set(2, NvButtonTables.Button.ROLE, ButtonRole.SUBMIT)
        btn.set(3, NvButtonTables.Button.LABEL, "Secondary")
            .set(3, NvButtonTables.Button.VARIANT, ButtonVariant.SECONDARY)
            .set(3, NvButtonTables.Button.SIZE, ButtonSize.SM)
        btn.set(4, NvButtonTables.Button.LABEL, "Outline")
            .set(4, NvButtonTables.Button.VARIANT, ButtonVariant.OUTLINE)
            .set(4, NvButtonTables.Button.SIZE, ButtonSize.LG)
            .set(4, NvButtonTables.Button.TINT, packRgba(37, 99, 235))
        btn.set(5, NvButtonTables.Button.LABEL, "Ghost")
            .set(5, NvButtonTables.Button.VARIANT, ButtonVariant.GHOST)
        btn.set(6, NvButtonTables.Button.LABEL, "Delete")
            .set(6, NvButtonTables.Button.VARIANT, ButtonVariant.DESTRUCTIVE)
            .set(6, NvButtonTables.Button.DISABLED, true)
        btn.set(7, NvButtonTables.Button.LABEL, "Saving")
            .set(7, NvButtonTables.Button.VARIANT, ButtonVariant.PRIMARY)
            .set(7, NvButtonTables.Button.LOADING, true)

        val dbg = scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        dbg.set(2, NvTables.DebugId.TEST_ID, "btn-primary")
            .set(3, NvTables.DebugId.TEST_ID, "btn-secondary")
            .set(4, NvTables.DebugId.TEST_ID, "btn-outline")
            .set(5, NvTables.DebugId.TEST_ID, "btn-ghost")
            .set(6, NvTables.DebugId.TEST_ID, "btn-disabled")
            .set(7, NvTables.DebugId.TEST_ID, "btn-loading")

        scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            .set(2, NvTables.Visual.BACKGROUND, packRgba(124, 58, 237))
            .set(2, NvTables.Visual.BORDER_RADIUS, 16f)
        scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(2, NvTables.Typography.COLOR, packRgba(255, 255, 255))
            .set(2, NvTables.Typography.FONT_SIZE, 18f)
            .set(2, NvTables.Typography.FONT_WEIGHT, 700)

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(300.dp, 300.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithText("Primary").assertIsDisplayed()
        compose.onNodeWithText("Secondary").assertIsDisplayed()
        compose.onNodeWithText("Outline").assertIsDisplayed()
        compose.onNodeWithText("Ghost").assertIsDisplayed()
        compose.onNodeWithTag("btn-disabled").assertIsNotEnabled()
        compose.onNodeWithTag("btn-loading").assertIsNotEnabled()
        assertEquals(
            "Loading",
            compose.onNodeWithTag("btn-loading").fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription),
        )
        compose.onNodeWithContentDescription("Saving").assertIsDisplayed()

        compose.onNodeWithTag("btn-primary").assertIsEnabled().performClick()
        compose.onNodeWithTag("btn-secondary").performClick()
        compose.onNodeWithTag("btn-outline").performClick()
        compose.onNodeWithTag("btn-ghost").performClick()
        compose.waitForIdle()

        assertEquals(4, host.presses.size)
        assertEquals(Triple(scene.id(2), 70f, 19f), host.presses[0])
        assertEquals(scene.id(3), host.presses[1].first)
        assertEquals(scene.id(4), host.presses[2].first)
        assertEquals(scene.id(5), host.presses[3].first)

        val primarySnap = controller.scene[scene.id(2)]?.component as? NvButtonSnapshot
        assertTrue(primarySnap != null && primarySnap.hasExplicitColor && primarySnap.hasExplicitFontSize && primarySnap.hasExplicitFontWeight)
        assertEquals(18f, primarySnap!!.explicitFontSizeDp, 0.001f)
        assertEquals(700, primarySnap.explicitFontWeight)
    }

    @Test
    fun liveRawPointerTargetedSuppressesDuplicateComposePress() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 140f, 38f)
        scene.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(2, NvButtonTables.Button.LABEL, "LiveTap")
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "btn-live")

        val host = FakeRuntimeHost(
            scene = scene,
            handlesRawPointer = true,
            rawPointerOutcome = NvRuntimeAbi.POINTER_OUTCOME_TARGETED,
        )
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 100.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("btn-live").performTouchInput { click() }
        compose.waitForIdle()

        assertEquals("raw pointer UP dispatched once", 1, host.rawPointerUpCount[0])
        assertEquals("clickFromNative suppressed duplicate native Press", 0, host.presses.size)
    }

    @Test
    fun defersVisualChildrenToUnstyledBoxAndSupportsPressable() {
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 160f, 44f) // composite button
            .node(3, 2, 12f, 6f, 100f, 24f) // visual child
            .node(4, 1, 0f, 60f, 160f, 44f) // enabled pressable
            .node(5, 4, 8f, 8f, 100f, 24f) // pressable child
            .node(6, 1, 0f, 120f, 160f, 44f) // loading pressable

        scene.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(2, NvButtonTables.Button.LABEL, "HiddenFallback")
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(3, NvTables.Text.TEXT, "ChildLabel")
            .set(5, NvTables.Text.TEXT, "PressChild")
        scene.table(NvButtonTables.Pressable.KEY, NvButtonTables.Pressable.WORDS)
            .set(4, NvButtonTables.Pressable.ROLE, ButtonRole.BUTTON)
            .set(6, NvButtonTables.Pressable.LOADING, true)
        val inter = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.setEvents(inter, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "btn-composite")
            .set(4, NvTables.DebugId.TEST_ID, "press-enabled")
            .set(6, NvTables.DebugId.TEST_ID, "press-loading")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 200.dp))
        }
        compose.waitForIdle()

        // Composite button renders its visual child directly without drawing fallback label.
        compose.onNodeWithText("ChildLabel").assertIsDisplayed()
        compose.onNodeWithText("HiddenFallback").assertDoesNotExist()
        compose.onNodeWithTag("btn-composite").performClick()

        // Pressable renders its child, dispatches press when enabled, and blocks when loading.
        compose.onNodeWithText("PressChild").assertIsDisplayed()
        compose.onNodeWithTag("press-enabled").assertIsEnabled().performClick()
        compose.onNodeWithTag("press-loading").assertIsNotEnabled()
        assertEquals(
            "Loading",
            compose.onNodeWithTag("press-loading").fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription),
        )
        compose.waitForIdle()

        assertEquals(listOf(scene.id(2), scene.id(4)), host.presses.map { it.first })
    }

    @Test
    fun pressablePreservesNonButtonRolesHonorsPointerEventsNoneAndGuardsReadOnlyPress() {
        val scene = TestScene(capacity = 16, frameId = 1L)
            .node(2, 1, 0f, 0f, 160f, 36f) // checkbox (interactive)
            .node(3, 1, 0f, 40f, 160f, 36f) // radio (interactive)
            .node(4, 1, 0f, 80f, 160f, 36f) // tab (interactive)
            .node(5, 1, 0f, 120f, 160f, 36f) // read-only checkbox (no Press listener)
            .node(6, 1, 0f, 160f, 160f, 36f) // pointerEvents = None (even with Press listener)
            .node(7, 1, 0f, 200f, 160f, 36f) // default pressable (no explicit ARIA role)

        val press = scene.table(NvButtonTables.Pressable.KEY, NvButtonTables.Pressable.WORDS)
        for (idx in 2..7) {
            press.set(idx, NvButtonTables.Pressable.ROLE, ButtonRole.BUTTON)
        }
        val a11y = scene.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
            .set(2, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.CHECKBOX)
            .set(3, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.RADIO)
            .set(4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.TAB)
            .set(5, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.CHECKBOX)
            .set(6, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.CHECKBOX)

        val inter = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(6, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
        val pressBit = NvTables.Values.InteractionEventSet.PRESS
        scene.setEvents(inter, 2, NvTables.Interaction.EVENTS_WORD, pressBit)
            .setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, pressBit)
            .setEvents(inter, 4, NvTables.Interaction.EVENTS_WORD, pressBit)
            .setEvents(inter, 6, NvTables.Interaction.EVENTS_WORD, pressBit)
            .setEvents(inter, 7, NvTables.Interaction.EVENTS_WORD, pressBit)

        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "p-checkbox")
            .set(3, NvTables.DebugId.TEST_ID, "p-radio")
            .set(4, NvTables.DebugId.TEST_ID, "p-tab")
            .set(5, NvTables.DebugId.TEST_ID, "p-readonly")
            .set(6, NvTables.DebugId.TEST_ID, "p-pe-none")
            .set(7, NvTables.DebugId.TEST_ID, "p-default")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(220.dp, 260.dp))
        }
        compose.waitForIdle()

        // Non-button ARIA roles must be preserved (never overwritten with Role.Button).
        assertEquals(
            Role.Checkbox,
            compose.onNodeWithTag("p-checkbox").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Role),
        )
        assertEquals(
            Role.RadioButton,
            compose.onNodeWithTag("p-radio").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Role),
        )
        assertEquals(
            Role.Tab,
            compose.onNodeWithTag("p-tab").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Role),
        )
        assertEquals(
            Role.Button,
            compose.onNodeWithTag("p-default").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Role),
        )

        // Read-only (pressable == false) and pointerEvents == None must NOT attach OnClick.
        assertNull(
            compose.onNodeWithTag("p-readonly").fetchSemanticsNode().config.getOrNull(SemanticsActions.OnClick),
        )
        assertNull(
            compose.onNodeWithTag("p-pe-none").fetchSemanticsNode().config.getOrNull(SemanticsActions.OnClick),
        )

        compose.onNodeWithTag("p-checkbox").performClick()
        compose.onNodeWithTag("p-radio").performClick()
        compose.onNodeWithTag("p-tab").performClick()
        compose.onNodeWithTag("p-default").performClick()
        compose.waitForIdle()

        assertEquals(
            listOf(scene.id(2), scene.id(3), scene.id(4), scene.id(7)),
            host.presses.map { it.first },
        )
    }

    @Test
    fun labeledPressableMergesIntoSingleButtonWithoutDuplicatingChildText() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 240f, 52f) // labeled atomic pressable row
            .node(3, 2, 12f, 8f, 60f, 20f) // short code text
            .node(4, 2, 80f, 8f, 148f, 20f) // description text

        scene.table(NvButtonTables.Pressable.KEY, NvButtonTables.Pressable.WORDS)
            .set(2, NvButtonTables.Pressable.ROLE, ButtonRole.BUTTON)
        scene.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
            .set(2, NvTables.Accessibility.LABEL, "Item A, Full description")
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(3, NvTables.Text.TEXT, "Item A")
            .set(4, NvTables.Text.TEXT, "Full description")
        val inter = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.setEvents(inter, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "labeled-row")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(260.dp, 80.dp))
        }
        compose.waitForIdle()

        val row = compose.onNodeWithTag("labeled-row").fetchSemanticsNode()
        assertEquals(listOf("Item A, Full description"), row.config.getOrNull(SemanticsProperties.ContentDescription))
        assertEquals(Role.Button, row.config.getOrNull(SemanticsProperties.Role))
        assertNull("descendant text must not duplicate explicit label", row.config.getOrNull(SemanticsProperties.Text))
        assertTrue("row exposes unified click action", row.config.contains(SemanticsActions.OnClick))

        compose.onNodeWithText("Item A").assertDoesNotExist()
        compose.onNodeWithText("Full description").assertDoesNotExist()
        compose.onNodeWithTag("labeled-row").performClick()
        compose.waitForIdle()
        assertEquals(listOf(scene.id(2)), host.presses.map { it.first })
    }
}
