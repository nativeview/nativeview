package io.github.nativeview.android

import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvGenericA11ySemanticsTest : RendererTestBase() {

    @Test
    fun liveRegionProjectsPoliteAssertiveAndResetsOnClearOrHiddenAncestor() {
        fun scene(frameId: Long, live: Int?, label: String, hideParent: Boolean): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(3, 2, 10f, 10f, 200f, 40f)
            val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
            if (hideParent) s.set(a11y, 2, NvTables.Accessibility.HIDDEN, 1)
            s.set(a11y, 3, NvTables.Accessibility.LABEL, label)
            if (live != null) s.set(a11y, 3, NvTables.Accessibility.LIVE, live)
            return s
        }

        val s1 = scene(1L, NvTables.Values.AriaLive.POLITE, "April 2026", hideParent = false)
        apply(s1)
        val liveView = view(s1, 3)
        assertEquals(View.ACCESSIBILITY_LIVE_REGION_POLITE, liveView.accessibilityLiveRegion)
        assertEquals("April 2026", liveView.contentDescription?.toString())

        val s2 = scene(2L, NvTables.Values.AriaLive.ASSERTIVE, "Invalid email", hideParent = false)
        apply(s2)
        val assertiveView = view(s2, 3)
        assertEquals(View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE, assertiveView.accessibilityLiveRegion)
        assertEquals("Invalid email", assertiveView.contentDescription?.toString())

        // Clearing live to OFF resets accessibilityLiveRegion back to NONE.
        val s3 = scene(3L, NvTables.Values.AriaLive.OFF, "Quiet", hideParent = false)
        apply(s3)
        val offView = view(s3, 3)
        assertEquals(View.ACCESSIBILITY_LIVE_REGION_NONE, offView.accessibilityLiveRegion)

        // Hidden ancestor (`aria-hidden="true"`) suppresses live region and hides child from TalkBack.
        val s4 = scene(4L, NvTables.Values.AriaLive.ASSERTIVE, "Suppressed", hideParent = true)
        apply(s4)
        val hiddenChild = view(s4, 3)
        assertEquals(View.ACCESSIBILITY_LIVE_REGION_NONE, hiddenChild.accessibilityLiveRegion)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, hiddenChild.importantForAccessibility)
    }

    @Test
    fun expandedStateDescriptionAndIdempotentExpandCollapseActions() {
        fun scene(frameId: Long, expanded: Int?): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(3, 2, 10f, 10f, 160f, 44f)
            val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
            s.set(a11y, 3, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            s.set(a11y, 3, NvTables.Accessibility.LABEL, "Details")
            if (expanded != null) s.set(a11y, 3, NvTables.Accessibility.EXPANDED, expanded)
            val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            s.setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            s.set(inter, 3, NvTables.Interaction.FOCUSABLE, 1)
            return s
        }

        val s1 = scene(1L, NvTables.Values.AriaTriState.FALSE)
        apply(s1)
        val collapsedView = view(s1, 3)
        val collapsedInfo = collapsedView.createAccessibilityNodeInfo()
        assertEquals("collapsed", collapsedInfo.stateDescription?.toString())
        assertTrue(collapsedInfo.actionList.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND))
        assertFalse(collapsedInfo.actionList.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_COLLAPSE))

        // On collapsed: ACTION_EXPAND dispatches press; ACTION_COLLAPSE is an idempotent no-op.
        host.rings.clear()
        assertFalse(collapsedView.performAccessibilityAction(AccessibilityNodeInfo.ACTION_COLLAPSE, null))
        assertEquals(0, host.rings.size)
        assertTrue(collapsedView.performAccessibilityAction(AccessibilityNodeInfo.ACTION_EXPAND, null))
        assertEquals(1, host.rings.size)

        val s2 = scene(2L, NvTables.Values.AriaTriState.TRUE)
        apply(s2)
        val expandedView = view(s2, 3)
        val expandedInfo = expandedView.createAccessibilityNodeInfo()
        assertEquals("expanded", expandedInfo.stateDescription?.toString())
        assertTrue(expandedInfo.actionList.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_COLLAPSE))
        assertFalse(expandedInfo.actionList.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND))

        // On expanded: second ACTION_EXPAND is an idempotent no-op; ACTION_COLLAPSE dispatches press.
        host.rings.clear()
        assertFalse(expandedView.performAccessibilityAction(AccessibilityNodeInfo.ACTION_EXPAND, null))
        assertEquals(0, host.rings.size)
        assertTrue(expandedView.performAccessibilityAction(AccessibilityNodeInfo.ACTION_COLLAPSE, null))
        assertEquals(1, host.rings.size)
    }
}
