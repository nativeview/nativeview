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
}
