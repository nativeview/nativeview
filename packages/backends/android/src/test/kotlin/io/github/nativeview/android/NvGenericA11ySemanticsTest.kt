package io.github.nativeview.android

import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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

    @Test
    fun listCollectionInfoAndItemIndicesExcludeBoxKindNoneItems() {
        fun scene(frameId: Long, hideMiddle: Boolean): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(3, 2, 0f, 0f, 300f, 40f)
                .node(4, 2, 0f, 40f, 300f, 40f)
                .node(5, 2, 0f, 80f, 300f, 40f)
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

        val s1 = scene(1L, hideMiddle = true)
        apply(s1)
        val listInfo1 = view(s1, 2).createAccessibilityNodeInfo()
        assertNotNull(listInfo1.collectionInfo)
        assertEquals(2, listInfo1.collectionInfo.rowCount)
        assertEquals(0, view(s1, 3).createAccessibilityNodeInfo().collectionItemInfo.rowIndex)
        assertEquals(1, view(s1, 5).createAccessibilityNodeInfo().collectionItemInfo.rowIndex)

        val s2 = scene(2L, hideMiddle = false).also { it.dirty = intArrayOf(2, 3, 4, 5) }
        apply(s2)
        assertEquals(3, view(s2, 2).createAccessibilityNodeInfo().collectionInfo.rowCount)
        assertEquals(0, view(s2, 3).createAccessibilityNodeInfo().collectionItemInfo.rowIndex)
        assertEquals(1, view(s2, 4).createAccessibilityNodeInfo().collectionItemInfo.rowIndex)
        assertEquals(2, view(s2, 5).createAccessibilityNodeInfo().collectionItemInfo.rowIndex)
    }

    @Test
    fun keyShortcutsProjectsIntoHintTextAndExtrasWithoutClobberingAuthorHint() {
        fun scene(frameId: Long, hint: String, shortcuts: String): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 200f, 48f)
            val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
            s.set(a11y, 2, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            s.set(a11y, 2, NvTables.Accessibility.LABEL, "Search")
            if (hint.isNotEmpty()) s.set(a11y, 2, NvTables.Accessibility.HINT, hint)
            if (shortcuts.isNotEmpty()) s.set(a11y, 2, NvTables.Accessibility.KEY_SHORTCUTS, shortcuts)
            return s
        }

        // Shortcut only: populates hintText and extras without clobbering label.
        val s1 = scene(1L, "", "Meta+K")
        apply(s1)
        val info1 = view(s1, 2).createAccessibilityNodeInfo()
        assertEquals("Search", view(s1, 2).contentDescription?.toString())
        assertEquals("Shortcut: Meta+K", info1.hintText?.toString())
        assertEquals("Meta+K", info1.extras.getCharSequence("nv.aria.keyshortcuts")?.toString())

        // Both author hint and shortcut: appends shortcut cleanly without clobbering author hint.
        val s2 = scene(2L, "Opens quick command palette", "Meta+K Control+K").also { it.dirty = intArrayOf(2) }
        apply(s2)
        val info2 = view(s2, 2).createAccessibilityNodeInfo()
        assertEquals("Opens quick command palette, Shortcut: Meta+K Control+K", info2.hintText?.toString())
        assertEquals("Meta+K Control+K", info2.extras.getCharSequence("nv.aria.keyshortcuts")?.toString())

        // Clearing shortcut preserves author hint and clears extras key.
        val s3 = scene(3L, "Opens quick command palette", "").also { it.dirty = intArrayOf(2) }
        apply(s3)
        val info3 = view(s3, 2).createAccessibilityNodeInfo()
        assertEquals("Opens quick command palette", info3.hintText?.toString())
        assertEquals(null, info3.extras.getCharSequence("nv.aria.keyshortcuts"))
    }

    @Test
    fun dialogWithDescribedByOnlyDoesNotConcatenateChildTextAndPresentationConflictPreservesShortcut() {
        fun encodeDescribedBy(describedBy: String): ByteArray {
            val d = describedBy.toByteArray(Charsets.UTF_8)
            val buf = java.nio.ByteBuffer.allocate(20 + d.size).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            buf.putInt(0).putInt(0).putInt(d.size).putInt(0).putInt(0).put(d)
            return buf.array()
        }

        val s = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(3, 2, 0f, 0f, 280f, 40f)
            .node(4, 1, 0f, 210f, 160f, 40f)
            .node(5, 1, 0f, 260f, 160f, 40f)
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(dbg, 3, NvTables.DebugId.ID, "dlg-desc")
        val txt = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(txt, 3, NvTables.Text.TEXT, "Body copy that must not become dialog name")
        val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s.set(a11y, 2, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.DIALOG)
        s.set(a11y, 2, NvTables.Accessibility.RELATIONS, 71)
        // Node 4: presentation defeated by aria-keyshortcuts.
        s.set(a11y, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.PRESENTATION)
        s.set(a11y, 4, NvTables.Accessibility.KEY_SHORTCUTS, "Shift+?")
        // Node 5: plain presentation without conflict remains excluded.
        s.set(a11y, 5, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.PRESENTATION)
        host.resources[71] = java.nio.ByteBuffer.wrap(encodeDescribedBy("dlg-desc"))
            .order(java.nio.ByteOrder.LITTLE_ENDIAN)

        apply(s)
        assertEquals(null, view(s, 2).contentDescription)
        val conflictView = view(s, 4)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_YES, conflictView.importantForAccessibility)
        assertEquals("Shortcut: Shift+?", conflictView.createAccessibilityNodeInfo().hintText?.toString())
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, view(s, 5).importantForAccessibility)

        // Native widget (EditText) placeholder hint is preserved when combined with key_shortcuts.
        val edit = android.widget.EditText(context).apply { hint = "Search files..." }
        val st = io.github.nativeview.android.internal.NvViewStyle.ViewState()
        val sEdit = TestScene(frameId = 2L).node(2, 1, 0f, 0f, 200f, 48f)
        val ea = sEdit.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        sEdit.set(ea, 2, NvTables.Accessibility.KEY_SHORTCUTS, "Meta+K")
        val r = sEdit.reader()
        val tables = io.github.nativeview.host.SceneSemantics.Tables()
        tables.bind(r)
        io.github.nativeview.android.internal.NvViewA11y.apply(
            edit, st, tables, r, 2, sEdit.id(2), host, false, true, true,
        )
        val editInfo = edit.createAccessibilityNodeInfo()
        assertEquals("Search files..., Shortcut: Meta+K", editInfo.hintText?.toString())
    }
}
