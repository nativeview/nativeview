package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvGenericA11ySemanticsComposeTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun genericLiveExpandedCheckedRangeRequiredAndHiddenAncestorProjectInCompose() {
        fun buildFrame(
            frameId: Long,
            liveMode: Int,
            liveText: String,
            expanded: Int,
            checked: Int,
            valueNow: Float,
            required: Boolean,
            hideAncestor: Boolean,
        ): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 320f, 360f)
                .node(3, 2, 0f, 0f, 300f, 40f)    // live text
                .node(4, 2, 0f, 44f, 300f, 40f)   // disclosure trigger
                .node(5, 2, 0f, 88f, 300f, 40f)   // checkbox + required
                .node(6, 2, 0f, 132f, 300f, 40f)  // progress/range
                .node(7, 2, 0f, 176f, 300f, 50f)  // ancestor (possibly aria-hidden)
                .node(8, 7, 0f, 176f, 300f, 40f)  // child live node under ancestor
            val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            s.set(dbg, 3, NvTables.DebugId.TEST_ID, "live-node")
            s.set(dbg, 4, NvTables.DebugId.TEST_ID, "disclosure")
            s.set(dbg, 5, NvTables.DebugId.TEST_ID, "check-req")
            s.set(dbg, 6, NvTables.DebugId.TEST_ID, "range-node")
            s.set(dbg, 8, NvTables.DebugId.TEST_ID, "hidden-child-live")

            val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
            s.set(a11y, 3, NvTables.Accessibility.LABEL, liveText)
            s.set(a11y, 3, NvTables.Accessibility.LIVE, liveMode)

            s.set(a11y, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            s.set(a11y, 4, NvTables.Accessibility.LABEL, "Details")
            s.set(a11y, 4, NvTables.Accessibility.EXPANDED, expanded)

            s.set(a11y, 5, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.CHECKBOX)
            s.set(a11y, 5, NvTables.Accessibility.LABEL, "Accept terms")
            s.set(a11y, 5, NvTables.Accessibility.CHECKED, checked)
            if (required) s.set(a11y, 5, NvTables.Accessibility.REQUIRED, 1)

            s.set(a11y, 6, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.PROGRESS_BAR)
            s.set(a11y, 6, NvTables.Accessibility.LABEL, "Upload")
            s.set(a11y, 6, NvTables.Accessibility.VALUE_MIN, 0f)
            s.set(a11y, 6, NvTables.Accessibility.VALUE_MAX, 100f)
            s.set(a11y, 6, NvTables.Accessibility.VALUE_NOW, valueNow)

            if (hideAncestor) s.set(a11y, 7, NvTables.Accessibility.HIDDEN, 1)
            s.set(a11y, 8, NvTables.Accessibility.LABEL, "Nested alert")
            s.set(a11y, 8, NvTables.Accessibility.LIVE, NvTables.Values.AriaLive.ASSERTIVE)

            val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            s.setEvents(inter, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            return s
        }

        val host = FakeRuntimeHost(
            buildFrame(
                frameId = 1L,
                liveMode = NvTables.Values.AriaLive.POLITE,
                liveText = "April 2026",
                expanded = NvTables.Values.AriaTriState.FALSE,
                checked = NvTables.Values.AriaTriState.MIXED,
                valueNow = 35f,
                required = true,
                hideAncestor = true,
            ),
        )
        val ctrl = NvSurfaceController(host)
        ctrl.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(ctrl, Modifier.size(320.dp, 360.dp)) }

        compose.onNodeWithTag("live-node")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ContentDescription, listOf("April 2026")))

        compose.onNodeWithTag("disclosure")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "collapsed"))
            .assert(SemanticsMatcher.keyIsDefined(SemanticsActions.Expand))
            .assert(SemanticsMatcher.keyNotDefined(SemanticsActions.Collapse))

        host.rings.clear()
        compose.onNodeWithTag("disclosure").performSemanticsAction(SemanticsActions.Expand)
        compose.waitForIdle()
        assertEquals(1, host.rings.size)

        compose.onNodeWithTag("check-req")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ToggleableState, ToggleableState.Indeterminate))
            .assert(SemanticsMatcher.expectValue(NvRequiredSemanticsKey, true))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "required"))

        compose.onNodeWithTag("range-node")
            .assert(
                SemanticsMatcher.expectValue(
                    SemanticsProperties.ProgressBarRangeInfo,
                    ProgressBarRangeInfo(35f, 0f..100f),
                ),
            )

        // Descendant of aria-hidden="true" ancestor is stripped from Compose semantics tree.
        compose.onNodeWithTag("hidden-child-live").assertDoesNotExist()

        // Frame 2: live text changes to assertive, disclosure expands, checked -> On, required clears,
        // range updates, ancestor unhides.
        host.scene = buildFrame(
            frameId = 2L,
            liveMode = NvTables.Values.AriaLive.ASSERTIVE,
            liveText = "Invalid email",
            expanded = NvTables.Values.AriaTriState.TRUE,
            checked = NvTables.Values.AriaTriState.TRUE,
            valueNow = 80f,
            required = false,
            hideAncestor = false,
        ).also { it.dirty = intArrayOf(3, 4, 5, 6, 7, 8) }
        compose.runOnIdle { ctrl.render() }
        compose.waitForIdle()

        compose.onNodeWithTag("live-node")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Assertive))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ContentDescription, listOf("Invalid email")))

        compose.onNodeWithTag("disclosure")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "expanded"))
            .assert(SemanticsMatcher.keyNotDefined(SemanticsActions.Expand))
            .assert(SemanticsMatcher.keyIsDefined(SemanticsActions.Collapse))

        compose.onNodeWithTag("check-req")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ToggleableState, ToggleableState.On))
            .assert(SemanticsMatcher.keyNotDefined(NvRequiredSemanticsKey))
            .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.StateDescription))

        compose.onNodeWithTag("range-node")
            .assert(
                SemanticsMatcher.expectValue(
                    SemanticsProperties.ProgressBarRangeInfo,
                    ProgressBarRangeInfo(80f, 0f..100f),
                ),
            )

        compose.onNodeWithTag("hidden-child-live")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Assertive))
    }

    @Test
    fun listCollectionInfoAndItemIndicesExcludeBoxKindNoneItemsInCompose() {
        fun frame(frameId: Long, hideMiddle: Boolean): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 320f, 200f)
                .node(3, 2, 0f, 0f, 320f, 40f)
                .node(4, 2, 0f, 44f, 320f, 40f)
                .node(5, 2, 0f, 88f, 320f, 40f)
            val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            s.set(dbg, 2, NvTables.DebugId.TEST_ID, "list")
            s.set(dbg, 3, NvTables.DebugId.TEST_ID, "item-a")
            s.set(dbg, 4, NvTables.DebugId.TEST_ID, "item-b")
            s.set(dbg, 5, NvTables.DebugId.TEST_ID, "item-c")
            val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
            s.set(a11y, 2, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.LIST)
            s.set(a11y, 2, NvTables.Accessibility.LABEL, "Steps")
            s.set(a11y, 3, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.LIST_ITEM)
            s.set(a11y, 3, NvTables.Accessibility.LABEL, "Alpha")
            s.set(a11y, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.LIST_ITEM)
            s.set(a11y, 4, NvTables.Accessibility.LABEL, "Beta")
            s.set(a11y, 5, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.LIST_ITEM)
            s.set(a11y, 5, NvTables.Accessibility.LABEL, "Gamma")
            if (hideMiddle) s.boxKind(4, NvRuntimeAbi.BOX_KIND_NONE)
            return s
        }

        val host = FakeRuntimeHost(frame(1L, hideMiddle = true))
        val ctrl = NvSurfaceController(host)
        ctrl.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(ctrl, Modifier.size(320.dp, 200.dp)) }
        compose.waitForIdle()

        compose.onNodeWithTag("list").assert(
            SemanticsMatcher("CollectionInfo(rowCount=2)") {
                it.config.getOrNull(SemanticsProperties.CollectionInfo)?.rowCount == 2
            },
        )
        compose.onNodeWithTag("item-a").assert(
            SemanticsMatcher("CollectionItemInfo(rowIndex=0)") {
                it.config.getOrNull(SemanticsProperties.CollectionItemInfo)?.rowIndex == 0
            },
        )
        compose.onNodeWithTag("item-c").assert(
            SemanticsMatcher("CollectionItemInfo(rowIndex=1)") {
                it.config.getOrNull(SemanticsProperties.CollectionItemInfo)?.rowIndex == 1
            },
        )

        host.scene = frame(2L, hideMiddle = false).also { it.dirty = intArrayOf(2, 3, 4, 5) }
        compose.runOnIdle { ctrl.render() }
        compose.waitForIdle()

        compose.onNodeWithTag("list").assert(
            SemanticsMatcher("CollectionInfo(rowCount=3)") {
                it.config.getOrNull(SemanticsProperties.CollectionInfo)?.rowCount == 3
            },
        )
        compose.onNodeWithTag("item-b").assert(
            SemanticsMatcher("CollectionItemInfo(rowIndex=1)") {
                it.config.getOrNull(SemanticsProperties.CollectionItemInfo)?.rowIndex == 1
            },
        )
        compose.onNodeWithTag("item-c").assert(
            SemanticsMatcher("CollectionItemInfo(rowIndex=2)") {
                it.config.getOrNull(SemanticsProperties.CollectionItemInfo)?.rowIndex == 2
            },
        )
    }

    @Test
    fun keyShortcutsAndComputedAccessibleNamesProjectInCompose() {
        fun encodeAriaRelations(labelledBy: String): ByteArray {
            val lby = labelledBy.toByteArray(Charsets.UTF_8)
            val buf = java.nio.ByteBuffer.allocate(16 + lby.size).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            buf.putInt(0).putInt(lby.size).putInt(0).putInt(0)
            buf.put(lby)
            return buf.array()
        }

        val s1 = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 320f, 240f)
            // 3: Hidden label referenced by aria-labelledby on node 4
            .node(3, 2, 0f, 0f, 100f, 20f)
            // 4: Button with aria-labelledby + key_shortcuts
            .node(4, 2, 0f, 30f, 200f, 40f)
            // 5: Button deriving accessible name from visible child text (skipping aria-hidden child)
            .node(5, 2, 0f, 80f, 200f, 40f)
            .node(6, 5, 0f, 0f, 80f, 20f)
            .node(7, 5, 80f, 0f, 40f, 20f)
        val dbg = s1.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s1.set(dbg, 3, NvTables.DebugId.ID, "ext-lbl")
        s1.set(dbg, 4, NvTables.DebugId.TEST_ID, "btn-labelled")
        s1.set(dbg, 5, NvTables.DebugId.TEST_ID, "btn-from-content")

        val txt = s1.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s1.set(txt, 3, NvTables.Text.TEXT, "Command Palette")
        s1.set(txt, 6, NvTables.Text.TEXT, "Save Draft")
        s1.set(txt, 7, NvTables.Text.TEXT, "Decorative")

        val a11y = s1.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s1.set(a11y, 3, NvTables.Accessibility.HIDDEN, 1)
        s1.set(a11y, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
        s1.set(a11y, 4, NvTables.Accessibility.RELATIONS, 41)
        s1.set(a11y, 4, NvTables.Accessibility.KEY_SHORTCUTS, "Meta+K")
        s1.set(a11y, 4, NvTables.Accessibility.REQUIRED, 1)
        s1.set(a11y, 5, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
        s1.set(a11y, 5, NvTables.Accessibility.KEY_SHORTCUTS, "Control+S")
        s1.set(a11y, 7, NvTables.Accessibility.HIDDEN, 1)

        val host = FakeRuntimeHost(s1)
        host.resources[41] = NvResource(
            io.github.nativeview.host.Key64.of("nv.res.aria_relations"),
            java.nio.ByteBuffer.wrap(encodeAriaRelations("ext-lbl")).order(java.nio.ByteOrder.LITTLE_ENDIAN),
        )
        val ctrl = NvSurfaceController(host)
        ctrl.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(ctrl, Modifier.size(320.dp, 240.dp)) }
        compose.waitForIdle()

        compose.onNodeWithTag("btn-labelled")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ContentDescription, listOf("Command Palette")))
            .assert(SemanticsMatcher.expectValue(NvKeyShortcutsSemanticsKey, "Meta+K"))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "required, Shortcut: Meta+K"))

        compose.onNodeWithTag("btn-from-content")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ContentDescription, listOf("Save Draft")))
            .assert(SemanticsMatcher.expectValue(NvKeyShortcutsSemanticsKey, "Control+S"))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Shortcut: Control+S"))
    }

    @Test
    fun dialogAndTextWithDescribedByOnlyDoNotRunStep2FAndWrongKindOrPresentationConflictHandled() {
        fun encodeRelations(labelledBy: String, describedBy: String): ByteArray {
            val l = labelledBy.toByteArray(Charsets.UTF_8)
            val d = describedBy.toByteArray(Charsets.UTF_8)
            val buf = java.nio.ByteBuffer.allocate(16 + l.size + d.size).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            buf.putInt(0).putInt(l.size).putInt(d.size).putInt(0).put(l).put(d)
            return buf.array()
        }

        val s = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 320f, 240f)
            // 3: Dialog with aria-describedby only + child text (4) -> must NOT concatenate child text.
            .node(3, 2, 0f, 0f, 300f, 60f)
            .node(4, 3, 0f, 0f, 280f, 30f)
            // 5: Text node with aria-describedby only -> must NOT duplicate into ContentDescription.
            .node(5, 2, 0f, 70f, 200f, 30f)
            // 6: Button pointing at a wrong-kind resource -> must ignore wrong-kind buffer.
            .node(6, 2, 0f, 110f, 200f, 30f)
            // 7: role="presentation" + aria-keyshortcuts -> conflict overrides presentation.
            .node(7, 2, 0f, 150f, 200f, 30f)
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(dbg, 3, NvTables.DebugId.TEST_ID, "dlg-desc-only")
        s.set(dbg, 4, NvTables.DebugId.ID, "desc-body")
        s.set(dbg, 5, NvTables.DebugId.TEST_ID, "txt-desc-only")
        s.set(dbg, 6, NvTables.DebugId.TEST_ID, "btn-wrong-kind")
        s.set(dbg, 7, NvTables.DebugId.TEST_ID, "pres-shortcut")

        val txt = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(txt, 4, NvTables.Text.TEXT, "Are you sure you want to delete?")
        s.set(txt, 5, NvTables.Text.TEXT, "Inline helper")

        val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s.set(a11y, 3, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.DIALOG)
        s.set(a11y, 3, NvTables.Accessibility.RELATIONS, 51)
        s.set(a11y, 5, NvTables.Accessibility.RELATIONS, 51)
        s.set(a11y, 6, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
        s.set(a11y, 6, NvTables.Accessibility.RELATIONS, 52)
        s.set(a11y, 7, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.PRESENTATION)
        s.set(a11y, 7, NvTables.Accessibility.KEY_SHORTCUTS, "Shift+?")

        val host = FakeRuntimeHost(s)
        host.resources[51] = NvResource(
            io.github.nativeview.host.SceneAccName.ARIA_RELATIONS_KIND,
            java.nio.ByteBuffer.wrap(encodeRelations("", "desc-body")).order(java.nio.ByteOrder.LITTLE_ENDIAN),
        )
        host.resources[52] = NvResource(
            io.github.nativeview.host.Key64.of("nv.res.box_shape"),
            java.nio.ByteBuffer.wrap(encodeRelations("desc-body", "")).order(java.nio.ByteOrder.LITTLE_ENDIAN),
        )
        val ctrl = NvSurfaceController(host)
        ctrl.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(ctrl, Modifier.size(320.dp, 240.dp)) }
        compose.waitForIdle()

        compose.onNodeWithTag("dlg-desc-only").assert(
            SemanticsMatcher("No ContentDescription on Dialog with describedby only") {
                it.config.getOrNull(SemanticsProperties.ContentDescription) == null
            },
        )
        compose.onNodeWithTag("txt-desc-only").assert(
            SemanticsMatcher("No ContentDescription on Text with describedby only") {
                it.config.getOrNull(SemanticsProperties.ContentDescription) == null
            },
        )
        compose.onNodeWithTag("btn-wrong-kind").assert(
            SemanticsMatcher("Wrong resource kind ignored for aria-labelledby") {
                it.config.getOrNull(SemanticsProperties.ContentDescription) == null
            },
        )
        compose.onNodeWithTag("pres-shortcut")
            .assert(SemanticsMatcher.expectValue(NvKeyShortcutsSemanticsKey, "Shift+?"))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Shortcut: Shift+?"))
    }
}
