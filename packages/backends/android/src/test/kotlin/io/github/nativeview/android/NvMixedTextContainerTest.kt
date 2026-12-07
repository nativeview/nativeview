package io.github.nativeview.android

import android.view.ViewGroup
import android.widget.TextView
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** Verifies mixed text nodes with non-inline child elements render both own text and child views. */
class NvMixedTextContainerTest : RendererTestBase() {
    private fun rgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
        r or (g shl 8) or (b shl 16) or (a shl 24)

    private fun mixedScene(
        frameId: Long,
        ownText: String? = "Parent heading",
        withChild: Boolean = true,
        colorRgba: Int = rgba(12, 120, 220),
        fontSize: Float = 20f,
    ): TestScene {
        val s = TestScene(frameId = frameId, epoch = 1)
            .node(2, 1, 0f, 0f, 300f, 200f)
        if (withChild) {
            s.node(3, 2, 10f, 40f, 120f, 44f)
            s.node(4, 3, 20f, 50f, 100f, 24f)
        }
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        if (ownText != null) s.set(text, 2, NvTables.Text.TEXT, ownText)
        if (withChild) s.set(text, 4, NvTables.Text.TEXT, "Child button")
        val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        s.set(typo, 2, NvTables.Typography.COLOR, colorRgba)
            .set(typo, 2, NvTables.Typography.FONT_SIZE, fontSize)
            .set(typo, 2, NvTables.Typography.FONT_WEIGHT, 700)
        return s
    }

    @Test
    fun mixedTextNodeRendersOwnTextAndChildrenUpdatesAndDetachesCleanly() {
        val f1 = mixedScene(1L)
        apply(f1)

        val container = view(f1, 2) as ViewGroup
        val childBox = view(f1, 3) as ViewGroup
        val childLabel = view(f1, 4) as TextView
        assertEquals("container holds owned TextView + element child", 2, container.childCount)
        val ownTv = container.getChildAt(0) as TextView
        assertSame("element child follows owned text", childBox, container.getChildAt(1))
        assertEquals("Parent heading", ownTv.text.toString())
        assertEquals(Rgba.toArgb(rgba(12, 120, 220)), ownTv.currentTextColor)
        assertEquals(20f, ownTv.textSize, 0.01f)
        assertTrue("bold typeface applied", ownTv.typeface.isBold)
        assertEquals("Child button", childLabel.text.toString())

        // Delta frame: update text and typography in place while keeping same container & TextView.
        val updatedColor = rgba(220, 40, 40)
        val f2 = mixedScene(2L, ownText = "Updated heading", colorRgba = updatedColor, fontSize = 24f).also {
            it.dirty = intArrayOf(2)
        }
        apply(f2)
        assertSame(container, view(f2, 2))
        assertSame(ownTv, container.getChildAt(0))
        assertSame(childBox, container.getChildAt(1))
        assertEquals("Updated heading", ownTv.text.toString())
        assertEquals(Rgba.toArgb(updatedColor), ownTv.currentTextColor)
        assertEquals(24f, ownTv.textSize, 0.01f)

        // Delta frame: clear own text while keeping child element -> owned TextView detaches cleanly.
        val f3 = mixedScene(3L, ownText = "").also { it.dirty = intArrayOf(2) }
        apply(f3)
        assertSame(container, view(f3, 2))
        assertNull("cleared own text detaches", ownTv.parent)
        assertEquals(1, container.childCount)
        assertSame(childBox, container.getChildAt(0))

        // Delta frame: re-add own text -> new owned TextView attaches before element child.
        val f4 = mixedScene(4L, ownText = "Restored").also { it.dirty = intArrayOf(2) }
        apply(f4)
        assertEquals(2, container.childCount)
        val restoredTv = container.getChildAt(0) as TextView
        assertEquals("Restored", restoredTv.text.toString())
        assertSame(childBox, container.getChildAt(1))

        // Delta frame: remove all element children -> transitions cleanly to flat leaf TextView.
        val f5 = mixedScene(5L, ownText = "Restored", withChild = false).also {
            it.dirty = intArrayOf(2)
            it.removed.add(f4.id(3))
            it.removed.add(f4.id(4))
        }
        apply(f5)
        val leaf = view(f5, 2) as TextView
        assertNotSame(container, leaf)
        assertNull("previous container detached", container.parent)
        assertNull("previous owned TextView detached", restoredTv.parent)
        assertEquals("Restored", leaf.text.toString())

        // Delta frame: add a child back to the leaf TextView -> transitions cleanly back to container + ownText.
        val f6 = mixedScene(6L, ownText = "Back to mixed", withChild = true).also {
            it.dirty = intArrayOf(2, 3, 4)
        }
        apply(f6)
        val mixedAgain = view(f6, 2) as ViewGroup
        assertNull("previous leaf detached", leaf.parent)
        assertEquals(2, mixedAgain.childCount)
        assertEquals("Back to mixed", (mixedAgain.getChildAt(0) as TextView).text.toString())
        assertSame(view(f6, 3), mixedAgain.getChildAt(1))
    }
}
